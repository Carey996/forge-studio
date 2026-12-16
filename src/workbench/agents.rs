use super::*;
use forge_studio::api::{GEMINI_BASE, Profile};

#[derive(Default)]
pub(super) struct ApiEditor {
    pub(super) draft: Profile,
    key: String,
    clear: bool,
    confirm: bool,
    editing: bool,
    revision: u64,
}
impl ApiEditor {
    fn edit(&mut self, profile: Profile) {
        *self = Self {
            draft: profile,
            editing: true,
            revision: self.revision + 1,
            ..Default::default()
        };
    }
}

impl Form {
    pub(super) fn update_choices(&mut self) {
        self.clients.retain(|(k, _)| !k.starts_with("api:"));
        self.clients.extend(self.profiles.iter().map(|p| {
            (
                p.id.clone(),
                format!("{} · {}", if p.a2a { "A2A" } else { "API" }, p.name),
            )
        }));
        for role in [&self.reviewer, &self.writer, &self.secondary] {
            if role.starts_with("api:") && !self.clients.iter().any(|(k, _)| k == role) {
                self.clients
                    .push((role.clone(), "配置已删除，请重选".into()));
            }
        }
    }
    fn choose(&mut self, role: &str, id: String) {
        let (cli, model) = match role {
            "writer" => (&mut self.writer, &mut self.writer_model),
            "secondary" => {
                self.parallel = true;
                (&mut self.secondary, &mut self.secondary_model)
            }
            _ => (&mut self.reviewer, &mut self.review_model),
        };
        *cli = id;
        model.clear();
    }
}

