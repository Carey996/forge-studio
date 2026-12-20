use super::*;
use std::fs;
pub(super) fn date(v: &Value) -> String {
    chrono::DateTime::from_timestamp_millis(num(v) as i64)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}
pub(super) fn import(paths: &mut [PathBuf], chapters: bool) -> Result<Vec<Value>> {
    ensure!(
        !paths.is_empty() && paths.len() <= 1000,
        "请选择 1–1000 个文件"
    );
    paths.sort_by(|a, b| natord::compare(&a.to_string_lossy(), &b.to_string_lossy()));
    let mut total = 0;
    let mut files = Vec::new();
    for path in paths {
        let meta = fs::metadata(&path)?;
        total += meta.len();
        ensure!(
            meta.is_file() && meta.len() <= 2_000_000 && total <= 30_000_000,
            "单个文件限 2 MB，总计限 30 MB"
        );
        let text = fs::read_to_string(&path)
            .context("请使用 UTF-8 文档")?
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let text = text.trim_start_matches('\u{feff}');
        let filename = path.file_stem().unwrap_or_default().to_string_lossy();
        if !chapters {
            files.push(json!({"title":filename,"body":text}));
            continue;
        }
        let heading = text.split_once('\n').and_then(|(line, body)| {
            let (number, title) = line
                .trim_start_matches('#')
                .trim_start()
                .strip_prefix('第')?
                .split_once('章')?;
            (!number.is_empty()
                && number
                    .chars()
                    .all(|c| c.is_ascii_digit() || "零一二三四五六七八九十百千".contains(c))
                && title.starts_with(char::is_whitespace)
                && !title.trim().is_empty())
            .then_some((title.trim(), body.strip_prefix('\n').unwrap_or(body)))
        });
        let (title, body) = heading.unwrap_or((&filename, text));
        files.push(json!({"title":title,"body":body}));
    }
    Ok(files)
}
impl Studio {
    // Switching modes only changes the setup view. Never carry an authorization
    // or preview over to a different transport.
    pub(super) fn local_navigation(&mut self, ui: &mut Ui<'_>) -> Result<bool> {
        if !matches!(
            self.panel,
            Some(Panel::ChapterTask | Panel::LocalAgent | Panel::Dispatch)
        ) || self.form.agent.picker.is_some()
            || self.worker.is_some()
        {
            return Ok(false);
        }
        #[cfg(unix)]
        if self.form.chapter_task.preview.is_some() || self.form.chapter_task.task.is_some() {
            return Ok(false);
        }
        let mut switch = None;
        ui.row().w_fill().gap(6).children(|ui| {
            for (name, label) in [
                #[cfg(unix)]
                (Panel::ChapterTask, "简易 CLI"),
                (Panel::LocalAgent, "分步任务"),
                (Panel::Dispatch, "调度台"),
            ] {
                let button = ui.button(label).w_fill().small();
                if (if self.panel == Some(name) {
                    button.primary()
                } else {
                    button.outline()
                })
                .clicked()
                    && self.panel != Some(name)
                {
                    switch = Some(name);
                }
            }
        });
        let Some(next) = switch else { return Ok(false) };
        self.switch_local_mode(next)?;
        Ok(true)
    }
    pub(super) fn switch_local_mode(&mut self, next: Panel) -> Result<()> {
        self.error.clear();
        #[cfg(unix)]
        if matches!(next, Panel::LocalAgent | Panel::Dispatch) && !self.form.agent.roles_loaded {
            self.init_agent_panel(Panel::LocalAgent)?;
        }
        if next == Panel::Dispatch && self.form.desk.is_none() {
            self.form.desk = Some(dispatch::Desk::load(
                &self.root, self.scope()?.book, &self.form.agent,
            )?);
        }
        self.panel = Some(next);
        if next == Panel::CodeBuddyIde {
            self.form.client = "codebuddy-ide".into();
            self.form.ide.active = true;
            self.client("status");
        }
        Ok(())
    }

    pub(super) fn guard_close(&mut self) -> bool {
        if self.unsaved_material() {
            self.materials.request_discard();
            return true;
        }
        let f = &self.form;
        let dirty = match self.panel {
            Some(Panel::Settings) => {
                let snapshot = self.snapshot().ok();
                let book = snapshot
                    .as_ref()
                    .and_then(|snapshot| snapshot.book.as_ref());
                f.name != book.map_or("", |book| book.name)
                    || f.plan != book.map_or("", |book| book.plan)
                    || f.lore != book.map_or("", |book| book.lore)
            }
            Some(Panel::NewBook | Panel::NewChapter | Panel::ImportBook) => {
                !f.name.is_empty()
                    || !f.lore.is_empty()
                    || !f.paths.is_empty()
                    || f.workspace.is_some()
            }
            Some(
                Panel::ApiManager
                | Panel::Dispatch
                | Panel::LocalAgent
                | Panel::ChapterTask
                | Panel::CodeBuddyIde,
            ) => {
                f.agent.api.dirty()
                    || f.desk.as_ref().is_some_and(|d| d.dirty())
                    || f.agent.roles_dirty()
            }
            _ => false,
        };
        self.form.discard = dirty;
        dirty
    }
    pub(super) fn close_sheet(&mut self) {
        if !self.guard_close() {
            self.panel = None;
        }
    }

