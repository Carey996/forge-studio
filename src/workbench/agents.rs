use super::*;
use forge_studio::api::{GEMINI_BASE, Profile};
use std::path::Path;

#[derive(Default)]
pub(super) struct ApiEditor {
    pub(super) draft: Profile,
    original: Profile,
    key: String,
    clear: bool,
    confirm: bool,
    editing: bool,
    revision: u64,
}
impl ApiEditor {
    pub(super) fn dirty(&self) -> bool {
        self.editing && (self.original != self.draft || !self.key.is_empty() || self.clear)
    }
    fn edit(&mut self, profile: Profile) {
        *self = Self {
            original: profile.clone(),
            draft: profile,
            editing: true,
            revision: self.revision + 1,
            ..Default::default()
        };
    }
}

#[derive(Default)]
pub(super) struct AgentForm {
    pub(super) clients: Vec<(String, String)>,
    pub(super) profiles: Vec<Profile>,
    pub(super) api: ApiEditor,
    pub(super) picker: Option<models::Picker>,
    pub(super) secondary: String,
    pub(super) secondary_model: String,
    pub(super) parallel: bool,
    pub(super) writer: String,
    pub(super) reviewer: String,
    pub(super) writer_model: String,
    pub(super) review_model: String,
    pub(super) saved_roles: Option<([String; 6], bool)>,
    #[cfg(unix)]
    pub(super) roles_loaded: bool,
    pub(super) proposal: Option<u64>,
    pub(super) caps: Value,
    pub(super) caps_book: u64,
    caps_probe: Option<(u64, std::sync::mpsc::Receiver<Value>)>,
    caps_probed_book: Option<u64>,
}
impl AgentForm {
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
    fn roles(&self) -> ([String; 6], bool) {
        (
            [
                self.writer.clone(),
                self.writer_model.clone(),
                self.reviewer.clone(),
                self.review_model.clone(),
                self.secondary.clone(),
                self.secondary_model.clone(),
            ],
            self.parallel,
        )
    }
    pub(super) fn remember_roles(&mut self) {
        self.saved_roles = Some(self.roles());
    }
    pub(super) fn roles_dirty(&self) -> bool {
        self.saved_roles
            .as_ref()
            .is_some_and(|r| *r != self.roles())
    }
    fn pick_saved(clients: &[(String, String)], saved: &Value) -> String {
        let old = s(&saved["cli"]);
        if old.starts_with("api:") {
            return old.to_owned();
        }
        clients
            .iter()
            .find(|(v, _)| v == old)
            .or_else(|| clients.first())
            .map(|a| a.0.clone())
            .unwrap_or_default()
    }
    fn other_client(&self, reviewer: &str) -> String {
        self.clients
            .iter()
            .find(|v| v.0 != reviewer)
            .map(|c| c.0.clone())
            .unwrap_or_else(|| reviewer.to_owned())
    }
    pub(super) fn repair_secondary(&mut self) {
        if self.parallel
            && (self.secondary.is_empty()
                || self.secondary == self.reviewer && self.secondary_model == self.review_model)
        {
            self.secondary = self.other_client(&self.reviewer);
            self.secondary_model.clear();
        }
    }
    pub(super) fn load_clients(&mut self, options: &Value, mcp: bool) {
        self.clients = list(&options["names"])
            .iter()
            .map(s)
            .filter(|id| !mcp || capability(id).is_some_and(|c| c.mcp && !c.desktop))
            .map(|id| {
                let label = if mcp && id == "codebuddy" {
                    "WorkBuddy Code · CLI"
                } else {
                    capability(id).map_or_else(|| local::label(id), |c| c.name)
                };
                (id.into(), label.into())
            })
            .collect();
        if mcp {
            // Desktop integrations are file-based and work independently of installed CLIs.
            self.clients.extend(
                capability_catalog()
                    .into_iter()
                    .filter(|c| c.desktop && c.mcp)
                    .map(|c| (c.id.to_string(), c.name.to_string())),
            );
        }
    }
    fn set_pending_capabilities(&mut self, book: u64, names: &[&str], ide_installed: bool) {
        self.caps = pending_capability_rows(names, ide_installed);
        self.caps_book = book;
        self.caps_probed_book = None;
        self.caps_probe = None;
    }
    pub(super) fn load_roles(&mut self, options: &Value) {
        let saved = &options["saved"];
        self.update_choices();
        self.writer = Self::pick_saved(&self.clients, &saved["writer"]);
        self.reviewer = Self::pick_saved(&self.clients, &saved["reviewer"]);
        if saved["writer"]["cli"] == self.writer {
            self.writer_model = s(&saved["writer"]["model"]).into();
        }
        if saved["reviewer"]["cli"] == self.reviewer {
            self.review_model = s(&saved["reviewer"]["model"]).into();
        } else if saved["reviewer"].is_null() && self.clients.iter().any(|c| c.0 == "dsh") {
            self.reviewer = "dsh".into();
            self.review_model = "deepseek-flash".into();
        }
        self.parallel = saved["secondary"].is_object();
        self.secondary = Self::pick_saved(&self.clients, &saved["secondary"]);
        if saved["secondary"]["cli"] == self.secondary {
            self.secondary_model = s(&saved["secondary"]["model"]).into();
        }
        if !self.parallel {
            let secondary = self.other_client(&self.reviewer);
            self.secondary = secondary;
        }
        self.update_choices();
    }
    fn slot(cli: &str, model: &str) -> Value {
        json!({"cli": cli, "model": model.trim()})
    }
    fn profile_request(task: &str, cli: &str) -> Value {
        json!({
            "task": task,
            "reviewer": Self::slot(cli, ""),
            "writer": Self::slot("", ""),
        })
    }
    pub(super) fn assignment_request(&self, task: &str) -> Value {
        let mut a = json!({
            "task": task,
            "proposal": self.proposal,
            "writer": Self::slot(&self.writer, &self.writer_model),
            "reviewer": Self::slot(&self.reviewer, &self.review_model),
        });
        if self.parallel {
            a["secondary"] = Self::slot(&self.secondary, &self.secondary_model);
        }
        a
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClientCapability {
    id: &'static str,
    name: &'static str,
    proactive: bool,
    mcp: bool,
    desktop: bool,
}

const ACP_CLIENT: ClientCapability = ClientCapability {
    id: "codebuddy-acp",
    name: "WorkBuddy · ACP",
    proactive: true,
    mcp: false,
    desktop: false,
};
const DESKTOP_CLIENTS: [ClientCapability; 2] = [
    ClientCapability {
        id: "codebuddy-ide",
        name: "CodeBuddy CN · IDE",
        proactive: false,
        mcp: true,
        desktop: true,
    },
    ClientCapability {
        id: "workbuddy",
        name: "WorkBuddy · 桌面版",
        proactive: false,
        mcp: true,
        desktop: true,
    },
];

fn capability(id: &str) -> Option<ClientCapability> {
    if let Some(entry) = local::CLIENTS.iter().find(|c| c.0 == id) {
        return Some(ClientCapability {
            id: entry.0,
            name: entry.1,
            proactive: true,
            mcp: matches!(entry.0, "codex" | "claude" | "codebuddy" | "gemini"),
            desktop: false,
        });
    }
    if id == ACP_CLIENT.id {
        return Some(ACP_CLIENT);
    }
    DESKTOP_CLIENTS.iter().copied().find(|c| c.id == id)
}

fn capability_catalog() -> Vec<ClientCapability> {
    local::CLIENTS
        .iter()
        .filter_map(|(id, _)| capability(id))
        .chain(std::iter::once(ACP_CLIENT))
        .chain(DESKTOP_CLIENTS)
        .collect()
}

fn capability_installed(client: &ClientCapability) -> bool {
    match client.id {
        "codebuddy-ide" => ide::installed(),
        // File-based desktop integration works independently of an installed CLI.
        "workbuddy" => true,
        _ => local::executable(client.id).is_some(),
    }
}

fn capability_rows(
    clients: &[ClientCapability],
    mut installed: impl FnMut(&ClientCapability) -> bool,
    mut authorized: impl FnMut(&ClientCapability) -> (Vec<String>, String),
) -> Value {
    Value::Array(
        clients
            .iter()
            .map(|client| {
                let ok = installed(client);
                let (authorized, error) = if ok && client.mcp {
                    authorized(client)
                } else {
                    (Vec::new(), String::new())
                };
                json!({
                    "id": client.id,
                    "name": client.name,
                    "installed": ok,
                    "proactive": client.proactive,
                    "mcp": client.mcp,
                    "desktop": client.desktop,
                    "authorized": authorized,
                    "error": error,
                })
            })
            .collect(),
    )
}

fn pending_capability_rows(names: &[&str], ide_installed: bool) -> Value {
    capability_rows(
        &capability_catalog(),
        |client| match client.id {
            "codebuddy-ide" => ide_installed,
            "workbuddy" => true,
            _ => names.contains(&client.id),
        },
        |_| (Vec::new(), String::new()),
    )
}

fn mcp_authorized(root: &Path, book: u64, id: &str, exe: &Path) -> (Vec<String>, String) {
    let mut authorized = Vec::new();
    let mut error = String::new();
    if !exe.is_file() {
        return (
            authorized,
            "找不到 forge-mcp，无法核对当前作品配置".into(),
        );
    }
    match connect::Registry::new(root, book, id, exe.to_path_buf()) {
        Ok(manager) => {
            for (role, label, _) in MCP_ROLES {
                match manager.change("status", role) {
                    Ok(value) if value["status"] == "on" => {
                        authorized.push(label.to_owned());
                    }
                    Ok(value) if value["status"] == "conflict" => {
                        error = format!("{label}配置冲突或已禁用");
                    }
                    Ok(_) => {}
                    Err(e) => {
                        error = format!("{e:#}");
                        break;
                    }
                }
            }
        }
        Err(e) => error = format!("{e:#}"),
    }
    (authorized, error)
}

fn probe_capabilities(root: &Path, book: u64, exe: &Path) -> Value {
    capability_rows(
        &capability_catalog(),
        capability_installed,
        |client| mcp_authorized(root, book, client.id, exe),
    )
}

impl Studio {
    pub(super) fn show_local_agent(&mut self) -> Result<()> {
        self.show(if cfg!(unix) {
            Panel::ChapterTask
        } else {
            Panel::LocalAgent
        })
    }
    pub(super) fn init_agent_panel(&mut self, panel: Panel) -> Result<()> {
        let options = local::options(&self.root);
        #[cfg(unix)]
        {
            self.form.agent.roles_loaded = matches!(panel, Panel::LocalAgent | Panel::ApiManager | Panel::Dispatch);
        }
        let mcp = panel == Panel::Mcp;
        self.form.agent.load_clients(&options, mcp);
        self.form.client = self
            .form
            .agent
            .clients
            .first()
            .map(|a| a.0.clone())
            .unwrap_or_default();
        self.form.role = "reader".into();
        self.form.ide.installed = ide::installed();
        let book = self.scope().map(|s| s.book).unwrap_or_default();
        let names: Vec<_> = list(&options["names"]).iter().map(s).collect();
        self.form
            .agent
            .set_pending_capabilities(book, &names, self.form.ide.installed);
        if mcp {
            self.form.ide.active = false;
            self.form.ide.page = ide::Page::Setup;
            self.form.mcp_roles = [false, true, true, false, false];
            self.form.mcp_status = json!({});
            self.form.mcp_results = Value::Null;
            self.form.mcp_verify = Value::Null;
            self.form.mcp_remove = false;
            let roles = MCP_ROLES.iter().map(|r| r.0.to_string()).collect();
            self.request_mcp_roles("status", roles, false);
            return Ok(());
        }
        match self.registry.list() {
            Ok(profiles) => self.form.agent.profiles = profiles,
            Err(e) => self.error = e.to_string(),
        }
        self.form.agent.load_roles(&options);
        if matches!(panel, Panel::LocalAgent | Panel::ApiManager | Panel::Dispatch) {
            self.form.agent.remember_roles();
        }
        if panel == Panel::ApiManager
            && let Ok(scope) = self.scope()
        {
            self.refresh_client_capabilities(scope.book);
        }
        Ok(())
    }
    fn refresh_client_capabilities(&mut self, book: u64) -> bool {
        let exe = PathBuf::from(s(&self.state["exe"]));
        let root = self.root.clone();
        let ide_installed = self.form.ide.installed;
        let agent = &mut self.form.agent;
        if let Some((probe_book, rx)) = agent.caps_probe.take() {
            if probe_book == book {
                match rx.try_recv() {
                    Ok(value) => {
                        agent.caps = value;
                        agent.caps_book = book;
                        agent.caps_probed_book = Some(book);
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        agent.caps_probe = Some((probe_book, rx));
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        if let Some(rows) = agent.caps.as_array_mut() {
                            for row in rows {
                                if row["mcp"] == true
                                    && row["installed"] == true
                                    && row["error"] == ""
                                {
                                    row["error"] = json!("未能读取客户端状态，请重新打开页面");
                                }
                            }
                        }
                        agent.caps_probed_book = Some(book);
                    }
                }
            }
        }
        if agent.caps.is_null() || agent.caps_book != book {
            agent.caps = pending_capability_rows(&[], ide_installed);
            agent.caps_book = book;
            agent.caps_probed_book = None;
            agent.caps_probe = None;
        }
        if agent.caps_probe.is_none() && agent.caps_probed_book != Some(book) {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let value = probe_capabilities(&root, book, &exe);
                let _ = tx.send(value);
            });
            agent.caps_probe = Some((book, rx));
        }
        agent.caps_probe.is_some()
    }
    pub(super) fn api_manager(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        if !self.form.agent.api.editing {
            match self.scope() {
                Ok(scope) => {
                    if self.refresh_client_capabilities(scope.book) {
                        ui.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                }
                Err(_) => {
                    self.form.agent.caps = json!([]);
                    self.form.agent.caps_book = 0;
                    self.form.agent.caps_probed_book = None;
                    self.form.agent.caps_probe = None;
                }
            }
        }
        let f = &mut self.form;
        let api = &mut f.agent.api;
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
                f.agent.picker = Some(models::Picker::api(
                    &api.draft,
                    &api.key,
                    api.clear,
                    &f.agent.profiles,
                )?);
                self.error.clear();
                return Ok(());
            }
            if save || remove || cancel {
                if save {
                    let id = self.registry.save(
                        &mut f.agent.profiles,
                        api.draft.clone(),
                        &api.key,
                        api.clear,
                    )?;
                    if f.agent.reviewer.is_empty() {
                        f.agent.reviewer = id.clone();
                    }
                    if f.agent.writer.is_empty() {
                        f.agent.writer = id;
                    }
                    self.notice = "服务已保存，可在分工中选择".into();
                }
                if remove {
                    self.registry.remove(&mut f.agent.profiles, &api.draft.id)?;
                    self.notice = "配置已删除".into();
                }
                *api = ApiEditor {
                    revision: api.revision,
                    ..Default::default()
                };
                f.agent.update_choices();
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
            if let Some(origin) = f.return_panel {
                back = tool(
                    ui,
                    I::ChevronLeft,
                    if origin == Panel::Dispatch {
                        "返回调度台"
                    } else {
                        "返回分步任务"
                    },
                );
            }
            ui.spacer();
            if back {
                return;
            }
            a2a = ui.button("添加 A2A").outline().clicked();
            gemini = ui.button("添加 Gemini").outline().clicked();
            add = ui.button("新增 API").primary().icon(I::Plus).clicked();
        });
        if back {
            self.panel = f.return_panel.take();
            self.error.clear();
            return Ok(());
        }
        ui.text("API 与 A2A").font_semibold().text_size(18);
        info(
            ui,
            "可为同一家服务保存多套模型和密钥。测试会向所选服务发送示例句，可能消耗少量额度，不发送书稿。",
        );
        if !f.status.is_empty() {
            info(ui, &f.status);
        }
        if f.agent.profiles.is_empty() {
            info(
                ui,
                "还没有接口。添加一套 OpenAI 兼容 API 后，无需安装外部客户端即可写作和校验。",
            );
        }
        let mut action = None;
        for (index, p) in f.agent.profiles.iter().enumerate() {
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
        ui.text("本地客户端").font_semibold().text_size(18);
        info(
            ui,
            "根据本机可执行文件、桌面集成与现有 MCP 配置核对；打开本页只读取状态，不注册服务、不调用模型。主动调用与 MCP 接入相互独立。桌面版和 IDE 客户端仅支持外部协作的 MCP 接入。",
        );
        let checking =
            f.agent.caps_probe.is_some() || f.agent.caps_probed_book != Some(f.agent.caps_book);
        for row in list(&f.agent.caps) {
            let installed = row["installed"] == true;
            let mcp = row["mcp"] == true;
            ui.column()
                .w_fill()
                .gap(2)
                .rounded_lg()
                .p(7)
                .bg(Color::hex(0xf5f4ef))
                .children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.text(s(&row["name"]))
                            .font_semibold()
                            .text_size(14)
                            .w_fill();
                        ui.text(format!(
                            "{}   ·   主动调用：{}   ·   MCP：{}",
                            if row["id"] == "workbuddy" { "安装状态未知" } else if installed { "已安装" } else { "未检测到" },
                            if row["proactive"] == true { "支持" } else { "不支持" },
                            if mcp { "支持" } else { "不支持" }
                        ))
                        .text_size(12)
                        .text_color(Color::hex(if installed { 0x347454 } else { 0x867f72 }));
                    });
                    let authorized = list(&row["authorized"]);
                    let auth = if !mcp {
                        "当前作品授权：不适用".to_string()
                    } else if !installed {
                        "未检测到客户端，未核对配置".to_string()
                    } else if !s(&row["error"]).is_empty() {
                        format!("当前作品授权检测失败 · {}", s(&row["error"]))
                    } else if checking {
                        "正在检测当前作品授权…".to_string()
                    } else if authorized.is_empty() {
                        "当前作品未授权".to_string()
                    } else {
                        format!(
                            "当前作品已授权：{}",
                            authorized.iter().map(s).collect::<Vec<_>>().join("、")
                        )
                    };
                    ui.text(auth)
                        .text_size(12)
                        .w_fill()
                        .text_color(Color::hex(if authorized.is_empty() {
                            0x867f72
                        } else {
                            0x347454
                        }));
                });
        }
        ui.separator();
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
            match op {
                "edit" => {
                    let profile = f.agent.profiles[index].clone();
                    api.edit(profile);
                }
                "test" | "discover" => {
                    f.status.clear();
                    let id = f.agent.profiles[index].id.clone();
                    let a = AgentForm::profile_request(
                        if op == "test" { "probe" } else { "discover" },
                        &id,
                    );
                    return self.run_agent(a);
                }
                _ => {
                    let id = f.agent.profiles[index].id.clone();
                    f.return_panel.get_or_insert(Panel::LocalAgent);
                    f.agent.choose(op, id);
                    f.agent.update_choices();
                    back = true;
                }
            }
        }
        if back {
            self.panel = f.return_panel.take();
            self.error.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role, Setup};
    fn find_row<'a>(rows: &'a [Value], id: &str) -> &'a Value {
        rows.iter()
            .find(|r| r["id"] == id)
            .unwrap_or_else(|| panic!("missing capability row {id}"))
    }

    #[test]
    fn capability_catalog_covers_local_acp_and_desktop_clients() {
        let catalog = capability_catalog();
        for (id, name) in local::CLIENTS {
            let client = capability(id).expect("local client in catalog");
            assert_eq!(client.name, *name);
            assert!(client.proactive && !client.desktop);
            assert_eq!(
                client.mcp,
                matches!(*id, "codex" | "claude" | "codebuddy" | "gemini")
            );
        }
        let acp = capability("codebuddy-acp").expect("ACP in catalog");
        assert!(acp.proactive && !acp.mcp && !acp.desktop);
        for id in ["workbuddy", "codebuddy-ide"] {
            let desktop = capability(id).expect("desktop client in catalog");
            assert!(desktop.mcp && !desktop.proactive && desktop.desktop);
            assert!(catalog.iter().any(|c| c.id == id));
        }
        assert!(capability("unknown").is_none());
        assert_eq!(catalog.len(), local::CLIENTS.len() + 3);
    }

    #[test]
    fn capability_rows_keep_installation_support_and_authorization_separate() {
        let catalog = capability_catalog();
        let mut probed = Vec::new();
        let rows = capability_rows(
            &catalog,
            |client| matches!(client.id, "codex" | "dsh" | "workbuddy"),
            |client| {
                probed.push(client.id);
                (vec!["校验员".to_string()], "检测失败".to_string())
            },
        );
        let rows = rows.as_array().expect("rows");

        let codex = find_row(rows, "codex");
        assert_eq!(codex["installed"], true);
        assert_eq!(codex["proactive"], true);
        assert_eq!(codex["mcp"], true);
        assert_eq!(codex["authorized"], json!(["校验员"]));
        assert_eq!(codex["error"], "检测失败");

        let dsh = find_row(rows, "dsh");
        assert_eq!(dsh["installed"], true);
        assert_eq!(dsh["mcp"], false);
        assert_eq!(dsh["authorized"], json!([]));
        assert_eq!(dsh["error"], "");

        let claude = find_row(rows, "claude");
        assert_eq!(claude["installed"], false);
        assert_eq!(claude["mcp"], true);
        assert_eq!(claude["authorized"], json!([]));
        assert_eq!(claude["error"], "");

        let workbuddy = find_row(rows, "workbuddy");
        assert_eq!(workbuddy["installed"], true);
        assert_eq!(workbuddy["proactive"], false);
        assert_eq!(workbuddy["mcp"], true);
        assert_eq!(workbuddy["desktop"], true);
        assert_eq!(probed, ["codex", "workbuddy"]);
    }

    #[test]
    fn selectors_use_the_catalog_and_preserve_api_and_a2a() {
        let names = ["codex", "dsh", "codebuddy", "codebuddy-acp"];
        let pending = pending_capability_rows(&names, false);
        let rows = pending.as_array().expect("rows");
        assert_eq!(find_row(rows, "codex")["installed"], true);
        assert_eq!(find_row(rows, "codebuddy-ide")["installed"], false);
        assert_eq!(find_row(rows, "workbuddy")["installed"], true);
        assert_eq!(find_row(rows, "codebuddy-ide")["mcp"], true);
        assert_eq!(find_row(rows, "codebuddy-ide")["proactive"], false);

        let options = json!({"names": names});
        let mut form = AgentForm::default();
        form.load_clients(&options, false);
        let local: Vec<_> = form.clients.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(local, ["codex", "dsh", "codebuddy", "codebuddy-acp"]);
        assert!(!local.contains(&"workbuddy") && !local.contains(&"codebuddy-ide"));

        form.load_clients(&options, true);
        let mcp: Vec<_> = form.clients.iter().map(|c| c.0.as_str()).collect();
        assert_eq!(
            mcp,
            ["codex", "codebuddy", "codebuddy-ide", "workbuddy"]
        );
        assert_eq!(form.clients[1].1, "WorkBuddy Code · CLI");

        form.profiles = serde_json::from_value(json!([
            {
                "id": "api:one",
                "name": "One",
                "base": "https://example.com/v1",
                "model": "model",
            },
            {
                "a2a": true,
                "id": "api:remote",
                "name": "Remote",
                "base": "https://agent.example.com",
                "model": "",
            },
        ]))
        .expect("profiles");
        form.update_choices();
        for (id, prefix) in [("api:one", "API · "), ("api:remote", "A2A · ")] {
            let (_, label) = form.clients.iter().find(|c| c.0 == id).expect(id);
            assert!(label.starts_with(prefix), "{label}");
        }
        form.choose("writer", "api:remote".into());
        assert_eq!(
            form.assignment_request("flow")["writer"]["cli"],
            "api:remote"
        );
    }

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
        ui.click(Role::Button, "自动创作");
        #[cfg(unix)]
        {
            ui.frame();
            ui.click(Role::Button, "分步任务");
            ui.frame();
        }
        ui.app.form = Form::default();
        ui.frame();
        ui.click(Role::Button, "管理 API");
        ui.frame();
        ui.click(Role::Button, "添加 Gemini");
        ui.frame();
        assert_eq!(
            forge_studio::api::endpoint(&ui.app.form.agent.api.draft.base)?,
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert!(ui.app.form.agent.api.draft.model.contains("flash"));
        ui.click(Role::Button, "保存 API");
        ui.frame();
        assert!(ui.app.error.contains("Google AI Studio"));
        assert!(ui.app.form.agent.profiles.is_empty());
        ui.click(Role::Button, "取消");
        ui.frame();
        ui.click(Role::Button, "新增 API");
        ui.frame();
        assert!(ui.app.form.agent.api.editing);
        let draft = &mut ui.app.form.agent.api.draft;
        draft.base = "http://127.0.0.1:8080/v1".into();
        draft.model = "local-model".into();
        draft.name = "本地写作".into();
        ui.app.close_sheet();
        assert!(ui.app.form.discard);
        ui.frame();
        ui.click(Role::Button, "继续编辑");
        ui.frame();
        assert_eq!(ui.app.form.agent.api.draft.name, "本地写作");
        ui.frame();
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("api-editor");
        }
        ui.click(Role::Button, "保存 API");
        ui.frame();
        assert_eq!(ui.app.form.agent.profiles.len(), 1);
        ui.click(Role::Button, "设为主笔");
        ui.frame();
        ui.click(Role::Button, "保存分工");
        ui.frame();
        let saved = local::options(&ui.app.root);
        assert_eq!(
            saved["saved"]["writer"]["cli"],
            ui.app.form.agent.profiles[0].id
        );
        assert!(!saved.to_string().contains("127.0.0.1"));
        ui.app.close_sheet();
        ui.frame();
        ui.click(Role::Button, "Agent 管理");
        ui.frame();
        ui.click(Role::Button, "设为主笔");
        ui.frame();
        assert_eq!(ui.app.panel, Some(Panel::LocalAgent));
        ui.click(Role::Button, "管理 API");
        ui.frame();
        ui.click(Role::Button, "编辑");
        ui.frame();
        ui.click(Role::Button, "删除配置");
        ui.frame();
        ui.click(Role::Button, "确认删除");
        ui.frame();
        assert!(ui.app.registry.list()?.is_empty());
        ui.click(Role::Button, "返回分步任务");
        ui.frame();
        ui.click(Role::Button, "保存分工");
        ui.frame();
        assert!(ui.app.error.contains("移除"));
        Ok(())
    }
}
