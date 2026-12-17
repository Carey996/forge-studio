use super::*;
use forge_studio::{
    api::{self, Profile},
    system,
};
use std::process::Stdio;

pub(super) struct Picker {
    role: &'static str,
    current: String,
    query: String,
    pending: Option<mpsc::Receiver<Result<Value>>>,
    data: Value,
    error: String,
}

// Only the worker contacts the provider. Nothing from the book goes into this request.
fn fetch(cli: &str, input: Option<Value>) -> Result<Value> {
    let mut child = system::background(system::sibling("forge-pipeline")?)
        .args(["models", cli])
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("无法启动模型列表服务，请检查应用安装")?;
    if let Some(input) = input
        && let Err(err) = serde_json::to_writer(child.stdin.take().unwrap(), &input)
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err.into());
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let error = String::from_utf8_lossy(&out.stderr);
        let msg = error
            .lines()
            .next()
            .and_then(|s| s.strip_prefix("Error: "))
            .unwrap_or("未能读取模型列表，请检查客户端");
        anyhow::bail!("{}", msg.chars().take(160).collect::<String>());
    }
    serde_json::from_slice(&out.stdout).context("模型列表数据无效")
}
impl Picker {
    pub fn start(
        role: &'static str,
        cli: &str,
        current: &str,
        profiles: &[Profile],
    ) -> Result<Self> {
        if cli.starts_with("api:") {
            let profile = profiles
                .iter()
                .find(|p| p.id == cli)
                .context("接口已删除，请重选")?
                .clone();
            ensure!(!profile.a2a, "A2A 的模型由远端服务选择");
            Ok(Self::load(role, current, move || {
                let route = profile.resolve("")?;
                fetch("api", Some(json!({"base":route.endpoint,"key":route.key})))
            }))
        } else {
            let cli = cli.to_owned();
            Ok(Self::load(role, current, move || fetch(&cli, None)))
        }
    }
    pub fn api(draft: &Profile, key: &str, clear: bool, profiles: &[Profile]) -> Result<Self> {
        let base = api::endpoint(&draft.base)?;
        let key = key.trim().to_string();
        ensure!(!clear || key.is_empty(), "请先取消清除密钥");
        let existing = if !clear && key.is_empty() && draft.has_key() {
            let old = profiles
                .iter()
                .find(|p| p.id == draft.id)
                .context("原接口已删除")?;
            ensure!(
                !old.a2a && api::endpoint(&old.base)? == base,
                "地址变更后须重新输入密钥或勾选清除密钥"
            );
            Some(old.clone())
        } else {
            None
        };
        Ok(Self::load("api", &draft.model, move || {
            let key = if let Some(profile) = existing {
                profile.resolve("")?.key
            } else {
                key
            };
            fetch("api", Some(json!({"base":base,"key":key})))
        }))
    }
    fn load(
        role: &'static str,
        current: &str,
        get: impl FnOnce() -> Result<Value> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(get());
        });
        Self {
            role,
            current: current.into(),
            query: String::new(),
            pending: Some(rx),
            data: Value::Null,
            error: String::new(),
        }
    }
}
impl Studio {
    pub(super) fn model_picker(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let f = &mut self.form;
        let picker = f.agent.picker.as_mut().unwrap();
        if ui.button("返回配置").ghost().icon(I::ChevronLeft).clicked() {
            f.agent.picker = None;
            return Ok(());
        }
        if let Some(rx) = &picker.pending {
            match rx.try_recv() {
                Ok(Ok(data)) => picker.data = data,
                Ok(Err(e)) => picker.error = e.to_string(),
                Err(mpsc::TryRecvError::Disconnected) => picker.error = "读取中断".into(),
                Err(mpsc::TryRecvError::Empty) => {
                    info(ui, "正在获取模型列表，不发送书稿…");
                    ui.request_repaint_after(Duration::from_millis(100));
                    return Ok(());
                }
            }
            picker.pending = None;
        }
        let ids = list(&picker.data["ids"]);
        let role = picker.role;
        let name = forge_studio::flow::ROLES
            .iter()
            .find(|(key, _)| *key == role)
            .map_or("接口默认模型", |(_, name)| *name);
        ui.text(format!("{name} · 选择模型"))
            .font_semibold()
            .text_size(18);
        if !picker.error.is_empty() {
            info(ui, &picker.error);
            info(ui, "可返回手动输入模型 ID，已有配置保持不变。");
            return Ok(());
        }
        info(
            ui,
            format!(
                "{} · {} 个选项。可用权限和计费以服务商为准。",
                s(&picker.data["source"]),
                ids.len()
            ),
        );
        if !picker.current.is_empty() && !ids.iter().any(|v| s(v) == picker.current) {
            info(
                ui,
                format!(
                    "当前 ID「{}」未列出，可能是自定义模型。返回可保留原值。",
                    picker.current
                ),
            );
        }
        ui.text_input(&mut picker.query)
            .w_fill()
            .aria_label("搜索模型")
            .placeholder("搜索模型 ID");
        let query = picker.query.trim().to_lowercase();
        let mut selected = None;
        if role != "api" && ui.button("使用默认模型").outline().w_fill().clicked() {
            selected = Some(String::new());
        }
        let mut n = 0;
        for id in ids
            .iter()
            .map(s)
            .filter(|id| id.to_lowercase().contains(&query))
        {
            n += 1;
            if n > 100 {
                info(ui, "仅显示前 100 项，请搜索缩小范围。");
                break;
            }
            ui.key(id, |ui| {
                let button = ui.button(id).w_fill();
                if (if id == picker.current {
                    button.primary()
                } else {
                    button.outline()
                })
                .clicked()
                {
                    selected = Some(id.into());
                }
            });
        }
        if n == 0 {
            info(ui, "没有匹配项，可返回手动输入。");
        }
        if let Some(id) = selected {
            if role == "api" {
                f.agent.api.draft.model = id;
            } else if let Some(d) = &mut f.desk {
                d.team.get_mut(role).context("角色已变更")?.model = id;
            } else {
                match role {
                    "writer" => f.agent.writer_model = id,
                    "reviewer" => f.agent.review_model = id,
                    "secondary" => f.agent.secondary_model = id,
                    _ => anyhow::bail!("角色未找到"),
                }
            }
            f.agent.picker = None;
            self.error.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
impl Picker {
    pub(super) fn fixture(role: &'static str) -> Self {
        Self {
            role,
            current: "fast-model".into(),
            query: String::new(),
            pending: None,
            error: String::new(),
            data: json!({"source":"WorkBuddy 客户端","ids":["hy4std","hy4flash-free","hy4flash","minimax-m4","deepseek-v4.1-flash"]}),
        }
    }
}