    pub(super) fn preview(&mut self, i: usize) -> Result<()> {
        self.form.preview = self.request(json!({"op":"preview","index":i}))?;
        self.form.version = i;
        Ok(())
    }
    pub(super) fn client(&mut self, action: &str) {
        self.busy = true;
        self.form.status.clear();
        self.form.mcp_path.clear();
        self.form.mcp_name.clear();
        self.error.clear();
        let book = match self.scope() {
            Ok(scope) => scope.book,
            Err(error) => {
                self.busy = false;
                self.error = format!("{error:#}");
                return;
            }
        };
        let setup = &mut self.form.ide;
        setup.installed = ide::installed();
        setup.removing = false;
        setup.pair = Value::Null;
        if self.form.client == "codebuddy-ide" && action == "connect" && !setup.installed {
            self.busy = false;
            self.error = "未检测到 CodeBuddy CN IDE，请检查安装位置后重新检测。".into();
            return;
        }
        let mut req =
            json!({"client":self.form.client,"book":book,"role":self.form.role,"action":action});
        if setup.active {
            req[if self.panel == Some(Panel::CodeBuddyIde) {
                "bridge"
            } else {
                "pair"
            }] = json!(action);
        }
        let tx = self.tx.clone();
        let root = self.root.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Client(connect::request(&root, &req)));
        });
    }
    pub(super) fn dialog(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        if self.form.discard {
            info(ui, "有未保存的修改");
            if ui.button("继续编辑").primary().clicked() {
                self.form.discard = false;
            }
            if ui.button("放弃修改").danger().clicked() {
                self.form = Form::default();
                self.panel = None;
                self.error.clear();
            }
            return Ok(());
        }
        if self.busy {
            info(
                ui,
                if self.panel == Some(Panel::Cloud) {
                    self.docs.loading()
                } else {
                    "正在处理，请稍候…"
                },
            );
            return Ok(());
        }
        if self.worker.is_some()
            && matches!(self.panel, Some(Panel::LocalAgent | Panel::ApiManager))
        {
            self.task_controls(ui);
            return Ok(());
        }
        if self.local_navigation(ui)? {
            return Ok(());
        }
        if self.external_navigation(ui)? {
            return Ok(());
        }
        ui.scroll().fill().gap(16).children(|ui|->Result<()>{
            if self.form.agent.picker.is_some(){return ui.key("model-picker",|ui|self.model_picker(ui));}
            let f=&mut self.form;
            match self.panel{
                Some(Panel::Library)=>self.library_dialog(ui)?,
                Some(Panel::DeleteBook|Panel::DeleteChapter|Panel::Trash)=>self.recycle_dialog(ui)?,
                Some(Panel::NewBook|Panel::NewChapter|Panel::ImportBook)=>{
                    let chapter=self.panel==Some(Panel::NewChapter);let files=self.panel==Some(Panel::ImportBook);
                    ui.text_input(&mut f.name).w_fill().max_length(120).placeholder(if chapter{"章节标题"}else{"作品名称"});
                    if files{
                        info(ui,"选择 UTF-8 的 TXT 或 Markdown 文件，按文件名自然排序，每个文件一章。单章最多 2 MB，合计最多 30 MB。");
                        if ui.button("选择章节文件").outline().clicked(){ui.show_file_dialog("files",FileDialog::open_files().filter("书稿",&["txt","md"]));}
                        if let Some(paths)=ui.file_dialog_result("files"){f.paths=paths.to_vec();}
                        ui.text(format!("已选 {} 章",f.paths.len()));
                    }else{
                        ui.textarea(&mut f.lore).placeholder(if chapter{"本章细纲"}else{"故事设定"}).h(240).w_fill();
                    }
                    if !chapter{workspace::create(ui,&mut f.workspace);}
                    if ui.button(if files{"导入为草稿"}else{"创建"}).primary().disabled(f.name.trim().is_empty()||files&&f.paths.is_empty()).clicked(){
                        let mut a=if chapter{json!({"op":"add","title":f.name,"outline":f.lore})}else{json!({"op":"create","name":f.name,"lore":f.lore,"workspacePath":f.workspace})};
                        if files{a["files"]=Value::Array(import(&mut f.paths,true)?);}
                        self.change(a)?;self.session.filter.clear();
                    }
                }
                Some(Panel::Materials|Panel::Planning|Panel::Research)=>self.material_ui(ui)?,
                Some(Panel::Workspace)=>self.workspace_panel(ui)?,
                Some(Panel::Settings)=>{
                    ui.text_input(&mut f.name).w_fill().placeholder("作品名称").max_length(120);
                    ui.text("故事设定").font_semibold();
                    info(ui,"详细人物、参考资料和分卷大纲可在左栏「作品资料」中分篇管理。");
                    ui.textarea(&mut f.lore).w_fill().h(200).placeholder("世界观、人物、时间线与文风");
                    ui.text("全书大纲").font_semibold();
                    ui.textarea(&mut f.plan).w_fill().h(170).placeholder("故事结构与情节走向");
                    let reference_dates=Snapshot::with_lists(&self.state,Some(&self.lists))?.require_book()?.reference_dates;
                    let dates:Vec<_>=reference_dates.iter().enumerate().rev().map(|(i,d)|(i,format!("第 {} 版  ·  {}",i+1,date(d)))).collect();
                    let mut load=false;
                    if !dates.is_empty(){ui.row().gap(8).children(|ui|{
                        ui.select(&mut f.version,&dates).w(280);
                        load=ui.button("载入旧版").outline().clicked();
                    });}
                    info(ui,"修改设定或书名将取消全书定稿。载入旧版后需保存才会生效。");
                    if ui.button("保存设定").primary().clicked(){
                        let a=json!({"op":"settings","name":f.name,"plan":f.plan,"lore":f.lore});self.change(a)?;
                    }else if load{
                        let i=f.version;let v=self.request(json!({"op":"reference","index":i}))?;
                        self.form.lore=s(&v["lore"]).into();self.form.plan=s(&v["plan"]).into();
                    }
                }
                Some(Panel::Versions)=>{
                    let version_items=Snapshot::with_lists(&self.state,Some(&self.lists))?.require_book()?.versions;
                    let versions:Vec<_>=version_items.iter().enumerate().rev().map(|(i,v)|(i,format!("v{}   {}    ·    {}    ·    {} 字",i+1,date(&v["date"]),s(&v["reason"]),v["count"]))).collect();
                    let mut i=f.version;
                    if ui.select(&mut i,&versions).w_fill().changed(){self.preview(i)?;}
                    let d=&self.form.preview;
                    ui.text(s(&d["title"])).font_semibold().text_size(20);
                    info(ui,s(&d["outline"]));
                    ui.text(s(&d["body"])).w_fill().text_size(16).line_height(26);
                    if ui.button("恢复为新版本").primary().disabled(i+1==versions.len()).clicked(){self.change(json!({"op":"restore","index":i}))?;}
                }
                Some(Panel::CandidatePreview)=>f.diff.show(ui,s(&f.preview["body"])),
                Some(Panel::EditConflict)=>{
                    info(ui,"其他窗口已修改作品。另存本章会保留本次输入和原书的最新内容。");
                    if ui.button("另存本章为独立作品").primary().clicked(){self.rescue()?;}
                }
                Some(Panel::Publish)=>self.publish(ui)?,
                Some(Panel::LocalAgent)=>self.agents(ui)?,
                Some(Panel::Dispatch)=>self.dispatch(ui)?,
                Some(Panel::ApiManager)=>self.api_manager(ui)?,
                #[cfg(unix)]
                Some(Panel::CodeBuddyIde|Panel::ChapterTask)=>self.chapter_task_ui(ui)?,
                Some(Panel::Mcp)=>self.mcp(ui)?,
                Some(Panel::Cloud)=>self.service_ui(ui)?,
                _=>()
            }
            Ok(())
        })
    }
    fn rescue(&mut self) -> Result<()> {
        let (name, lore, title, outline, body) = {
            let snapshot = self.snapshot()?;
            let book = snapshot.require_book()?;
            (
                format!(
                    "{}（冲突副本）",
                    book.name.chars().take(100).collect::<String>()
                ),
                book.lore.to_owned(),
                self.session.title.clone(),
                self.session.outline.clone(),
                self.session.body.clone(),
            )
        };
        self.change(json!({"op":"create","name":name,"lore":lore,"files":[{"title":title,"outline":outline,"body":body}]}))
    }
    fn publish(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let signed = {
            let snapshot = self.snapshot()?;
            snapshot.require_book()?.signed
        };
        info(
            ui,
            "仅可复制和导出无冲突的定稿。请在作家后台核对并手动提交。",
        );
        for (platform, label) in [("qidian", "起点中文网"), ("fanqie", "番茄小说")] {
            ui.text(label).font_semibold().text_size(18);
            ui.row().gap(6).children(|ui| -> Result<()> {
                for (k, l) in [
                    ("title", "复制标题"),
                    ("body", "复制正文"),
                    ("bundle", "复制草稿包"),
                ] {
                    if ui.button(l).outline().disabled(!signed).clicked() {
                        let v = self.request(json!({"op":"packet","platform":platform}))?;
                        if k == "bundle" {
                            ui.copy_text(v.to_string());
                        } else {
                            ui.copy_text(s(&v[k]));
                        }
                        self.notice = "已复制".into();
                    }
                }
                Ok(())
            })?;
            for (op, k, label) in [
                ("pack", "exported", "导出全书定稿"),
                ("portal", "url", "打开作家后台"),
            ] {
                if ui.button(label).link().icon(I::ExternalLink).clicked() {
                    open(s(&self.request(json!({"op":op,"platform":platform}))?[k]))?;
                }
            }
            ui.separator();
        }
        Ok(())
    }
    fn login(&self, cli: &str) -> Result<()> {
        let previous = {
            let snapshot = self.snapshot()?;
            snapshot.require_book()?.workspace.path.map(str::to_owned)
        };
        let current = self.request(json!({
            "op":"workspace_open",
            "previous":previous
        }))?;
        let workspace = current["exported"].as_str().context("作品工作区不可用")?;
        let path =
            local::executable(cli).with_context(|| format!("找不到 {}", local::label(cli)))?;
        forge_studio::system::terminal(&path, std::path::Path::new(workspace))
    }
    fn agents(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let f = &mut self.form;
        let (workspace_path, workspace_error) = {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let workspace = snapshot.require_book()?.workspace;
            (
                workspace.path.map(str::to_owned),
                workspace.error.map(str::to_owned),
            )
        };
        let manage = ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text("内置 Agent").font_semibold().text_size(17);
            ui.text(format!("{} 个服务", f.agent.profiles.len()))
                .muted();
            ui.spacer();
            ui.button("管理 API").icon(I::Settings).outline().clicked()
        });
        if manage {
            self.form.return_panel = Some(Panel::LocalAgent);
            self.panel = Some(Panel::ApiManager);
            self.error.clear();
            return Ok(());
        }
        if let Some(error) = workspace_error.as_deref() {
            ui.text(format!("外部 Agent 暂不可用 · {error}"))
                .w_fill()
                .text_color(Color::hex(0xb34426));
        } else {
            let path = workspace_path.as_deref().unwrap_or_default();
            ui.text(format!("外部 Agent 工作区  ·  {path}"))
                .muted()
                .text_size(13)
                .w_fill()
                .truncate()
                .tooltip(path);
        }
        if f.agent.clients.is_empty() {
            info(
                ui,
                "点击「管理 API」添加 OpenAI 兼容接口，或安装 DSH、WorkBuddy Code、Codex、Claude Code、Gemini CLI、Ollama。",
            );
            return Ok(());
        }
        if f.agent
            .clients
            .iter()
            .any(|c| matches!(c.0.as_str(), "dsh" | "codebuddy" | "ollama" | "gemini"))
        {
            ui.text("快速选择校验员").font_semibold();
            ui.row().gap(8).children(|ui| {
                for (cli, model, label) in [
                    ("dsh", local::DSH_ACCOUNT_MODEL, "DSH · 桌面账号"),
                    ("dsh", "deepseek-flash", "DSH · API Key"),
                    ("codebuddy", "", "WorkBuddy · 默认"),
                    ("gemini", "flash", "Gemini · Flash"),
                    ("ollama", "", "Ollama · 本地"),
                ] {
                    if f.agent.clients.iter().any(|c| c.0 == cli)
                        && ui.button(label).small().outline().clicked()
                    {
                        f.agent.reviewer = cli.into();
                        f.agent.review_model = model.into();
                    }
                }
            });
        }
        if ui
            .checkbox(
                &mut f.agent.parallel,
                "并行校验 · 两位校验员同时检查，任一发现硬冲突都会拦截",
            )
            .changed()
        {
            f.agent.repair_secondary();
        }
        let mut roles = vec![
            (
                "reviewer",
                "校验员   ·   建议使用低成本模型",
                &mut f.agent.reviewer,
                &mut f.agent.review_model,
            ),
            (
                "writer",
                "主笔   ·   建议使用高质量模型",
                &mut f.agent.writer,
                &mut f.agent.writer_model,
            ),
        ];
        if f.agent.parallel {
            roles.insert(
                1,
                (
                    "secondary",
                    "第二校验员",
                    &mut f.agent.secondary,
                    &mut f.agent.secondary_model,
                ),
            );
        }
        for (role, label, cli, model) in roles {
            ui.text(label).font_semibold();
            let mut pick = false;
            ui.row().w_fill().gap(10).children(|ui| {
                if ui.select(cli, &f.agent.clients).w(198).changed() {
                    model.clear();
                }
                let profile = f.agent.profiles.iter().find(|p| p.id == *cli);
                if profile.is_some_and(|p| p.a2a) {
                    model.clear();
                    ui.text("由远端 Agent 选择模型").muted();
                    return;
                }
                let hint = profile.map(|p| format!("默认 {} · 可覆盖", p.model));
                ui.text_input(model)
                    .w_fill()
                    .placeholder(if let Some(h) = hint.as_deref() {
                        h
                    } else if cli == "ollama" {
                        "本机已安装的模型名"
                    } else if cli == "dsh" {
                        "默认 headless 配置，或 provider/model"
                    } else if cli == "gemini" {
                        "flash / flash-lite / pro 或完整模型 ID"
                    } else {
                        "留空使用客户端默认模型"
                    });
                pick = ui.button("选模型").outline().clicked();
            });
            if pick {
                f.agent.picker = Some(models::Picker::start(role, cli, model, &f.agent.profiles)?);
                self.error.clear();
            }
            if matches!(cli.as_str(), "codebuddy" | "codebuddy-acp") && model == "fast-model" {
                info(
                    ui,
                    "fast-model 是旧快捷项。可点「选模型」查看客户端列出的 ID，或清空使用默认模型。",
                );
            }
        }
        if f.agent.reviewer == "dsh"
            || f.agent.writer == "dsh"
            || f.agent.parallel && f.agent.secondary == "dsh"
        {
            info(
                ui,
                "DSH 两个预设均用 Flash。桌面账号复用 DeepSeek Harness 登录，裸模型名使用官方 API Key。留空沿用 headless 配置。",
            );
        }
        if f.agent.reviewer == "gemini"
            || f.agent.writer == "gemini"
            || f.agent.parallel && f.agent.secondary == "gemini"
        {
            info(
                ui,
                "登录时将在本书工作区打开 Gemini CLI。建议用 flash 校验、pro 写稿，留空沿用 CLI 默认模型。可用模型和额度取决于账号。",
            );
            if workspace_error.is_none()
                && ui
                    .button("登录 Gemini CLI")
                    .outline()
                    .icon(I::ExternalLink)
                    .clicked()
            {
                return self.login("gemini");
            }
        }
        if [&f.agent.reviewer, &f.agent.writer]
            .into_iter()
            .chain(f.agent.parallel.then_some(&f.agent.secondary))
            .any(|v| matches!(v.as_str(), "codebuddy" | "codebuddy-acp"))
        {
            info(
                ui,
                "腾讯国内个人版同账号共享积分。登录时将在本书工作区打开 WorkBuddy Code，可输入 /login 登录同一账号。",
            );
            if workspace_error.is_none()
                && ui
                    .button("登录 WorkBuddy Code")
                    .icon(I::ExternalLink)
                    .outline()
                    .clicked()
            {
                return self.login("codebuddy");
            }
        }
        ui.separator();
        info(
            ui,
            if f.agent.parallel {
                "每轮将相同的稿件资料发给两个校验服务，完整流程最多 4 次校验和 1 次生成。测试也会调用两位校验员。"
            } else {
                "完整任务含 2 次校验和 1 次生成。稿件可能发送给所选服务，按账号套餐计费，失败时不切换客户端。"
            },
        );
        let mut task = None;
        ui.row().items_center().gap(8).children(|ui| {
            if ui.button("测试校验员").icon(I::Play).outline().clicked() {
                task = Some("probe");
            }
            ui.text("只发示例句，可能消耗额度").muted().text_size(13);
            ui.spacer();
            if ui.button("保存分工").icon(I::Save).outline().clicked() {
                task = Some("save");
            }
        });
        if let Some(id) = f.agent.proposal {
            if ui.button(format!("复核候选稿 #{id}")).primary().clicked() {
                task = Some("retry");
            }
        } else {
            ui.row().gap(8).children(|ui| {
                if ui.button("细纲预检").outline().clicked() {
                    task = Some("pre");
                }
                if ui.button("校验正文").outline().clicked() {
                    task = Some("check");
                }
                if ui.button("预检、生成并复核").primary().clicked() {
                    task = Some("generate");
                }
            });
        }
        if let Some(task) = task {
            let a = f.agent.assignment_request(task);
            if task == "save" {
                let saved = jobs::settings(&a, &f.agent.profiles)?;
                local::save_options(&self.root, &saved)?;
                f.agent.remember_roles();
                self.notice = "已保存分工，未调用模型".into();
                self.error.clear();
                return Ok(());
            }
            self.run_agent(a)?;
        }
        Ok(())
    }
    pub(super) fn request_mcp_roles(
        &mut self,
        op: &'static str,
        roles: Vec<String>,
        blocking: bool,
    ) {
        if roles.is_empty() {
            self.error = "请至少选择一个角色".into();
            return;
        }
        let book = match self.scope() {
            Ok(scope) => scope.book,
            Err(error) => {
                self.error = format!("{error:#}");
                return;
            }
        };
        self.next_mcp_seq += 1;
        let seq = self.next_mcp_seq;
        self.form.mcp_seq = seq;
        self.form.mcp_results = Value::Null;
        self.form.mcp_verify = Value::Null;
        if op == "status" {
            self.form.mcp_status = json!({});
        }
        if blocking {
            self.error.clear();
            self.busy = true;
            self.form.mcp_busy_seq = seq;
        } else {
            self.form.mcp_busy_seq = 0;
        }
        let root = self.root.clone();
        let client = self.form.client.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let reply = connect::batch(&root, book, &client, op, &roles);
            let _ = tx.send(Event::Mcp { seq, op, reply });
        });
    }
    fn request_mcp_verify(&mut self) {
        let book = match self.scope() {
            Ok(scope) => scope.book,
            Err(error) => {
                self.error = format!("{error:#}");
                return;
            }
        };
        self.next_mcp_seq += 1;
        let seq = self.next_mcp_seq;
        self.form.mcp_seq = seq;
        self.form.mcp_verify = Value::Null;
        self.error.clear();
        self.busy = true;
        self.form.mcp_busy_seq = seq;
        let root = self.root.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let req = json!({"client":"codebuddy-ide","book":book,"pair":"probe"});
            let reply = match connect::request(&root, &req) {
                Ok(value) => json!({"ok":true,"reply":value}),
                Err(error) => json!({"ok":false,"error":format!("{error:#}")}),
            };
            let _ = tx.send(Event::Mcp {
                seq,
                op: "verify",
                reply,
            });
        });
    }
    fn mcp_failure_status(outcome: &str, error: &str) -> Value {
        json!({
            "status": if outcome == "conflict" { "conflict" } else { "error" },
            "outcome": outcome,
            "error": error,
        })
    }
    pub(super) fn mcp_reply(&mut self, op: &str, reply: Value) {
        if op == "verify" {
            if reply["ok"] == true {
                self.form.mcp_verify = reply["reply"].clone();
                self.notice = "本地工具验证通过".into();
            } else {
                self.error = s(&reply["error"]).to_string();
            }
            return;
        }
        if !matches!(op, "status" | "connect" | "disconnect") {
            self.error = "未知的接入操作".into();
            return;
        }
        self.form.mcp_verify = Value::Null;
        if op == "status" {
            self.form.mcp_status = json!({});
        }
        let mut results = reply["results"].as_array().cloned().unwrap_or_default();
        let mut first_error = String::new();
        let expected = match op {
            "connect" => Some("on"),
            "disconnect" => Some("off"),
            _ => None,
        };
        for item in &mut results {
            let role = s(&item["role"]).to_string();
            if !MCP_ROLES.iter().any(|r| r.0 == role.as_str()) {
                let error = "角色无效".to_string();
                *item = json!({"role":role,"ok":false,"outcome":"invalid","error":error});
                if first_error.is_empty() {
                    first_error = error;
                }
                continue;
            }
            if item["ok"] == true {
                let status = s(&item["reply"]["status"]);
                let valid = match expected {
                    Some(wanted) => status == wanted,
                    None => matches!(status, "on" | "off" | "conflict"),
                };
                if valid {
                    self.form.mcp_status[role.as_str()] = item["reply"].clone();
                } else {
                    let error = if expected.is_some() {
                        "客户端返回的状态与操作不符"
                    } else {
                        "客户端返回了无法识别的连接状态"
                    }
                    .to_string();
                    let outcome = if status == "conflict" && expected.is_some() {
                        "conflict"
                    } else if op == "status" {
                        "read"
                    } else {
                        "unknown"
                    };
                    self.form.mcp_status[role.as_str()] = Self::mcp_failure_status(outcome, &error);
                    *item = json!({"role":role,"ok":false,"outcome":outcome,"error":error});
                    if first_error.is_empty() {
                        first_error = error;
                    }
                }
            } else {
                let error = s(&item["error"]).to_string();
                let outcome = if op == "status" {
                    "read"
                } else if item["outcome"] == "conflict" {
                    "conflict"
                } else {
                    "unknown"
                };
                self.form.mcp_status[role.as_str()] = Self::mcp_failure_status(outcome, &error);
                item["outcome"] = json!(outcome);
                if first_error.is_empty() {
                    first_error = error;
                }
            }
        }
        if op == "status" && results.is_empty() && first_error.is_empty() {
            first_error = "未返回角色检测结果，请重新检测".into();
        }
        if op == "status" {
            if !first_error.is_empty() {
                self.error = first_error;
            }
        } else {
            self.form.mcp_results = json!({"op":op,"results":results});
            if !first_error.is_empty() {
                self.notice.clear();
                let unknown = list(&self.form.mcp_results["results"])
                    .iter()
                    .find(|item| item["outcome"] == "unknown");
                self.error = if let Some(item) = unknown {
                    format!("MCP 操作结果未知，请重新检测。{}", s(&item["error"]))
                } else {
                    first_error
                };
            } else if results.is_empty() {
                self.notice.clear();
                self.error = "没有可处理的角色".into();
            } else {
                self.notice = "MCP 配置已按所选角色更新".into();
            }
        }
    }
    fn mcp(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let (name, book, chapter, exe, home) = {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let current = snapshot.require_book()?;
            (
                current.name.to_owned(),
                current.scope.book,
                current.scope.chapter,
                current.exe.to_owned(),
                snapshot.home.to_owned(),
            )
        };
        match self.form.ide.page {
            ide::Page::Manual => return self.manual_ui(ui),
            ide::Page::Access => return self.access_ui(ui),
            ide::Page::Setup => {}
        }
        let f = &mut self.form;
        ui.text(format!("《{name}》")).font_semibold().text_size(18);
        info(
            ui,
            "默认按当前作品接入，不授予整个书库或本机文件权限。同一个 Agent 可同时接入多个角色；每个会话只承担一个角色，换角色请另开会话。打开页面只读取现有配置，不会写入服务。",
        );
        ui.text("客户端").font_semibold();
        let mut status_refresh = ui
            .select(&mut f.client, &f.agent.clients)
            .w_fill()
            .changed();
        if status_refresh {
            f.mcp_status = json!({});
            f.mcp_results = Value::Null;
            f.mcp_verify = Value::Null;
            f.mcp_remove = false;
        }

        match f.client.as_str() {
            "codebuddy" => info(
                ui,
                "仅注册到 WorkBuddy Code CLI。使用桌面客户端请在客户端列表选择 WorkBuddy · 桌面版或 CodeBuddy CN · IDE。",
            ),
            "codebuddy-ide" if !f.ide.installed => {
                info(ui, "未检测到 CodeBuddy CN IDE，请确认安装位置后重新检测。")
            }
            "codebuddy-ide" => info(
                ui,
                "在 IDE 对话面板点齿轮 → MCP → 我的 MCP，确认已连接后新开对话。",
            ),
            "workbuddy" => info(
                ui,
                "在 WorkBuddy 的「连接器 → 自定义连接器」核对服务后点「信任」，再新开对话。",
            ),
            _ => (),
        }
        ui.text("角色（可多选）").font_semibold();
        for (index, (id, label, description)) in MCP_ROLES.iter().enumerate() {
            let status = f.mcp_status.get(*id);
            let (text, color) = match status {
                Some(value) if value["status"] == "on" => ("当前作品已授权", 0x347454),
                Some(value) if value["status"] == "off" => ("当前作品未授权", 0x867f72),
                Some(value) if value["status"] == "conflict" => {
                    ("配置冲突或已禁用，未修改", 0xb34426)
                }
                Some(value) if value["status"] == "error" && value["outcome"] == "unknown" => {
                    ("操作结果未知，请重新检测", 0xb34426)
                }
                Some(value) if value["status"] == "error" => ("检测失败，请重新检测", 0xb34426),
                _ => ("正在读取当前作品配置…", 0x867f72),
            };
            ui.row().w_fill().gap(10).children(|ui| {
                if ui.checkbox(&mut f.mcp_roles[index], label).changed() {
                    f.mcp_remove = false;
                }
                ui.text(format!("{description} · {text}"))
                    .text_size(12)
                    .text_color(Color::hex(color))
                    .w_fill();
            });
        }
        if f.mcp_roles[3] {
            info(
                ui,
                "策划可直接修改本书大纲、故事设定和章节细纲，新建资料会供 Agent 使用，修改会影响定稿与校验。仅授权可信客户端。",
            );
        }
        let selected: Vec<String> = MCP_ROLES
            .iter()
            .enumerate()
            .filter(|(index, _)| f.mcp_roles[*index])
            .map(|(_, role)| role.0.to_string())
            .collect();
        let status_on = |role: &str| {
            f.mcp_status
                .get(role)
                .is_some_and(|v| v["status"] == "on")
        };
        let writer_on = status_on("writer");
        let reviewer_on = status_on("reviewer");
        let pair_selected = selected.len() == 2
            && selected.iter().any(|v| v == "writer")
            && selected.iter().any(|v| v == "reviewer");
        let all_on = !selected.is_empty()
            && selected.iter().all(|role| status_on(role));
        let any_on = selected.iter().any(|role| status_on(role));
        let install_ok = f.client != "codebuddy-ide" || f.ide.installed;
        let mut connect = false;
        let mut remove = false;
        let mut cancel_remove = false;
        let mut verify = false;
        let mut access = false;
        let mut copy_code = false;
        if f.mcp_remove {
            info(
                ui,
                "只移除当前作品、所选角色且与叙炉配置匹配的条目；保留书稿、其他角色和其他服务。",
            );
            ui.row().gap(8).children(|ui| {
                remove = ui.button("确认移除").danger().clicked();
                cancel_remove = ui.button("取消").outline().clicked();
            });
        } else {
            let connect_label = if pair_selected {
                if writer_on && !reviewer_on {
                    "补齐校验员"
                } else if reviewer_on && !writer_on {
                    "补齐主笔"
                } else {
                    "接入主笔和校验员"
                }
            } else {
                "接入所选角色"
            };
            let show_connect = install_ok && !all_on;
            ui.row().w_fill().gap(8).children(|ui| {
                if show_connect {
                    connect = ui
                        .button(connect_label)
                        .icon(I::Link)
                        .primary()
                        .disabled(selected.is_empty())
                        .clicked();
                }
                if any_on {
                    let remove_label = if pair_selected && writer_on && reviewer_on {
                        "移除双角色配置"
                    } else {
                        "移除所选角色"
                    };
                    if ui.button(remove_label).outline().clicked() {
                        f.mcp_remove = true;
                    }
                }
                if ui.button("重新检测").ghost().clicked() {
                    f.ide.installed = ide::installed();
                    f.mcp_status = json!({});
                    f.mcp_results = Value::Null;
                    f.mcp_verify = Value::Null;
                    f.mcp_remove = false;
                    status_refresh = true;
                }
                if f.client == "codebuddy-ide" && f.ide.installed && writer_on && reviewer_on {
                    let label = if f.mcp_verify["verified"] == true {
                        "再次验证本地工具"
                    } else {
                        "验证本地工具"
                    };
                    if ui.button(label).outline().clicked() {
                        verify = true;
                    }
                }
            });
        }
        ui.separator();
        info(
            ui,
            "逐章创作：校验员预检 → 主笔提交候选稿 → 校验员复核 → 在叙炉预览并人工采纳。下一章请新建并填写细纲。",
        );
        ui.row().w_fill().gap(8).children(|ui| {
            if ui
                .button("书库访问与权限")
                .outline()
                .clicked()
            {
                access = true;
            }
            if ui
                .button("复制本章创作指令")
                .outline()
                .icon(I::Copy)
                .clicked()
            {
                copy_code = true;
            }
        });
        if copy_code {
            ui.copy_text(ide::instruction(book, chapter));
            self.notice = "已复制本章指令，不包含书稿".into();
        }
        ui.separator();
        if ui
            .button("其他客户端 · 复制配置")
            .ghost()
            .icon(I::Copy)
            .disabled(selected.is_empty())
            .clicked()
        {
            let mut servers = serde_json::Map::new();
            for role in &selected {
                servers.insert(
                    format!("forge-{book}-{role}"),
                    json!({
                        "type":"stdio",
                        "command":exe,
                        "args":["--home",home,"--book",book.to_string(),"--role",role]
                    }),
                );
            }
            let config = json!({"mcpServers":servers});
            ui.copy_text(serde_json::to_string_pretty(&config)?);
            self.notice = "已复制 MCP 配置".into();
        }
        if !f.mcp_results.is_null() {
            let op = s(&f.mcp_results["op"]).to_string();
            ui.separator();
            ui.text("本次操作 · 逐角色结果").font_semibold();
            for item in list(&f.mcp_results["results"]) {
                let role = s(&item["role"]);
                let label = MCP_ROLES
                    .iter()
                    .find(|r| r.0 == role)
                    .map(|r| r.1)
                    .unwrap_or(role);
                let outcome = s(&item["outcome"]);
                let (text, color) = if item["ok"] == true {
                    (
                        if op == "connect" {
                            "已接入"
                        } else {
                            "已移除"
                        },
                        0x347454,
                    )
                } else if matches!(outcome, "conflict" | "invalid") {
                    ("失败，未修改该角色配置", 0xb34426)
                } else {
                    ("操作结果未知，请重新检测", 0xb34426)
                };
                let detail = if item["ok"] == true {
                    format!("{label} · {text}")
                } else {
                    format!("{label} · {text}：{}", s(&item["error"]))
                };
                ui.text(detail)
                    .text_size(13)
                    .text_color(Color::hex(color))
                    .w_fill();
            }
            if list(&f.mcp_results["results"])
                .iter()
                .any(|item| item["ok"] != true && item["outcome"] == "unknown")
            {
                info(
                    ui,
                    "存在结果未知的操作，无法确认配置是否已修改。请点击「重新检测」核对当前作品的实际状态。",
                );
            }
        }
        if access {
            f.ide.page = ide::Page::Access;
            self.error.clear();
        } else if status_refresh {
            let roles = MCP_ROLES.iter().map(|r| r.0.to_string()).collect();
            self.error.clear();
            self.request_mcp_roles("status", roles, false);
        } else if connect {
            self.request_mcp_roles("connect", selected.clone(), true);
        } else if remove {
            f.mcp_remove = false;
            self.request_mcp_roles("disconnect", selected.clone(), true);
        } else if cancel_remove {
            f.mcp_remove = false;
        } else if verify {
            self.request_mcp_verify();
        }

        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_mcp_choices_are_not_local_agents() -> Result<()> {
        let dir = tempfile::tempdir()?;
        crate::support::seed(dir.path())?;
        let mut app = Studio::new(dir.path().into())?;
        app.show(Panel::LocalAgent)?;
        assert!(
            !app.form
                .agent
                .clients
                .iter()
                .any(|(id, _)| matches!(id.as_str(), "workbuddy" | "codebuddy-ide"))
        );
        app.show(Panel::Mcp)?;
        for id in ["workbuddy", "codebuddy-ide"] {
            assert!(app.form.agent.clients.iter().any(|(key, _)| key == id));
        }
        assert_eq!(app.form.role, "reader");
        Ok(())
    }
    #[test]
    fn foreign_edit_cannot_be_overwritten_on_tab_switch() -> Result<()> {
        let dir = tempfile::tempdir()?;
        crate::support::seed(dir.path())?;
        let mut app = Studio::new(dir.path().into())?;
        app.session.body = "本地未保存的片段".into();
        app.session.dirty = Some(Instant::now());
        app.request(json!({"op":"save","title":"其他窗口","outline":"","body":"外部改动"}))?;
        assert!(app.select_chapter(3).is_err());
        assert_eq!(app.panel, Some(Panel::EditConflict));
        assert_eq!(app.session.body, "本地未保存的片段");
        app.rescue()?;
        assert_eq!(app.session.body, "本地未保存的片段");
        assert_eq!(app.state["book"], 2);
        assert_eq!(
            app.request(json!({"op":"load","book":1,"chapter":5}))?["draft"]["body"],
            "外部改动"
        );
        Ok(())
    }
    #[test]
    fn long_chinese_chapter_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        crate::support::seed(dir.path())?;
        let mut app = Studio::new(dir.path().into())?;
        let body = "又是一年春，海港上的灯塔亮了。🌊\n".repeat(6000);
        app.session.body = body.clone();
        app.session.dirty = Some(Instant::now());
        let g = app.session.generation;
        app.save()?;
        assert_eq!(app.session.generation, g);
        app.select_chapter(2)?;
        app.select_chapter(5)?;
        assert_eq!(app.session.tabs, [5, 2]);
        assert_eq!(app.session.body, body);
        app.change(json!({"op":"restore","index":0}))?;
        assert_ne!(app.session.body, body);
        app.preview(1)?;
        assert_eq!(app.form.preview["body"], body);
        Ok(())
    }
    #[test]
    fn import_headings_and_order() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut files = [dir.path().join("10.txt"), dir.path().join("2.md")];
        fs::write(&files[0], "无标题")?;
        fs::write(&files[1], "\u{feff}## 第十二章 潮声\r\n\r\n雨停。")?;
        let docs = import(&mut files, false)?;
        assert_eq!(
            docs[0],
            json!({"title":"2","body":"## 第十二章 潮声\n\n雨停。"})
        );
        let result = import(&mut files, true)?;
        assert_eq!(result[0], json!({"title":"潮声","body":"雨停。"}));
        assert_eq!(result[1]["title"], "10");
        Ok(())
    }
    #[test]
    fn mcp_reply_isolates_failures_and_avoids_false_state() -> Result<()> {
        let dir = tempfile::tempdir()?;
        crate::support::seed(dir.path())?;
        let mut app = Studio::new(dir.path().into())?;
        app.form.mcp_status = json!({});
        app.mcp_reply(
            "connect",
            json!({"results":[
                {"role":"writer","ok":true,"reply":{"status":"on","name":"writer"}},
                {"role":"reviewer","ok":false,"error":"模拟部分失败"}
            ]}),
        );
        assert_eq!(app.form.mcp_status["writer"]["status"], "on");
        assert_eq!(app.form.mcp_status["reviewer"]["status"], "error");
        assert_eq!(
            app.form.mcp_results["results"][0],
            json!({"role":"writer","ok":true,"reply":{"status":"on","name":"writer"}})
        );
        assert!(app.form.mcp_results["results"][1]["ok"] == false);
        assert!(app.error.contains("模拟部分失败"));
        assert!(app.notice.is_empty());

        app.error.clear();
        app.mcp_reply(
            "status",
            json!({"results":[
                {"role":"writer","ok":true,"reply":{"status":"on"}},
                {"role":"reader","ok":false,"error":"模拟读取失败"}
            ]}),
        );
        assert_eq!(app.form.mcp_status["writer"]["status"], "on");
        assert_eq!(app.form.mcp_status["reader"]["status"], "error");
        assert_eq!(app.error, "模拟读取失败");

        app.error.clear();
        app.notice.clear();
        app.mcp_reply(
            "connect",
            json!({"results":[
                {"role":"writer","ok":true,"reply":{"status":"off"}},
                {"role":"admin","ok":true,"reply":{"status":"on"}}
            ]}),
        );
        assert_eq!(app.form.mcp_status["writer"]["status"], "error");
        assert!(app.form.mcp_results["results"][0]["ok"] == false);
        assert!(app.form.mcp_results["results"][1]["ok"] == false);
        assert!(app.form.mcp_status.get("admin").is_none());
        assert!(!app.error.is_empty());
        assert!(app.notice.is_empty());
        Ok(())
    }
    #[test]
    fn mcp_failures_distinguish_conflict_from_unknown_and_drop_stale_state() -> Result<()> {
        let dir = tempfile::tempdir()?;
        crate::support::seed(dir.path())?;
        let mut app = Studio::new(dir.path().into())?;
        app.form.mcp_status = json!({
            "writer":{"status":"on"},
            "reviewer":{"status":"on"},
            "reader":{"status":"on"}
        });
        app.form.mcp_results = json!({"op":"connect","results":[]});
        app.form.mcp_verify = json!({"verified":true});
        app.mcp_reply(
            "disconnect",
            json!({"results":[
                {"role":"writer","ok":false,"outcome":"conflict","error":"同名连接已禁用或配置不同，未修改。请在客户端核对。"},
                {"role":"reviewer","ok":false,"error":"客户端已执行操作，但回读配置未确认，请刷新后核对"}
            ]}),
        );
        assert_eq!(app.form.mcp_status["writer"]["status"], "conflict");
        assert_eq!(app.form.mcp_results["results"][0]["outcome"], "conflict");
        assert_eq!(app.form.mcp_status["reviewer"]["status"], "error");
        assert_eq!(app.form.mcp_status["reviewer"]["outcome"], "unknown");
        assert_eq!(app.form.mcp_results["results"][1]["outcome"], "unknown");
        assert!(app.form.mcp_verify.is_null());
        assert!(app.error.contains("操作结果未知"));
        assert!(app.error.contains("重新检测"));
        assert!(app.error.contains("回读配置未确认"));
        assert!(app.notice.is_empty());

        app.error.clear();
        app.mcp_reply(
            "status",
            json!({"results":[
                {"role":"writer","ok":true,"reply":{"status":"off"}}
            ]}),
        );
        assert_eq!(app.form.mcp_status["writer"]["status"], "off");
        assert!(app.form.mcp_status.get("reviewer").is_none());
        assert!(app.form.mcp_status.get("reader").is_none());

        app.error.clear();
        app.mcp_reply(
            "status",
            json!({"results":[
                {"role":"writer","ok":false,"error":"模拟读取失败"}
            ]}),
        );
        assert_eq!(app.form.mcp_status["writer"]["status"], "error");
        assert_eq!(app.form.mcp_status["writer"]["outcome"], "read");
        assert!(app.error.contains("模拟读取失败"));
        Ok(())
    }
}
