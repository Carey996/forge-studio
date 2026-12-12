// A2A 1.0: public Agent Card, same-origin authenticated transport, text/data results.
use super::*;
use reqwest::blocking::RequestBuilder;
use std::io::Read;
use url::Url;

pub(super) struct Agent<'a> {
    client: &'a Client,
    model: &'a Model,
    rpc: bool,
    endpoint: Url,
    pub summary: String,
}
fn request(mut req: RequestBuilder, key: &str) -> Result<Value> {
    if !key.is_empty() {
        req = req.bearer_auth(key);
    }
    let mut response = req
        .header("A2A-Version", "1.0")
        .send()
        .map_err(|_| anyhow::anyhow!("A2A 连接失败或超时"))?;
    ensure!(
        response.status().is_success(),
        "A2A 服务返回 HTTP {}",
        response.status().as_u16()
    );
    let mut bytes = Vec::new();
    (&mut response).take(4_000_001).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 4_000_000, "A2A 响应超过 4 MB");
    serde_json::from_slice(&bytes).context("A2A 服务没有返回 JSON")
}
fn parts(message: &Value) -> Result<String> {
    let mut out = String::new();
    for part in message["parts"].as_array().context("A2A 缺少结果内容")? {
        if let Some(text) = part["text"].as_str() {
            out.push_str(text);
        } else if !part["data"].is_null() {
            out.push_str(&part["data"].to_string());
        } else {
            bail!("仅接受 A2A 文本或 JSON 成果");
        }
    }
    ensure!(!out.trim().is_empty(), "A2A 成果为空");
    Ok(out)
}
impl<'a> Agent<'a> {
    pub fn discover(client: &'a Client, model: &'a Model) -> Result<Self> {
        let card_url = api::service_url(&model.url)?;
        let card = request(client.get(card_url.clone()), &model.key)?;
        let (rpc, endpoint) = card["supportedInterfaces"]
            .as_array()
            .context("无 A2A 1.0 接口")?
            .iter()
            .find_map(|i| {
                if i["protocolVersion"] != "1.0" {
                    return None;
                }
                let rpc = match i["protocolBinding"].as_str()? {
                    "JSONRPC" => true,
                    "HTTP+JSON" => false,
                    _ => return None,
                };
                let url = api::service_url(i["url"].as_str()?).ok()?;
                (url.origin() == card_url.origin()).then_some((rpc, url))
            })
            .context("Agent Card 未提供同源的 A2A 1.0 JSONRPC 或 HTTP+JSON 接口")?;
        let skills = card["skills"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["name"].as_str())
            .take(8)
            .collect::<Vec<_>>()
            .join("、");
        let summary = format!(
            "{} · {} · {}",
            card["name"].as_str().unwrap_or("A2A"),
            if rpc { "JSONRPC" } else { "HTTP+JSON" },
            skills
        )
        .chars()
        .filter(|c| !c.is_control())
        .take(180)
        .collect();
        Ok(Self {
            client,
            model,
            rpc,
            endpoint,
            summary,
        })
    }
    fn call(&self, method: &str, params: Value) -> Result<Value> {
        let mut url = self.endpoint.clone();
        let id = uuid::Uuid::new_v4().to_string();
        let req = if self.rpc {
            self.client
                .post(url)
                .json(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
        } else {
            if method == "SendMessage" {
                url.path_segments_mut()
                    .unwrap()
                    .pop_if_empty()
                    .push("message:send");
                self.client.post(url).json(&params)
            } else {
                let task = params["id"].as_str().context("缺少任务编号")?;
                ensure!(!matches!(task, "." | ".."), "任务编号无效");
                url.path_segments_mut()
                    .unwrap()
                    .pop_if_empty()
                    .push("tasks")
                    .push(task);
                if method == "GetTask" {
                    self.client.get(url)
                } else {
                    self.client.post(format!("{url}:cancel")).json(&json!({}))
                }
            }
        };
        let req = if method == "SendMessage" {
            req
        } else {
            req.timeout(Duration::from_secs(10))
        };
        let mut result = request(req, &self.model.key)?;
        if self.rpc {
            ensure!(
                result["id"] == id && result["jsonrpc"] == "2.0",
                "A2A 响应编号不匹配"
            );
            ensure!(
                result["error"].is_null(),
                "A2A 请求失败，错误码 {}",
                result["error"]["code"].as_i64().unwrap_or_default()
            );
            result = result["result"].take();
        }
        Ok(result)
    }
    pub fn run(&self, text: &str) -> Result<String> {
        let mut result=self.call("SendMessage",json!({"message":{"messageId":uuid::Uuid::new_v4().to_string(),"role":"ROLE_USER","parts":[{"text":text}]},"configuration":{"returnImmediately":true}}))?;
        if !result["message"].is_null() {
            return parts(&result["message"]);
        }
        let mut task = result["task"].take();
        let id = task["id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() < 1024)
            .context("A2A 缺少任务编号")?
            .to_string();
        let start = std::time::Instant::now();
        let mut previous = String::new();
        loop {
            ensure!(task["id"] == id, "A2A 返回了其他任务");
            let state = task["status"]["state"].as_str().context("缺少 A2A 状态")?;
            if state != previous {
                previous = state.into();
                eprintln!(
                    "A2A · {} · {}",
                    self.model.label,
                    match state {
                        "TASK_STATE_SUBMITTED" => "已排队",
                        "TASK_STATE_WORKING" => "执行中",
                        "TASK_STATE_COMPLETED" => "已返回成果",
                        _ => "任务已中断",
                    }
                );
            }
            match state {
                "TASK_STATE_COMPLETED" => {
                    let mut all = vec![];
                    for item in task["artifacts"].as_array().into_iter().flatten() {
                        all.push(parts(item)?);
                    }
                    ensure!(!all.is_empty(), "A2A 任务完成但没有成果");
                    return Ok(all.join("\n"));
                }
                "TASK_STATE_SUBMITTED" | "TASK_STATE_WORKING" => {}
                "TASK_STATE_INPUT_REQUIRED" => bail!("远端需要补充输入，请完善任务要求后重试"),
                "TASK_STATE_AUTH_REQUIRED" => bail!("远端需要授权，请检查 A2A 凭据"),
                "TASK_STATE_CANCELED" => bail!("远端已取消"),
                _ => bail!("A2A 任务失败、被拒绝或状态不支持"),
            }
            std::thread::sleep(Duration::from_millis(500));
            if stopped() || start.elapsed() > Duration::from_secs(600) {
                let canceled = self
                    .call("CancelTask", json!({"id":id}))
                    .is_ok_and(|r| r["status"]["state"] == "TASK_STATE_CANCELED");
                if canceled {
                    bail!("远端已取消");
                }
                bail!("本地已停止，未确认远端取消");
            }
            task = self.call("GetTask", json!({"id":id,"historyLength":0}))?;
        }
    }
}
