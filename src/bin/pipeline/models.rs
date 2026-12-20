// Model discovery is isolated from book context, CLI project rules and generation routes.
use super::*;
use forge_studio::{local, system};
use std::{
    collections::HashSet,
    io::{Read, Write},
    process::Stdio,
    thread,
    time::Instant,
};

const LIMIT: u64 = 8_000_000;

pub(super) fn list(cli: &str) -> Result<()> {
    let (source, mut ids) = match cli {
        "api" => ("服务接口", api_models()?),
        "codex" => ("Codex 本机缓存", codex()?),
        "codebuddy" | "codebuddy-acp" => {
            let help = invoke(cli, &["--help"], None)?;
            let names = help
                .lines()
                .find(|l| l.trim_start().starts_with("--model "))
                .and_then(|l| l.split_once('('))
                .and_then(|(_, s)| s.split_once(')'))
                .context("当前 WorkBuddy 版本未列出模型，可手动输入")?
                .0;
            (
                "WorkBuddy 客户端",
                names.split(',').map(|s| s.trim().to_owned()).collect(),
            )
        }
        "gemini" => {
            let data = parse(&invoke(
                cli,
                &["models", "list", "--output-format", "json"],
                None,
            )?)?;
            let rows = if data.is_array() {
                &data
            } else {
                &data["models"]
            };
            (
                "Gemini CLI",
                items(rows)
                    .filter_map(|m| m["modelId"].as_str().or(m["id"].as_str()))
                    .map(String::from)
                    .collect(),
            )
        }
        "ollama" => {
            let output = invoke(cli, &["list"], None)?;
            (
                "Ollama 本机安装",
                output
                    .lines()
                    .skip(1)
                    .filter_map(|l| l.split_whitespace().next())
                    .map(String::from)
                    .collect(),
            )
        }
        "dsh" => {
            let schema = parse(&invoke(
                cli,
                &["--profile", "headless", "--dump-config-schema"],
                None,
            )?)?;
            let mut ids = Vec::new();
            deepseek(&schema, &mut ids);
            if schema["x-cordis"]["complete"] == false {
                ensure!(
                    !ids.is_empty(),
                    "DSH 未列出模型，请核对 headless 配置或手动输入模型 ID"
                );
            }
            ids.push(local::DSH_ACCOUNT_MODEL.to_owned());
            (
                "DSH · deepseek-account 使用桌面账号，裸模型名使用官方 API Key",
                ids,
            )
        }
        "claude" => {
            let init = json!({"type":"control_request","request_id":"forge","request":{"subtype":"initialize"}});
            let output = invoke(
                cli,
                &[
                    "-p",
                    "--verbose",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--disable-slash-commands",
                    "--no-session-persistence",
                    "--input-format",
                    "stream-json",
                    "--output-format",
                    "stream-json",
                ],
                Some(init),
            )?;
            let msg = output
                .lines()
                .filter_map(|l| parse(l).ok())
                .find(|v| {
                    v["type"] == "control_response"
                        && v["response"]["response"]["models"].is_array()
                })
                .context("Claude Code 未返回模型列表")?;
            (
                "Claude Code",
                items(&msg["response"]["response"]["models"])
                    .filter_map(|v| v["value"].as_str())
                    .filter(|v| *v != "default")
                    .map(String::from)
                    .collect(),
            )
        }
        _ => bail!("此客户端不提供模型列表"),
    };
    let mut seen = HashSet::new();
    ids.retain(|s| {
        !s.is_empty()
            && (if cli == "api" {
                api::valid_model(s)
            } else {
                local::validate(cli, s)
            })
            .is_ok()
            && seen.insert(s.clone())
    });
    ensure!(
        !ids.is_empty(),
        "没有读到可选模型，请检查客户端与登录状态，或手动输入"
    );
    println!("{}", json!({"source":source,"ids":ids}));
    Ok(())
}
fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn parse(text: &str) -> Result<Value> {
    serde_json::from_str(text).context("模型列表格式不受支持")
}
fn deepseek(node: &Value, ids: &mut Vec<String>) {
    match node {
        Value::Object(map) => {
            for m in items(&node["models"]["default"]) {
                if let Some(id) = m["id"].as_str().filter(|s| s.starts_with("deepseek-")) {
                    ids.push(id.to_owned());
                }
            }
            for v in map.values() {
                deepseek(v, ids);
            }
        }
        Value::Array(values) => {
            for v in values {
                deepseek(v, ids);
            }
        }
        _ => (),
    }
}
fn codex() -> Result<Vec<String>> {
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
        .or_else(|| system::home().map(|h| h.join(".codex")))
        .context("未找到 Codex 目录")?;
    let file = std::fs::File::open(home.join("models_cache.json"))
        .context("未找到 Codex 模型缓存，请先登录并打开 Codex")?;
    let v: Value = serde_json::from_reader(file.take(LIMIT)).context("无法解析 Codex 模型缓存")?;
    Ok(items(&v["models"])
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| m["slug"].as_str())
        .map(String::from)
        .collect())
}
// DSH 0.3.0-rc.4 exits 1 for an incomplete schema even when model defaults
// are intact. Only tolerate the known, unrelated skillsUrls projection warning.
fn usable_dsh_schema(output: &str) -> bool {
    let Ok(schema) = serde_json::from_str::<Value>(output) else {
        return false;
    };
    let meta = &schema["x-cordis"];
    meta["profile"] == "headless" && meta["complete"] == false
        && schema["$defs"].is_object()
        && meta["diagnostics"].as_array().is_some_and(|rows| !rows.is_empty()
            && rows.iter().all(|d| d["level"] == "warning" && d["message"] ==
                "config/skillsUrls/items: transform callback validation and normalization are not executed or projected"))
}

