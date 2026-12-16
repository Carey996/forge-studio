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
    pub(super) fn preview(&mut self, i: usize) -> Result<()> {
        self.form.preview = self.request(json!({"op":"preview","index":i}))?;
        self.form.version = i;
        Ok(())
    }
    pub(super) fn client(&mut self, action: &str) {
        self.busy = true;
        self.form.status.clear();
        self.error.clear();
        let req = json!({"client":self.form.client,"book":self.state["book"],"role":self.form.role,"action":action});
        let tx = self.tx.clone();
        let root = self.root.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Client(connect::request(&root, &req)));
        });
    }
    pub(super) fn dialog(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        if self.busy {
            info(
                ui,
                if self.panel == "云文档" {
                    self.docs.loading()
                } else {
                    "正在处理，请稍候…"
                },
            );
            return Ok(());
        }
        if self.worker.is_some() && matches!(self.panel, "本地 Agent" | "Agent 管理 · API 与 A2A")
        {
            info(ui, &self.progress);
            if ui.button("停止测试").danger().clicked()
                && let Some(cancel) = &self.worker
            {
                cancel.store(true, Ordering::Relaxed);
            }
            return Ok(());
        }
        ui.scroll().fill().gap(16).children(|ui|->Result<()>{
            if self.form.picker.is_some(){return ui.key("model-picker",|ui|self.model_picker(ui));}
            let f=&mut self.form;
            match self.panel{
                "我的书库"=>{
                    let mut selected=None;
                    for b in list(&self.state["library"]){
                        if ui.button(format!("{}     ·     {} 章",s(&b["name"]),b["chapters"])).icon(I::Files).outline().large().w_fill().clicked(){selected=Some(b["book"].clone());}
                    }
                    if let Some(book)=selected{self.change(json!({"op":"load","book":book,"chapter":0}))?;}
                    ui.row().gap(8).children(|ui|->Result<()>{
                        if tool(ui,I::FolderOpen,"导入书稿"){self.show("导入书稿")?;}
                        if ui.button("新建作品").primary().icon(I::Plus).clicked(){self.show("新建作品")?;}
                        Ok(())
                    })?;
                }
                "新建作品"|"新建章节"|"导入书稿"=>{
                    let chapter=self.panel=="新建章节";let files=self.panel=="导入书稿";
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
                        self.change(a)?;self.filter.clear();
                    }
                }
                "作品资料"|PLANNING|RESEARCH=>self.material_ui(ui)?,
                "工作区"=>self.workspace_panel(ui)?,
                "故事设定"=>{
                    ui.text_input(&mut f.name).w_fill().placeholder("作品名称").max_length(120);
                    ui.text("故事设定").font_semibold();
                    info(ui,"详细人物、参考资料和分卷大纲可在左栏「作品资料」中分篇管理。");
                    ui.textarea(&mut f.lore).w_fill().h(200).placeholder("世界观、人物、时间线与文风");
                    ui.text("全书大纲").font_semibold();
                    ui.textarea(&mut f.plan).w_fill().h(170).placeholder("故事结构与情节走向");
                    let dates:Vec<_>=list(&self.state["referenceDates"]).iter().enumerate().rev().map(|(i,d)|(i,format!("第 {} 版  ·  {}",i+1,date(d)))).collect();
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
                "版本记录"=>{
                    let versions:Vec<_>=list(&self.state["versions"]).iter().enumerate().rev().map(|(i,v)|(i,format!("v{}   {}    ·    {}    ·    {} 字",i+1,date(&v["date"]),s(&v["reason"]),v["count"]))).collect();
                    let mut i=f.version;
                    if ui.select(&mut i,&versions).w_fill().changed(){self.preview(i)?;}
                    let d=&self.form.preview;
                    ui.text(s(&d["title"])).font_semibold().text_size(20);
                    info(ui,s(&d["outline"]));
                    ui.text(s(&d["body"])).w_fill().text_size(16).line_height(26);
                    if ui.button("恢复为新版本").primary().disabled(i+1==versions.len()).clicked(){self.change(json!({"op":"restore","index":i}))?;}
                }
                "候选稿预览"=>{ui.text(s(&f.preview["body"])).w_fill().text_size(16).line_height(26);}
                "编辑冲突"=>{
                    info(ui,"其他窗口已修改作品。另存本章会保留本次输入和原书的最新内容。");
                    if ui.button("另存本章为独立作品").primary().clicked(){self.rescue()?;}
                }
                "投稿"=>self.publish(ui)?,
                "本地 Agent"=>self.agents(ui)?,
                "调度台"=>self.dispatch(ui)?,
                "Agent 管理 · API 与 A2A"=>self.api_manager(ui)?,
                "MCP 接入"=>self.mcp(ui)?,
                "云文档"=>self.service_ui(ui)?,
                _=>()
            }
            Ok(())
        })
    }
    fn rescue(&mut self) -> Result<()> {
        let name = format!(
            "{}（冲突副本）",
            s(&self.state["name"]).chars().take(100).collect::<String>()
        );
        self.change(json!({"op":"create","name":name,"lore":self.state["lore"],"files":[{"title":self.edit.title,"outline":self.edit.outline,"body":self.edit.body}]}))
    }
    fn publish(&mut self, ui: &mut Ui<'_>) -> Result<()> {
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
                    if ui
                        .button(l)
                        .outline()
                        .disabled(self.state["signed"] != true)
                        .clicked()
                    {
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
        let current = self.request(json!({
            "op":"workspace_open",
            "previous":self.state["workspace"]["path"]
        }))?;
        let workspace = current["exported"].as_str().context("作品工作区不可用")?;
        let path =
            local::executable(cli).with_context(|| format!("找不到 {}", local::label(cli)))?;
        forge_studio::system::terminal(&path, std::path::Path::new(workspace))
    }
    fn agents(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let f = &mut self.form;
        let manage = ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text("内置 Agent").font_semibold().text_size(17);
            ui.text(format!("{} 个服务", f.profiles.len())).muted();
            ui.spacer();
            ui.button("管理 API").icon(I::Settings).outline().clicked()
        });
        if manage {
            self.panel = "Agent 管理 · API 与 A2A";
            self.error.clear();
            return Ok(());
        }
        let workspace = &self.state["workspace"];
        if let Some(error) = workspace["error"].as_str() {
            ui.text(format!("外部 Agent 暂不可用 · {error}"))
                .w_fill()
                .text_color(Color::hex(0xb34426));
        } else {
            let path = s(&workspace["path"]);
            ui.text(format!("外部 Agent 工作区  ·  {path}"))
                .muted()
                .text_size(13)
                .w_fill()
                .truncate()
                .tooltip(path);
        }
        if f.clients.is_empty() {
            info(
                ui,
                "点击「管理 API」添加 OpenAI 兼容接口，或安装 DSH、WorkBuddy Code、Codex、Claude Code、Gemini CLI、Ollama。",
            );
            return Ok(());
        }
        if f.clients
            .iter()
            .any(|c| matches!(c.0.as_str(), "dsh" | "codebuddy" | "ollama" | "gemini"))
        {
            ui.text("快速选择校验员").font_semibold();
            ui.row().gap(8).children(|ui| {
                for (cli, model, label) in [
                    ("dsh", "deepseek-flash", "DSH · Flash"),
                    ("codebuddy", "", "WorkBuddy · 默认"),
                    ("gemini", "flash", "Gemini · Flash"),
                    ("ollama", "", "Ollama · 本地"),
                ] {
                    if f.clients.iter().any(|c| c.0 == cli)
                        && ui.button(label).small().outline().clicked()
                    {
                        f.reviewer = cli.into();
                        f.review_model = model.into();
                    }
                }
            });
        }
        if ui
            .checkbox(
                &mut f.parallel,
                "并行校验 · 两位校验员同时检查，任一发现硬冲突都会拦截",
            )
            .changed()
            && f.parallel
            && (f.secondary.is_empty()
                || f.secondary == f.reviewer && f.secondary_model == f.review_model)
        {
            f.secondary = f
                .clients
                .iter()
                .find(|c| c.0 != f.reviewer)
                .map(|c| c.0.clone())
                .unwrap_or_else(|| f.reviewer.clone());
            f.secondary_model.clear();
        }
        let mut roles = vec![
            (
                "reviewer",
                "校验员   ·   建议使用低成本模型",
                &mut f.reviewer,
                &mut f.review_model,
            ),
            (
                "writer",
                "主笔   ·   建议使用高质量模型",
                &mut f.writer,
                &mut f.writer_model,
            ),
        ];
        if f.parallel {
            roles.insert(
                1,
                (
                    "secondary",
                    "第二校验员",
                    &mut f.secondary,
                    &mut f.secondary_model,
                ),
            );
        }
        for (role, label, cli, model) in roles {
            ui.text(label).font_semibold();
            let mut pick = false;
            ui.row().w_fill().gap(10).children(|ui| {
                if ui.select(cli, &f.clients).w(198).changed() {
                    model.clear();
                }
                let profile = f.profiles.iter().find(|p| p.id == *cli);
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
                f.picker = Some(models::Picker::start(role, cli, model, &f.profiles)?);
                self.error.clear();
            }
            if matches!(cli.as_str(), "codebuddy" | "codebuddy-acp") && model == "fast-model" {
                info(
                    ui,
                    "fast-model 是旧快捷项。可点「选模型」查看客户端列出的 ID，或清空使用默认模型。",
                );
            }
        }
        if f.reviewer == "dsh" || f.writer == "dsh" || f.parallel && f.secondary == "dsh" {
            info(
                ui,
                "DSH 使用 headless 配置，留空沿用该配置。Flash 预设使用 DeepSeek 官方模型，须有相应授权和额度。",
            );
        }
        if f.reviewer == "gemini" || f.writer == "gemini" || f.parallel && f.secondary == "gemini" {
            info(
                ui,
                "登录时将在本书工作区打开 Gemini CLI。建议用 flash 校验、pro 写稿，留空沿用 CLI 默认模型。可用模型和额度取决于账号。",
            );
            if workspace["error"].is_null()
                && ui
                    .button("登录 Gemini CLI")
                    .outline()
                    .icon(I::ExternalLink)
                    .clicked()
            {
                return self.login("gemini");
            }
        }
        if [&f.reviewer, &f.writer]
            .into_iter()
            .chain(f.parallel.then_some(&f.secondary))
            .any(|v| matches!(v.as_str(), "codebuddy" | "codebuddy-acp"))
        {
            info(
                ui,
                "腾讯国内个人版同账号共享积分。登录时将在本书工作区打开 WorkBuddy Code，可输入 /login 登录同一账号。",
            );
            if workspace["error"].is_null()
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
            if f.parallel {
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
        if let Some(id) = f.proposal {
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
            let mut a = json!({"task":task,"proposal":f.proposal,"writer":{"cli":f.writer,"model":f.writer_model.trim()},"reviewer":{"cli":f.reviewer,"model":f.review_model.trim()}});
            if f.parallel {
                a["secondary"] = json!({"cli":f.secondary,"model":f.secondary_model.trim()});
            }
            if task == "save" {
                let saved = jobs::settings(&a, &f.profiles)?;
                local::save_options(&self.root, &saved)?;
                self.notice = "已保存分工，未调用模型".into();
                self.error.clear();
                return Ok(());
            }
            self.run_agent(a)?;
        }
        Ok(())
    }
    fn mcp(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let f = &mut self.form;
        ui.text(format!("《{}》", s(&self.state["name"])))
            .font_semibold()
            .text_size(18);
        let roles = choices(&[
            ("reader", "只读 · 查阅书稿"),
            ("writer", "主笔 · 提交候选稿"),
            ("reviewer", "校验员 · 提交报告"),
            ("publisher", "投稿助手 · 仅取定稿"),
        ]);
        let mut changed = ui.select(&mut f.role, &roles).w_fill().changed();
        let mut action = None;
        if !f.clients.is_empty() {
            changed |= ui.select(&mut f.client, &f.clients).w_fill().changed();
            info(
                ui,
                "仅授权当前作品和所选角色。配置将写入客户端的用户设置，新开会话或重启客户端后生效。",
            );
            if f.client == "codebuddy" {
                info(
                    ui,
                    "注册到 WorkBuddy Code CLI 的用户配置。桌面版可能使用独立配置。",
                );
            }
            if changed {
                action = Some("status");
            } else {
                match f.status.as_str() {
                    "on" => {
                        if ui.button("已接入，断开连接").outline().clicked() {
                            action = Some("disconnect");
                        }
                    }
                    "off" => {
                        if ui.button("一键接入").icon(I::Link).primary().clicked() {
                            action = Some("connect");
                        }
                    }
                    "conflict" => info(ui, "存在同名的其他配置，未更改。"),
                    _ => {
                        if ui.button("重新检测").clicked() {
                            action = Some("status");
                        }
                    }
                }
            }
        } else {
            info(
                ui,
                "未检测到 Codex、Claude Code、Gemini CLI 或 WorkBuddy Code，可以复制配置给其他 MCP 客户端。",
            );
        }
        ui.separator();
        if ui
            .button("其他客户端 · 复制配置")
            .ghost()
            .icon(I::Copy)
            .clicked()
        {
            let book = self.state["book"].to_string();
            let config = json!({"mcpServers":{(format!("forge-{book}-{}",f.role)):{"command":self.state["exe"],"args":["--home",self.state["home"],"--book",book,"--role",f.role]}}});
            ui.copy_text(serde_json::to_string_pretty(&config)?);
            self.notice = "已复制 MCP 配置".into();
        }
        if let Some(op) = action {
            self.client(op);
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn foreign_edit_cannot_be_overwritten_on_tab_switch() -> Result<()> {
        let dir = tempfile::tempdir()?;
        crate::support::seed(dir.path())?;
        let mut app = Studio::new(dir.path().into())?;
        app.edit.body = "本地未保存的片段".into();
        app.edit.dirty = Some(Instant::now());
        app.request(json!({"op":"save","title":"其他窗口","outline":"","body":"外部改动"}))?;
        assert!(app.select_chapter(3).is_err());
        assert_eq!(app.panel, "编辑冲突");
        assert_eq!(app.edit.body, "本地未保存的片段");
        app.rescue()?;
        assert_eq!(app.edit.body, "本地未保存的片段");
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
        app.edit.body = body.clone();
        app.edit.dirty = Some(Instant::now());
        let g = app.edit.generation;
        app.save()?;
        assert_eq!(app.edit.generation, g);
        app.select_chapter(2)?;
        app.select_chapter(5)?;
        assert_eq!(app.tabs, [5, 2]);
        assert_eq!(app.edit.body, body);
        app.change(json!({"op":"restore","index":0}))?;
        assert_ne!(app.edit.body, body);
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
}
