use super::*;
const PROVIDERS: &[(&str, &str)] = &[
    ("tencent", "腾讯文档"),
    ("notion", "Notion"),
    ("google", "Google 文档"),
    ("mcp", "通用 MCP"),
];
const TARGETS: &[(&str, &str)] = &[
    ("body", "本章正文"),
    ("outline", "本章细纲"),
    ("plan", "全书大纲"),
    ("lore", "故事设定"),
];
#[derive(Default)]
pub(super) struct Documents {
    services: Value,
    results: Value,
    folder_input: String,
    folders: Value,
    unbind: bool,
    auth: Value,
    poll_at: Option<Instant>,
    preview: Value,
    warning: String,
    target: String,
    server: String,
    address: String,
    query: String,
    manage: bool,
    manual: bool,
    personal: bool,
    provider: String,
    alias: String,
    url: String,
    token: String,
    credentials: Option<PathBuf>,
    drive: bool,
    remove: String,
    confirm: bool,
    action: String,
    operation: String,
}
impl Documents {
    pub(super) fn new() -> Self {
        Self {
            target: "body".into(),
            provider: "tencent".into(),
            alias: "tencent".into(),
            ..Default::default()
        }
    }
    fn link(&self, book: &Manuscript<'_>) -> Value {
        let k = match self.target.as_str() {
            "body" | "outline" => format!("{}:{}", self.target, book.scope.chapter),
            _ => self.target.clone(),
        };
        book.links.get(k.as_str()).cloned().unwrap_or(Value::Null)
    }
    fn choose(&mut self, book: &Manuscript<'_>, prefer: Option<&str>) {
        let link = self.link(book);
        let name = prefer.unwrap_or_else(|| s(&link["name"]));
        let servers = list(&self.services);
        self.server = servers
            .iter()
            .find(|v| v["name"] == name)
            .or(servers.first())
            .map(|v| s(&v["name"]).into())
            .unwrap_or_default();
        if let Some(server) = book.cloud_folder["server"].as_str() {
            self.server = server.to_owned();
        }
        self.folders = Value::Null;
        self.folder_input.clear();
        self.unbind = false;
        self.query.clear();
        self.address = if link["name"] == self.server {
            s(&link["document"]).into()
        } else {
            String::new()
        };
        self.results = Value::Null;
        self.preview = Value::Null;
        self.confirm = false;
    }
    fn sync(&self, action: &str) -> Value {
        json!({"action":action,"target":self.target,"server":self.server,"document":self.address.trim(),"token":self.preview["token"],"resolve":self.confirm&&action=="pull"})
    }
    fn compare(&mut self, ui: &mut Ui<'_>) -> Option<Value> {
        let p = &self.preview;
        let conflict = p["state"] == "conflict";
        ui.text(match s(&p["state"]) {
            "same" => "两端一致",
            "local" => "本地有改动",
            "remote" => "云端有改动",
            _ => "内容不同，未自动合并",
        })
        .font_semibold()
        .text_size(18);
        info(ui, format!("{}   ·   {}", self.server, s(&p["document"])));
        ui.row().w_fill().h(320).gap(10).children(|ui| {
            for (k, t) in [("local", "本地"), ("cloud", "云端")] {
                ui.column().fill().gap(8).children(|ui| {
                    ui.text(format!("{}   ·   {} 字", t, count(s(&p[k]))))
                        .font_semibold();
                    ui.scroll()
                        .fill()
                        .bg(Color::hex(0xf5f4ef))
                        .p(12)
                        .children(|ui| {
                            ui.text(s(&p[k])).w_fill().line_height(23);
                        });
                });
            }
        });
        if conflict {
            info(
                ui,
                "双方有改动或缺少共同版本。拉取将替换本地内容，旧版可从历史记录恢复。",
            );
        }
        if list(&p["actions"]).iter().any(|v| v == "update") {
            info(ui, "腾讯文档单段更新没有原子版本控制，请暂停其他端编辑。");
        }
        let mut next = None;
        let actions = p["actions"].clone();
        ui.row().gap(6).children(|ui| {
            for op in list(&actions).iter().map(s) {
                let label = match op {
                    "pull" if self.confirm => "确认保留旧版并拉取",
                    "pull" => "拉取并保留旧版",
                    "update" => "更新原文档单段",
                    "push" => "推送到原文档",
                    "copy" => "推送为新副本",
                    "link" => "记录关联",
                    _ => continue,
                };
                if ui.button(label).primary().clicked() {
                    if conflict && op == "pull" && !self.confirm {
                        self.confirm = true;
                    } else {
                        next = Some(self.sync(op));
                    }
                }
            }
        });
        if ui.button("返回").outline().clicked() {
            self.preview = Value::Null;
            self.confirm = false;
        }
        next
    }
    pub(super) fn loading(&self) -> &'static str {
        match (self.action.as_str(), self.operation.as_str()) {
            ("list-folders", _) => "第 2 步 · 账号已连接，正在读取可绑定的腾讯文档文件夹…",
            ("config", "tencent-poll" | "tencent-finish") => "第 1 步 · 正在确认腾讯文档授权…",
            ("bind-folder", _) => "正在核对文件夹访问权限…",
            _ => "正在处理，请稍候…",
        }
    }
    fn accounts(&mut self, ui: &mut Ui<'_>, bound: bool) -> Result<Option<Value>> {
        if !self.warning.is_empty() {
            info(ui, &self.warning);
        }
        let mut cfg = None;
        if self.personal {
            ui.text("腾讯文档 · 个人 Token")
                .font_semibold()
                .text_size(18);
            info(
                ui,
                "从腾讯文档官方页面获取个人 Token，粘贴后仅向腾讯文档官方接口验证。验证通过后保存到本机，不要把 Token 发给其他人。",
            );
            if ui
                .button("打开腾讯文档 Token 管理页")
                .icon(I::ExternalLink)
                .outline()
                .clicked()
            {
                open("https://docs.qq.com/open/auth/mcp.html")?;
            }
            ui.text_input(&mut self.token)
                .password()
                .w_fill()
                .aria_label("腾讯文档个人 Token")
                .placeholder("粘贴个人 Token，无需 Bearer 前缀")
                .max_length(16384);
            ui.row().gap(10).children(|ui|{
                if ui.button("验证并保存账号").primary().disabled(self.token.trim().is_empty()).clicked(){
                    cfg=Some(json!({"name":self.alias.trim(),"operation":"tencent-token","attemptId":self.auth["id"],"token":self.token.trim()}));
                }
                if ui.button("返回授权").outline().clicked(){
                    self.personal=false;
                    self.token.clear();
                }
            });
            return Ok(cfg);
        }
        if !self.auth.is_null() {
            let tencent = self.provider == "tencent";
            if tencent {
                ui.text(format!(
                    "第 1 步 · 等待腾讯文档授权 · {}",
                    s(&self.auth["name"])
                ))
                .font_semibold()
                .text_size(18);
                info(
                    ui,
                    "请在浏览器中确认授权。叙炉会自动保存账号并显示文件夹列表。10 分钟内重开面板可以继续，退出应用后需重新授权。",
                );
            } else {
                info(
                    ui,
                    "请在系统浏览器完成授权，10 分钟内返回保存。请勿转发授权链接。",
                );
            }
            let request = |op: &str| {
                let kind = if tencent { "tencent" } else { "oauth" };
                json!({"name":self.auth["name"],"operation":format!("{kind}-{op}"),"attemptId":self.auth["id"]})
            };
            ui.row().gap(8).children(|ui| {
                if ui.button("已授权，保存服务").primary().clicked() {
                    cfg = Some(request("finish"));
                }
                if tencent && ui.button("重新打开同一授权页").outline().clicked() {
                    cfg = Some(request("start"));
                }
                if ui.button("取消授权").ghost().clicked() {
                    cfg = Some(request("cancel"));
                }
            });
            if tencent {
                ui.separator();
                info(
                    ui,
                    "网页显示成功，但仍未确认？也可以用腾讯文档个人 Token 连接。",
                );
                if ui.button("使用个人 Token").outline().clicked() {
                    self.token.clear();
                    self.personal = true;
                }
            }
            return Ok(cfg);
        }
        if !self.remove.is_empty() {
            info(
                ui,
                format!(
                    "移除 {} 的本机凭据？文档及关联会保留，平台授权需单独撤销。",
                    self.remove
                ),
            );
            if ui.button("确认移除").danger().clicked() {
                cfg = Some(json!({"operation":"remove","name":self.remove}));
            }
            if ui.button("取消").ghost().clicked() {
                self.remove.clear();
            }
            return Ok(cfg);
        }
        if bound || !list(&self.services).is_empty() {
            if ui.button("返回同步").link().clicked() {
                self.manage = false;
                self.token.clear();
            }
            for v in list(&self.services) {
                let name = s(&v["name"]);
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.text(format!("{}   ·   {}", name, s(&v["provider"])))
                        .truncate()
                        .w_fill();
                    if ui.button("测试").outline().clicked() {
                        cfg = Some(json!({"name":name,"operation":"test"}));
                    }
                    if v["environment"] != true && ui.button("移除").ghost().clicked() {
                        self.remove = name.into();
                    }
                });
            }
            ui.separator();
        }
        ui.text("连接文档账号").font_semibold().text_size(18);
        if ui
            .select(&mut self.provider, &choices(PROVIDERS))
            .w_fill()
            .changed()
        {
            self.alias = self.provider.clone();
            self.token.clear();
            self.url.clear();
            self.manual = false;
        }
        if self.provider == "tencent" && !bound {
            info(
                ui,
                "第 1 步 · 连接腾讯文档。确认授权后会保存到本机，并自动进入第 2 步选择本书文件夹。",
            );
        }
        ui.text_input(&mut self.alias)
            .w_fill()
            .placeholder("服务别名")
            .max_length(40);
        if self.provider != "mcp" {
            if self.provider == "google" {
                if ui
                    .button(if self.credentials.is_some() {
                        "重新选择客户端 JSON"
                    } else {
                        "选择 Google 桌面客户端 JSON"
                    })
                    .outline()
                    .clicked()
                {
                    ui.show_file_dialog(
                        "oauth",
                        FileDialog::open_file().filter("OAuth", &["json"]),
                    );
                }
                if let Some(paths) = ui.file_dialog_result("oauth") {
                    self.credentials = paths.first().cloned();
                }
                ui.checkbox(
                    &mut self.drive,
                    "允许读取 Drive 文件元数据（绑定云端文件夹必需）",
                );
            }
            if ui
                .button("打开浏览器授权")
                .icon(I::ExternalLink)
                .primary()
                .clicked()
            {
                let mut a = json!({"name":self.alias.trim(),"provider":self.provider,"operation":if self.provider=="tencent"{"tencent-start"}else{"oauth-start"}});
                if self.provider == "google" {
                    let path = self
                        .credentials
                        .as_ref()
                        .context("请选择 Google 桌面客户端 JSON")?;
                    ensure!(
                        path.is_file() && path.metadata()?.len() <= 65536,
                        "客户端文件无效"
                    );
                    let v: Value = serde_json::from_slice(&std::fs::read(path)?)?;
                    a["clientId"] = v["installed"]["client_id"].clone();
                    a["clientSecret"] = v["installed"]["client_secret"].clone();
                    a["driveSearch"] = json!(self.drive);
                }
                cfg = Some(a);
            }
            if self.provider == "tencent" && ui.button("使用个人 Token").outline().clicked() {
                self.token.clear();
                self.personal = true;
            }
            ui.checkbox(&mut self.manual, "手动配置令牌或服务地址");
        }
        if self.manual || self.provider == "mcp" {
            ui.text_input(&mut self.url)
                .w_fill()
                .placeholder("HTTPS 服务地址，官方服务可留空");
            ui.text_input(&mut self.token)
                .w_fill()
                .password()
                .placeholder("访问令牌");
            info(ui, "自定义地址会收到令牌，请仅填写可信地址。");
            ui.row().gap(8).children(|ui|{
                for (op,label) in [("test","测试连接"),("save","保存服务")]{
                    if ui.button(label).outline().clicked(){cfg=Some(json!({"operation":op,"name":self.alias.trim(),"provider":self.provider,"url":self.url.trim(),"token":self.token.trim()}));}
                }
            });
        }
        info(
            ui,
            "凭据明文保存在本机独立文件中。书库和写作 Agent 无法通过文档接口获取凭据。",
        );
        Ok(cfg)
    }
    fn bind_folder(&mut self, ui: &mut Ui<'_>, provider: &str) -> Option<Value> {
        let mut req = None;
        let page = provider == "notion";
        ui.text(if page {
            "本书的 Notion 父页面"
        } else if provider == "tencent" {
            "第 2 步 · 选择本书的腾讯文档文件夹"
        } else {
            "本书的云端文件夹"
        })
        .font_semibold()
        .text_size(18);
        info(
            ui,
            match provider {
                "tencent" => {
                    "账号已连接。点击下方文件夹或粘贴链接，然后点「验证并绑定」。范围包括最多五层子目录，跳过快捷方式。"
                }
                "google" => {
                    "粘贴 Google Drive 文件夹链接或 ID。仅同步直属文档，需要 Drive 文件元数据读取权限。"
                }
                _ => "粘贴 Notion 父页面链接或 ID。只识别直属子页面，普通链接不会列入。",
            },
        );
        ui.text_input(&mut self.folder_input)
            .w_fill()
            .placeholder(if page {
                "父页面链接或 ID"
            } else {
                "文件夹链接或 ID"
            });
        info(
            ui,
            "正文、大纲、设定和资料共用此目录。绑定只核对目录，不会上传或下载书稿。",
        );
        ui.row().items_center().gap(8).children(|ui| {
            if ui
                .button("验证并绑定")
                .primary()
                .disabled(self.folder_input.trim().is_empty())
                .clicked()
            {
                req = Some(json!({
                    "action":"bind-folder", "confirmed":true,
                    "server":self.server, "folderId":self.folder_input.trim()
                }));
            }
            if provider == "tencent" && ui.button("从腾讯文档首页选择").outline().clicked()
            {
                req = Some(json!({"action":"list-folders","server":self.server}));
            }
        });
        if !self.folders.is_null() && list(&self.folders["folders"]).is_empty() {
            info(ui, "首页未找到文件夹，可直接粘贴链接。");
        }
        for item in list(&self.folders["folders"]) {
            let id = s(&item["id"]);
            let button = ui.button(format!("{}   ·   {}", s(&item["title"]), id));
            let button = if self.folder_input.trim() == id {
                button.primary()
            } else {
                button.outline()
            };
            if button.clicked() {
                self.folder_input = id.to_owned();
            }
        }
        req
    }
    fn select_document(&mut self, ui: &mut Ui<'_>, book: &Manuscript<'_>) -> Option<Value> {
        let mut req = None;
        if ui.button("管理服务").outline().icon(I::Settings).clicked() {
            self.manage = true;
        }
        let folder = book.cloud_folder;
        if folder.is_null() {
            if list(&self.services).is_empty() {
                info(ui, "请先连接文档账号。");
                return None;
            }
            let services: Vec<_> = list(&self.services)
                .iter()
                .map(|v| {
                    (
                        s(&v["name"]).to_string(),
                        format!("{}   ·   {}", s(&v["provider"]), s(&v["name"])),
                    )
                })
                .collect();
            if ui.select(&mut self.server, &services).w_fill().changed() {
                self.choose(book, Some(&self.server.clone()));
            }
        } else {
            ui.text(format!("本书云端文件夹 · {}", s(&folder["title"])))
                .w_fill()
                .font_semibold()
                .text_size(18);
            info(ui, format!("{}   ·   {}", self.server, s(&folder["id"])));
            if self.unbind {
                info(
                    ui,
                    "解除绑定后，本书原有的文档关联将失效。两端文件均保留，重新绑定后需再次对照。",
                );
                if ui.button("确认解除绑定").danger().clicked() {
                    return Some(json!({"action":"unbind-folder","confirmed":true}));
                }
                if ui.button("取消").ghost().clicked() {
                    self.unbind = false;
                }
                return None;
            }
            if ui.button("解除文件夹绑定").link().clicked() {
                self.unbind = true;
            }
            ui.separator();
        }
        let provider = list(&self.services)
            .iter()
            .find(|v| v["name"] == self.server)
            .map(|v| s(&v["provider"]).to_owned())
            .unwrap_or_default();
        let provider = provider.as_str();
        if folder.is_null() && provider != "mcp" {
            return self.bind_folder(ui, provider);
        }
        if !folder.is_null() && folder["provider"] != provider {
            info(
                ui,
                "原服务已移除或类型不符，请在管理服务中恢复账号，或解除绑定。",
            );
            return None;
        }
        let mut targets = choices(TARGETS);
        for m in book.materials.iter().filter(|m| m["archived"] == false) {
            targets.push((
                format!("material:{}", m["id"]),
                format!("{} · {}  #{}", s(&m["kind"]), s(&m["title"]), m["id"]),
            ));
        }
        if ui.select(&mut self.target, &targets).w_fill().changed() {
            self.choose(book, None);
        }
        let link = self.link(book);
        if !link.is_null() {
            info(
                ui,
                format!(
                    "已关联  {}   ·   {}",
                    s(&link["name"]),
                    s(&link["document"])
                ),
            );
            if ui.button("解除关联").link().clicked() {
                req = Some(json!({"action":"unlink","target":self.target,"at":link["at"]}));
            }
        }
        ui.text_input(&mut self.address)
            .w_fill()
            .placeholder(if provider == "tencent" {
                "文档链接或 ID，留空可新建腾讯文档副本"
            } else {
                "粘贴文档链接或 ID"
            });
        if provider != "mcp" {
            ui.row().gap(8).w_fill().children(|ui| {
                ui.text_input(&mut self.query)
                    .w_fill()
                    .placeholder("在本书文件夹内按标题搜索");
                if ui.button("搜索").outline().clicked() {
                    req = Some(json!({"action":"search","server":self.server,"query":self.query}));
                }
                if ui.button("查看项目文档").ghost().clicked() {
                    req = Some(json!({"action":"search","server":self.server,"query":""}));
                }
            });
            let mut selected = None;
            for hit in list(&self.results["matches"]) {
                if ui.button(s(&hit["title"])).ghost().clicked() {
                    selected = Some(s(&hit["documentId"]).to_owned());
                }
            }
            if let Some(id) = selected {
                self.address = id;
                self.results = Value::Null;
            }
            if !self.results.is_null() {
                info(ui, s(&self.results["next"]));
            }
        }
        info(ui, "普通保存只写本地。请先对照内容，再决定同步方向。");
        if ui.button("对照本地与云端").primary().clicked() {
            req = Some(self.sync("preview"));
        }
        req
    }
}
impl Studio {
    pub(super) fn cloud(&mut self, mut a: Value) -> Result<()> {
        let snapshot = self.snapshot()?;
        let book = snapshot.require_book()?;
        a["binding"] = book.cloud_folder["binding"].clone();
        if let Some(id) = s(&a["target"])
            .strip_prefix("material:")
            .and_then(|id| id.parse::<u64>().ok())
        {
            let doc = book
                .materials
                .iter()
                .find(|m| m["id"] == id)
                .context("资料不存在")?;
            a["revision"] = doc["revision"].clone();
        }
        self.error.clear();
        self.docs.poll_at = None;
        self.docs.action = s(&a["action"]).into();
        self.docs.operation = s(&a["config"]["operation"]).into();
        self.remote
            .send(self.scoped(a)?)
            .map_err(|_| anyhow::anyhow!("文档服务已停止"))?;
        self.busy = true;
        Ok(())
    }
    pub(super) fn cloud_reply(&mut self, v: Value) -> Result<()> {
        let no_folder = {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            snapshot.require_book()?.cloud_folder.is_null()
        };
        self.notice = s(&v["message"]).into();
        let d = &mut self.docs;
        match d.action.as_str() {
            "list-folders" => d.folders = v,
            "search" => d.results = v,
            "preview" => d.preview = v,
            "config" if d.operation == "test" => (),
            "config" if d.operation == "tencent-poll" && v["waiting"] == true => {
                d.poll_at = Some(Instant::now() + Duration::from_secs(3));
            }
            "config" if d.operation.ends_with("-start") => {
                d.auth = v["authorization"].clone();
                if d.operation == "tencent-start" {
                    d.poll_at = Some(Instant::now() + Duration::from_secs(2));
                }
                d.alias = s(&d.auth["name"]).into();
                d.token.clear();
            }
            "services" | "config" => {
                let saved = matches!(
                    d.operation.as_str(),
                    "save" | "tencent-token" | "tencent-poll"
                ) || d.operation.ends_with("-finish");
                d.services = v["services"].clone();
                d.warning = s(&v["warning"]).into();
                d.token.clear();
                d.auth = Value::Null;
                d.personal = false;
                d.remove.clear();
                d.manage =
                    (list(&d.services).is_empty() && no_folder) || d.action == "config" && !saved;
                if d.action == "services" && v["pendingTencent"]["id"].is_string() {
                    d.manage = true;
                    d.provider = "tencent".into();
                    d.auth = v["pendingTencent"].clone();
                    d.poll_at = Some(Instant::now());
                    d.alias = s(&d.auth["name"]).into();
                }
                let alias = d.alias.trim().to_string();
                {
                    let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
                    let book = snapshot.require_book()?;
                    d.choose(book, saved.then_some(alias.as_str()));
                }
                if !d.manage
                    && no_folder
                    && list(&d.services)
                        .iter()
                        .any(|item| item["name"] == d.server && item["provider"] == "tencent")
                {
                    let server = d.server.clone();
                    self.notice = "腾讯文档已连接，请选择本书文件夹".into();
                    return self.cloud(json!({"action":"list-folders","server":server}));
                }
            }
            _ => {
                let state = self.request(json!({"op":"load"}))?;
                self.receive(state)?;
                let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
                let book = snapshot.require_book()?;
                self.docs.choose(book, None);
            }
        }
        Ok(())
    }
    pub(super) fn service_ui(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let (name, no_folder) = {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let book = snapshot.require_book()?;
            (book.name.to_owned(), book.cloud_folder.is_null())
        };
        let d = &mut self.docs;
        ui.text(format!("《{name}》"))
            .font_semibold()
            .text_size(19)
            .w_fill();
        if d.manage && no_folder && d.auth.is_null() && !d.personal {
            info(
                ui,
                "连接账号后，可为本书绑定腾讯文档文件夹、Google Drive 文件夹或 Notion 父页面。",
            );
        }
        let req = if d.services.is_null() {
            ui.button("重新加载服务")
                .outline()
                .clicked()
                .then(|| json!({"action":"services"}))
        } else if d.manage {
            d.accounts(ui, !no_folder)?
                .map(|cfg| json!({"action":"config","config":cfg}))
        } else if !d.preview.is_null() {
            d.compare(ui)
        } else {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let book = snapshot.require_book()?;
            d.select_document(ui, book)
        };
        if let Some(a) = req {
            self.cloud(a)?;
        } else if !d.personal
            && d.manage
            && d.provider == "tencent"
            && !d.auth.is_null()
            && let Some(at) = d.poll_at
        {
            let delay = at.saturating_duration_since(Instant::now());
            if delay.is_zero() {
                let config = json!({"operation":"tencent-poll","name":d.auth["name"],"attemptId":d.auth["id"]});
                self.cloud(json!({"action":"config","config":config}))?;
            } else {
                ui.request_repaint_after(delay);
            }
        }
        Ok(())
    }
}