fn invoke(cli: &str, args: &[&str], input: Option<Value>) -> Result<String> {
    let dir = tempfile::tempdir()?;
    let mut cmd = local::client_command(local::executable(cli).context("未安装此客户端")?);
    cmd.current_dir(dir.path())
        .env("PWD", dir.path())
        .env("NO_BROWSER", "true")
        .env("NO_COLOR", "1")
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = cmd.spawn().context("无法启动客户端")?;
    let mut out = child.stdout.take().unwrap().take(LIMIT + 1);
    let reader = thread::spawn(move || {
        let mut text = String::new();
        out.read_to_string(&mut text).map(|_| text)
    });
    let start = Instant::now();
    let result = (|| -> Result<_> {
        if let Some(init) = input {
            writeln!(child.stdin.take().unwrap(), "{init}")?;
        }
        loop {
            if let Some(status) = child.try_wait()? {
                break Ok(status);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(18),
                "读取模型超时，请检查客户端或手动输入"
            );
            thread::sleep(Duration::from_millis(60));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let status = result?;
    let output = reader
        .join()
        .map_err(|_| anyhow::anyhow!("无法读取客户端输出"))??;
    ensure!(output.len() <= LIMIT as usize, "模型列表过大");
    if !status.success() {
        if cli == "dsh" && args == ["--profile", "headless", "--dump-config-schema"] {
            ensure!(
                status.code() == Some(1) && usable_dsh_schema(&output),
                "DSH 未能导出模型列表，请检查客户端版本和 headless 配置。桌面账号可手动输入 deepseek-account/deepseek-flash"
            );
        } else {
            bail!("读取模型失败，请检查客户端版本及登录状态，或手动输入");
        }
    }
    Ok(output)
}
fn api_models() -> Result<Vec<String>> {
    let req: Value =
        serde_json::from_reader(std::io::stdin().lock().take(16384)).context("缺少模型列表配置")?;
    let endpoint = api::endpoint(req["base"].as_str().context("缺少接口地址")?)?;
    let url = format!(
        "{}/models",
        endpoint
            .strip_suffix("/chat/completions")
            .context("接口地址错误")?
    );
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut get = client.get(url);
    if let Some(key) = req["key"].as_str().filter(|s| !s.is_empty()) {
        get = get.bearer_auth(key);
    }
    let response = get
        .send()
        .map_err(|_| anyhow::anyhow!("模型列表连接失败或超时"))?;
    ensure!(
        response.status().is_success(),
        "获取模型列表失败（HTTP {}），请检查接口、权限或手动填写",
        response.status().as_u16()
    );
    let v: Value = serde_json::from_reader(response.take(LIMIT)).context("模型列表格式不受支持")?;
    Ok(items(&v["data"])
        .filter_map(|m| m["id"].as_str())
        .map(String::from)
        .collect())
}