impl Studio {
    pub(super) fn api_manager(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let f = &mut self.form;
        let api = &mut f.api;
        if api.editing {
            let mut save = false;
            let mut cancel = false;
            let mut remove = false;
            let mut pick = false;
            ui.key(api.revision,|ui|{
                let p=&mut api.draft;
                ui.text(if p.a2a{"A2A · 远程 Agent"}else if p.id.is_empty(){"新增 API"}else{"编辑 API"}).font_semibold().text_size(18);
                ui.text("配置名称");
                ui.text_input(&mut p.name).aria_label("配置名称").w_fill().max_length(32).placeholder("例如  主笔专用、轻量校验");
                if p.a2a{
                    ui.text("Agent Card 地址");
                    ui.text_input(&mut p.base).aria_label("Agent Card 地址").w_fill().placeholder("https://agent.example.com");
                    info(ui,"填写服务根地址或 Agent Card 完整地址。支持 A2A 1.0 同源 JSONRPC 和 HTTP+JSON。可先保存再点「发现能力」。");
                }else{
                ui.text("接口地址 · Base URL");
                ui.text_input(&mut p.base).w_fill().placeholder("https://api.example.com/v1");
                info(ui,"使用 Chat Completions。可填版本目录或完整 /chat/completions 地址。本机服务可用 http://127.0.0.1:端口/v1。");
                ui.text("默认模型 ID");
                ui.row().w_fill().gap(8).children(|ui|{
                    ui.text_input(&mut p.model).w_fill().placeholder("填写服务商提供的模型标识");
                    pick=ui.button("选模型").outline().clicked();
                });
                }
                ui.text(if p.a2a{"Bearer Token"}else{"API Key"});
                let hint=if p.has_key(){"已有密钥，留空保留"}else if p.base.trim_end_matches('/')==GEMINI_BASE{"填写 Google AI Studio 的 Gemini API Key"}else{"无需认证的接口可留空"};
                ui.text_input(&mut api.key).password().w_fill().placeholder(hint).max_length(4096);
                if p.has_key(){ui.checkbox(&mut api.clear,"清除已保存的密钥");}
                info(ui,"密钥存入系统凭据库。服务地址会收到请求和密钥，请只使用可信接口。更换地址须重新输入密钥或清除旧密钥。");
                if api.confirm {
                    ui.text("确定删除此配置和对应密钥？所有作品中使用它的角色都需重新选择。").w_fill();
                    ui.row().gap(8).children(|ui|{
                        if ui.button("取消删除").outline().clicked(){api.confirm=false;}
                        remove=ui.button("确认删除").danger().clicked();
                    });
                }else{
                    ui.row().w_fill().gap(8).children(|ui|{
                        if !p.id.is_empty()&&ui.button("删除配置").ghost().clicked(){api.confirm=true;}
                        ui.spacer();
                        cancel=ui.button("取消").outline().clicked();
                        save=ui.button(if p.a2a{"保存 A2A"}else{"保存 API"}).icon(I::Save).primary().clicked();
                    });
                }
            });
            if pick {
                f.picker = Some(models::Picker::api(
                    &api.draft,
                    &api.key,
                    api.clear,
                    &f.profiles,
                )?);
                self.error.clear();
                return Ok(());
            }
            if save || remove || cancel {
                if save {
                    let id = self.registry.save(
                        &mut f.profiles,
                        api.draft.clone(),
                        &api.key,
                        api.clear,
                    )?;
                    if f.reviewer.is_empty() {
                        f.reviewer = id.clone();
                    }
                    if f.writer.is_empty() {
                        f.writer = id;
                    }
                    self.notice = "服务已保存，可在分工中选择".into();
                }
                if remove {
                    self.registry.remove(&mut f.profiles, &api.draft.id)?;
                    self.notice = "配置已删除".into();
                }
                *api = ApiEditor {
                    revision: api.revision,
                    ..Default::default()
                };
                f.update_choices();
                self.error.clear();
                ui.request_repaint();
            }
            return Ok(());
        }
        let mut back = false;
        let mut add = false;
        let mut gemini = false;
        let mut a2a = false;
        ui.row().w_fill().gap(6).children(|ui| {
            back = tool(
                ui,
                I::ChevronLeft,
                if f.desk.is_some() {
                    "返回调度台"
                } else {
                    "返回分工"
                },
            );
            ui.spacer();
            a2a = ui.button("添加 A2A").outline().clicked();
            gemini = ui.button("添加 Gemini").outline().clicked();
            add = ui.button("新增 API").primary().icon(I::Plus).clicked();
        });
        info(
            ui,
            "可为同一家服务保存多套模型和密钥。测试会向所选服务发送示例句，可能消耗少量额度，不发送书稿。",
        );
        if !f.status.is_empty() {
            info(ui, &f.status);
        }
        if f.profiles.is_empty() {
            info(
                ui,
                "还没有接口。添加一套 OpenAI 兼容 API 后，无需安装外部客户端即可写作和校验。",
            );
        }
        let mut action = None;
        for (index, p) in f.profiles.iter().enumerate() {
            ui.key(&p.id, |ui| {
                ui.column()
                    .w_fill()
                    .gap(10)
                    .rounded_lg()
                    .p(16)
                    .bg(Color::hex(0xf5f4ef))
                    .children(|ui| {
                        ui.row().w_fill().items_center().children(|ui| {
                            ui.text(&p.name)
                                .font_semibold()
                                .text_size(16)
                                .w_fill()
                                .truncate();
                            if ui.button("编辑").icon(I::Edit).ghost().small().clicked() {
                                action = Some(("edit", index));
                            }
                        });
                        ui.text(format!(
                            "{}   ·   {}",
                            if p.a2a { "A2A 1.0" } else { &p.model },
                            if p.has_key() {
                                "已存密钥"
                            } else {
                                "无密钥"
                            }
                        ))
                        .w_fill()
                        .truncate();
                        info(ui, &p.base);
                        ui.row().gap(6).children(|ui| {
                            if p.a2a && ui.button("发现能力").small().outline().clicked() {
                                action = Some(("discover", index));
                            }
                            for (key, label) in [
                                ("reviewer", "设为校验员"),
                                ("writer", "设为主笔"),
                                ("secondary", "并行校验"),
                                ("test", "测试"),
                            ] {
                                if f.desk.is_some() && key != "test" {
                                    continue;
                                }
                                if ui.button(label).small().outline().clicked() {
                                    action = Some((key, index));
                                }
                            }
                        });
                    });
            });
        }
        if a2a {
            let mut draft = Profile::default();
            draft.a2a = true;
            api.edit(draft);
        }
        if gemini {
            api.edit(Profile::gemini());
        }
        if add {
            api.edit(Profile::default());
        }
        if let Some((op, index)) = action {
            let p = &f.profiles[index];
            match op {
                "edit" => api.edit(p.clone()),
                "test" | "discover" => {
                    f.status.clear();
                    let a = json!({"task":if op=="test"{"probe"}else{"discover"},"reviewer":{"cli":p.id,"model":""},"writer":{"cli":"","model":""}});
                    return self.run_agent(a);
                }
                _ => {
                    f.choose(op, p.id.clone());
                    f.update_choices();
                    back = true;
                }
            }
        }
        if back {
            self.panel = if f.desk.is_some() {
                "调度台"
            } else {
                "本地 Agent"
            };
            self.error.clear();
        }
        Ok(())
    }
    pub(super) fn run_agent(&mut self, mut a: Value) -> Result<()> {
        a["workspacePath"] = self.state["workspace"]["path"].clone();
        self.error.clear();
        let tx = self.tx.clone();
        let probe = matches!(s(&a["task"]), "probe" | "discover" | "flow");
        self.worker = Some(jobs::launch(
            &self.root,
            &self.scoped(a),
            &self.form.profiles,
            move |v| {
                let _ = tx.send(Event::Progress(v));
            },
        )?);
        self.progress = "任务已开始".into();
        if !probe {
            self.panel = "";
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role, Setup};
    #[test]
    fn manage_without_installed_clients() -> Result<()> {
        let dir = tempfile::tempdir()?;
        crate::support::seed(&dir.path().join("library"))?;
        let mut app = Studio::new(dir.path().join("library"))?;
        app.registry.path = dir.path().join("settings/profiles.json");
        let mut ui = Harness::with(
            Setup::new()
                .size(1320, 835)
                .theme(crate::theme())
                .fonts(cpui::FontSet::default()),
            app,
        );
        ui.click(Role::Button, "本地 Agent");
        ui.app.form = Form::default();
        ui.frame();
        ui.click(Role::Button, "管理 API");
        ui.frame();
        ui.click(Role::Button, "添加 Gemini");
        ui.frame();
        assert_eq!(
            forge_studio::api::endpoint(&ui.app.form.api.draft.base)?,
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert!(ui.app.form.api.draft.model.contains("flash"));
        ui.click(Role::Button, "保存 API");
        ui.frame();
        assert!(ui.app.error.contains("Google AI Studio"));
        assert!(ui.app.form.profiles.is_empty());
        ui.click(Role::Button, "取消");
        ui.frame();
        ui.click(Role::Button, "新增 API");
        ui.frame();
        assert!(ui.app.form.api.editing);
        let draft = &mut ui.app.form.api.draft;
        draft.base = "http://127.0.0.1:8080/v1".into();
        draft.model = "local-model".into();
        draft.name = "本地写作".into();
        ui.frame();
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("api-editor");
        }
        ui.click(Role::Button, "保存 API");
        ui.frame();
        assert_eq!(ui.app.form.profiles.len(), 1);
        ui.click(Role::Button, "设为主笔");
        ui.frame();
        ui.click(Role::Button, "保存分工");
        ui.frame();
        let saved = local::options(&ui.app.root);
        assert_eq!(saved["saved"]["writer"]["cli"], ui.app.form.profiles[0].id);
        assert!(!saved.to_string().contains("127.0.0.1"));
        ui.click(Role::Button, "管理 API");
        ui.frame();
        ui.click(Role::Button, "编辑");
        ui.frame();
        ui.click(Role::Button, "删除配置");
        ui.frame();
        ui.click(Role::Button, "确认删除");
        ui.frame();
        assert!(ui.app.registry.list()?.is_empty());
        ui.click(Role::Button, "返回分工");
        ui.frame();
        ui.click(Role::Button, "保存分工");
        ui.frame();
        assert!(ui.app.error.contains("移除"));
        Ok(())
    }
}
