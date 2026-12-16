mod agents;
mod dispatch;
mod editor;
mod materials;
mod models;
mod panels;
mod preparation;
mod services;
mod workspace;
use crate::jobs;
use anyhow::{Context, Result, ensure};
use cpui::{App, Bitmap, Color, FileDialog, IconName as I, Shortcut, Ui, Window};
use forge_studio::{cloud, connect, desktop, local};
use novel_domain::{PLANNING, RESEARCH};
use serde_json::{Value, json};
use services::Documents;
use std::{
    path::PathBuf,
    sync::{atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn num(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn blocked(v: &Value) -> bool {
    list(v)
        .iter()
        .any(|a| list(&a["issues"]).iter().any(|i| i["level"] == "block"))
}
fn count(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}
fn open(path: &str) -> Result<()> {
    forge_studio::system::open(path)
}
fn choices(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(v, l)| (v.to_string(), l.to_string()))
        .collect()
}
fn info(ui: &mut Ui<'_>, text: impl std::fmt::Display) {
    ui.text(text).muted().text_size(13).w_fill();
}
fn tool(ui: &mut Ui<'_>, icon: I, label: &str) -> bool {
    ui.button(label).icon(icon).ghost().clicked()
}
fn icon(ui: &mut Ui<'_>, icon: I, label: &str) -> bool {
    ui.button(label)
        .icon(icon)
        .icon_only()
        .ghost()
        .tooltip(label)
        .clicked()
}

#[derive(Default)]
struct Form {
    name: String,
    plan: String,
    lore: String,
    paths: Vec<PathBuf>,
    workspace: Option<PathBuf>,
    version: usize,
    preview: Value,
    clients: Vec<(String, String)>,
    profiles: Vec<forge_studio::api::Profile>,
    api: agents::ApiEditor,
    picker: Option<models::Picker>,
    desk: Option<dispatch::Desk>,
    secondary: String,
    secondary_model: String,
    parallel: bool,
    writer: String,
    reviewer: String,
    writer_model: String,
    review_model: String,
    role: String,
    client: String,
    status: String,
    proposal: Option<u64>,
}
#[derive(Default)]
struct Editor {
    title: String,
    outline: String,
    body: String,
    count: usize,
    dirty: Option<Instant>,
    failed: bool,
    generation: u64,
    locate: Option<String>,
}
enum Event {
    Progress(Value),
    Client(Result<Value>),
    Cloud(Result<Value>),
    MaterialSearch(Result<materials::Hits>),
}
pub struct Studio {
    root: PathBuf,
    registry: forge_studio::api::Registry,
    state: Value,
    edit: Editor,
    tabs: Vec<u64>,
    filter: String,
    reveal_chapter: bool,
    focus: bool,
    expanded: bool,
    proposals: bool,
    left: f32,
    right: f32,
    font: u32,
    cover: Bitmap,
    pub(super) logo: Bitmap,
    panel: &'static str,
    form: Form,
    docs: Documents,
    materials: materials::Library,
    error: String,
    notice: String,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    remote: mpsc::Sender<Value>,
    worker: Option<jobs::Cancel>,
    progress: String,
    busy: bool,
    last_poll: Instant,
}
impl Studio {
    pub fn new(root: PathBuf) -> Result<Self> {
        let state = desktop::handle(&root, &json!({"op":"load"}))?;
        let (tx, rx) = mpsc::channel();
        let (remote, requests) = mpsc::channel();
        let cfg = forge_studio::system::config()?.join("documents.json");
        let mut cloud = cloud::Cloud::new(root.clone(), cfg);
        let updates = tx.clone();
        thread::spawn(move || {
            for req in requests {
                if updates.send(Event::Cloud(cloud.run(req))).is_err() {
                    break;
                }
            }
        });
        let mut app = Self {
            registry: forge_studio::api::Registry::user()?,
            root,
            state: Value::Null,
            edit: Editor::default(),
            tabs: vec![],
            filter: String::new(),
            reveal_chapter: true,
            focus: false,
            expanded: true,
            proposals: false,
            left: 245.,
            right: 324.,
            font: 18,
            cover: Bitmap::from_png(include_bytes!("../../assets/cover.png")).unwrap(),
            logo: Bitmap::from_png(include_bytes!("../../assets/icon.png")).unwrap(),
            panel: "",
            form: Form::default(),
            docs: Documents::default(),
            materials: Default::default(),
            error: String::new(),
            notice: String::new(),
            tx,
            rx,
            remote,
            worker: None,
            progress: String::new(),
            busy: false,
            last_poll: Instant::now(),
        };
        app.receive(state);
        Ok(app)
    }
    fn receive(&mut self, state: Value) {
        if state["book"].is_null() {
            self.tabs.clear();
            self.edit = Editor::default();
            self.state = state;
            return;
        }
        let n = num(&state["chapter"]);
        let book = state["book"] != self.state["book"];
        let changed = book || state["chapter"] != self.state["chapter"];
        if book {
            self.tabs.clear();
            self.filter.clear();
        }
        if changed {
            self.reveal_chapter = true;
            self.proposals = !list(&state["candidates"]).is_empty();
        }
        if !self.tabs.contains(&n) {
            self.tabs.push(n);
        }
        let d = &state["draft"];
        if changed || self.state["draft"] != *d || self.edit.dirty.is_some() {
            self.edit = Editor {
                generation: self.edit.generation + 1,
                title: s(&d["title"]).into(),
                outline: s(&d["outline"]).into(),
                body: s(&d["body"]).into(),
                count: count(s(&d["body"])),
                ..Default::default()
            };
        }
        self.state = state;
    }
    fn scoped(&self, mut a: Value) -> Value {
        for k in ["book", "chapter", "epoch"] {
            if a[k].is_null() {
                a[k] = self.state[k].clone();
            }
        }
        a
    }
    fn request(&self, a: Value) -> Result<Value> {
        desktop::handle(&self.root, &self.scoped(a))
    }
    fn change(&mut self, a: Value) -> Result<()> {
        let state = self.request(a)?;
        self.receive(state);
        self.panel = "";
        Ok(())
    }
    fn save(&mut self) -> Result<()> {
        if self.edit.dirty.is_none() {
            return Ok(());
        }
        let e = &self.edit;
        let r =
            self.request(json!({"op":"save","title":e.title,"body":e.body,"outline":e.outline}));
        match r {
            Ok(v) => {
                self.state = v;
                self.edit.dirty = None;
                self.edit.failed = false;
                Ok(())
            }
            Err(err) => {
                self.edit.failed = true;
                if err.to_string().contains("书稿已变化") {
                    self.panel = "编辑冲突";
                }
                Err(err)
            }
        }
    }
    fn select_chapter(&mut self, n: u64) -> Result<()> {
        self.save()?;
        self.change(json!({"op":"load","chapter":n}))
    }
    fn show(&mut self, panel: &'static str) -> Result<()> {
        self.save()?;
        self.form = Form::default();
        self.error.clear();
        self.panel = panel;
        let f = &mut self.form;
        match panel {
            "作品资料" | PLANNING | RESEARCH => {
                self.materials = materials::Library::for_panel(panel)
            }
            "故事设定" => {
                f.name = s(&self.state["name"]).into();
                f.plan = s(&self.state["plan"]).into();
                f.lore = s(&self.state["lore"]).into();
            }
            "版本记录" => {
                let i = list(&self.state["versions"]).len() - 1;
                self.preview(i)?;
            }
            "云文档" => {
                self.docs = Documents::new();
                self.cloud(json!({"action":"services"}))?;
            }
            "本地 Agent" | "调度台" | "MCP 接入" => {
                let a = local::options(&self.root);
                f.clients = list(&a["names"])
                    .iter()
                    .map(s)
                    .filter(|v| {
                        panel != "MCP 接入"
                            || matches!(*v, "codex" | "claude" | "codebuddy" | "gemini")
                    })
                    .map(|v| (v.into(), local::label(v).into()))
                    .collect();
                if panel != "MCP 接入" {
                    match self.registry.list() {
                        Ok(profiles) => f.profiles = profiles,
                        Err(e) => self.error = e.to_string(),
                    }
                    f.update_choices();
                }
                let pick = |role: &str| {
                    let old = s(&a["saved"][role]["cli"]);
                    if panel != "MCP 接入" && old.starts_with("api:") {
                        return old.to_owned();
                    }
                    f.clients
                        .iter()
                        .find(|(v, _)| v == old)
                        .or(f.clients.first())
                        .map(|a| a.0.clone())
                        .unwrap_or_default()
                };
                f.writer = pick("writer");
                f.reviewer = pick("reviewer");
                if a["saved"]["writer"]["cli"] == f.writer {
                    f.writer_model = s(&a["saved"]["writer"]["model"]).into();
                }
                if a["saved"]["reviewer"]["cli"] == f.reviewer {
                    f.review_model = s(&a["saved"]["reviewer"]["model"]).into();
                } else if a["saved"]["reviewer"].is_null() && f.clients.iter().any(|c| c.0 == "dsh")
                {
                    f.reviewer = "dsh".into();
                    f.review_model = "deepseek-flash".into();
                }
                if panel != "MCP 接入" {
                    f.parallel = a["saved"]["secondary"].is_object();
                    f.secondary = pick("secondary");
                    if a["saved"]["secondary"]["cli"] == f.secondary {
                        f.secondary_model = s(&a["saved"]["secondary"]["model"]).into();
                    }
                    if !f.parallel {
                        f.secondary = f
                            .clients
                            .iter()
                            .find(|v| v.0 != f.reviewer)
                            .map(|c| c.0.clone())
                            .unwrap_or_else(|| f.reviewer.clone());
                    }
                    f.update_choices();
                }
                if panel == "调度台" {
                    f.desk = Some(dispatch::Desk::load(
                        &self.root,
                        num(&self.state["book"]),
                        f,
                    )?);
                }
                f.client = f.clients.first().map(|a| a.0.clone()).unwrap_or_default();
                f.role = "reader".into();
                if panel == "MCP 接入" && !f.client.is_empty() {
                    self.client("status");
                }
            }
            _ => (),
        }
        Ok(())
    }
    fn tick(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        if self.state["book"].is_null() {
            if self.panel.is_empty() && self.last_poll.elapsed() >= Duration::from_secs(3) {
                self.last_poll = Instant::now();
                self.change(json!({"op":"load"}))?;
            }
            return Ok(());
        }
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::Progress(v) => {
                    self.progress = format!("{} {}", s(&v["label"]), s(&v["line"]));
                    if v["done"] == true {
                        self.worker = None;
                        if v["task"] == "flow"
                            && v["book"] == self.state["book"]
                            && self.panel == "调度台"
                            && let Some(d) = &mut self.form.desk
                        {
                            d.refresh(&self.root, num(&self.state["book"]))?;
                        }
                        if v["task"] == "discover" {
                            self.form.status = self.progress.clone();
                        }
                        if v["success"] == true {
                            self.notice = self.progress.clone();
                        } else {
                            self.error = self.progress.clone();
                        }
                        self.last_poll = Instant::now() - Duration::from_secs(4);
                    }
                }
                Event::Client(r) => {
                    self.busy = false;
                    self.form.status = s(&r?["status"]).into();
                }
                Event::MaterialSearch(r) => {
                    self.busy = false;
                    self.materials.hits = r?;
                }
                Event::Cloud(r) => {
                    self.busy = false;
                    self.cloud_reply(r?)?;
                }
            }
        }
        if self.panel.is_empty() {
            if ui.shortcut_pressed(Shortcut::command('s')) {
                self.save()?;
                self.notice = "已保存到本地".into();
            }
            if self
                .edit
                .dirty
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(1600))
                && !self.edit.failed
            {
                self.save()?;
            }
            if self.last_poll.elapsed() >= Duration::from_secs(3) && self.edit.dirty.is_none() {
                self.last_poll = Instant::now();
                let poll = self.request(json!({"op":"poll"}))?;
                if poll["serial"] != self.state["serial"]
                    || poll["workspace"] != self.state["workspace"]
                {
                    let old = list(&self.state["candidates"]).len();
                    self.change(json!({"op":"load"}))?;
                    if list(&self.state["candidates"]).len() > old {
                        self.proposals = true;
                    }
                }
            }
        }
        Ok(())
    }
    fn handle(&mut self, r: Result<()>) {
        if let Err(e) = r {
            self.error = format!("{e:#}");
        }
    }
}
impl App for Studio {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let r = self.tick(ui);
        self.handle(r);
        ui.column()
            .fill()
            .gap(0)
            .bg(Color::hex(0xfffefa))
            .children(|ui| {
                if self.state["book"].is_null() {
                    let r = self.welcome(ui);
                    self.handle(r);
                    return;
                }
                if !self.focus {
                    let r = self.toolbar(ui);
                    self.handle(r);
                    ui.separator();
                }
                if self.focus {
                    self.editor(ui);
                } else {
                    let (mut l, mut r) = (self.left, self.right);
                    ui.resizable(&mut l)
                        .min(205)
                        .max(340)
                        .min_rest(760)
                        .first(|ui| self.library(ui))
                        .second(|ui| {
                            ui.resizable(&mut r)
                                .size_second()
                                .min(282)
                                .max(470)
                                .min_rest(420)
                                .first(|ui| self.editor(ui))
                                .second(|ui| self.reports(ui));
                        });
                    (self.left, self.right) = (l, r);
                }
            });
        if !self.panel.is_empty() {
            if !ui.is_dialog_open("panel") {
                ui.open_dialog("panel");
            }
            let name = self.panel;
            ui.sheet("panel")
                .title(name)
                .size(
                    if matches!(
                        name,
                        "云文档"
                            | "作品资料"
                            | PLANNING
                            | RESEARCH
                            | "调度台"
                            | "Agent 管理 · API 与 A2A"
                    ) {
                        720
                    } else {
                        600
                    },
                )
                .children(|ui| {
                    ui.row().w_fill().children(|ui| {
                        ui.spacer();
                        if ui
                            .button("关闭面板")
                            .ghost()
                            .small()
                            .icon(I::Close)
                            .disabled(self.busy)
                            .clicked()
                        {
                            self.close_sheet();
                        }
                    });
                    ui.key(name, |ui| {
                        let r = self.dialog(ui);
                        self.handle(r);
                        if !self.error.is_empty() {
                            ui.text(&self.error)
                                .w_fill()
                                .text_color(Color::hex(0xb34426));
                        }
                    });
                });
            if ui.dialog_dismissed("panel") && !self.busy {
                self.close_sheet();
            }
        }
        if self.panel.is_empty() {
            if ui.is_dialog_open("panel") {
                ui.close_dialog("panel");
            }
            self.docs = Documents::default();
            self.form.api = agents::ApiEditor::default();
            if !self.error.is_empty() {
                ui.toast(std::mem::take(&mut self.error)).danger();
            }
        }
        if !self.notice.is_empty() {
            ui.toast(std::mem::take(&mut self.notice)).success();
        }
        ui.request_repaint_after(Duration::from_millis(
            if self.worker.is_some() || self.busy {
                120
            } else if self.edit.dirty.is_some() {
                400
            } else {
                3000
            },
        ));
    }
    fn close_requested(&mut self, _: Window) -> bool {
        if self.unsaved_material() {
            self.materials.discard = true;
            return false;
        }
        if self.busy || self.worker.is_some() {
            self.error = "请等待后台任务完成，或先停止 Agent".into();
            return false;
        }
        if let Err(e) = self.save() {
            self.error = e.to_string();
            return false;
        }
        true
    }
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use cpui_test::{Harness, Role, Setup};
    fn editor() -> Result<(tempfile::TempDir, Harness<Studio>)> {
        let dir = tempfile::tempdir()?;
        crate::support::seed(dir.path())?;
        let mut app = Studio::new(dir.path().into())?;
        app.registry.path = dir.path().join("config/agents.json");
        let ui = Harness::with(
            Setup::new()
                .size(1320, 835)
                .theme(crate::theme())
                .fonts(cpui::FontSet::default()),
            app,
        );
        Ok((dir, ui))
    }
    #[test]
    fn empty_library_can_import_cancel_and_create_first_book() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let app = Studio::new(dir.path().into())?;
        let mut ui = Harness::with(
            Setup::new()
                .size(1050, 680)
                .theme(crate::theme())
                .fonts(cpui::FontSet::default()),
            app,
        );
        assert!(ui.app.tabs.is_empty());
        assert!(ui.find(Role::Button, "本地 Agent").is_none());
        ui.click(Role::Button, "导入书稿");
        ui.frame();
        assert!(ui.find(Role::Button, "选择章节文件").is_some());
        ui.key(cpui::Key::Escape);
        ui.frame();
        assert!(!dir.path().join("book-1").exists());
        ui.click(Role::Button, "新建作品");
        ui.frame();
        ui.app.form.name = "我的第一本书".into();
        ui.frame();
        ui.click(Role::Button, "创建");
        ui.frame();
        assert_eq!(ui.app.state["name"], "我的第一本书");
        assert_eq!(ui.app.state["book"], 1);
        assert_eq!(ui.app.tabs, [1]);
        assert_eq!(ui.app.state["draft"]["body"], "");
        assert!(ui.find(Role::Button, "本地 Agent").is_some());
        Ok(())
    }
    #[test]
    fn tab_switch_resize_and_long_chapter_input() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.resize(1050, 680);
        for n in [1, 2, 3, 4, 5] {
            let title = s(&ui.app.state["toc"][n - 1]["title"]);
            ui.click(Role::Link, &format!("{n:02}    {title}"));
            ui.frame();
            assert_eq!(num(&ui.app.state["chapter"]), n as u64);
        }
        assert_eq!(ui.app.tabs.len(), 5);
        ui.click(Role::Button, "定位原文");
        ui.frame();
        let long = "晚霞散去，桥上的灯一盏盏亮起来。\n".repeat(6000);
        let start = Instant::now();
        ui.type_text(&long);
        ui.frame();
        eprintln!("CPUI paste + frame {:?}", start.elapsed());
        assert!(ui.app.edit.body.contains(&long));
        let start = Instant::now();
        ui.type_text("远处传来汽笛声。");
        eprintln!("CPUI edit {:?}", start.elapsed());
        assert!(ui.app.edit.body.contains("远处传来汽笛声。"));
        Ok(())
    }
    #[test]
    fn applying_director_suggestion_waits_for_author_before_launching() -> Result<()> {
        use forge_studio::flow::{Plan, Run, Slot, Stage, Team};
        let (_dir, mut ui) = editor()?;
        let mut team = Team::new();
        team.insert(
            "researcher".into(),
            Slot {
                cli: "gemini".into(),
                model: "flash".into(),
            },
        );
        let mut r = Run::start(
            1,
            5,
            1,
            Plan {
                advise: true,
                ..Plan::default()
            },
            team,
        )?;
        r.record(Stage::Direct, "总编".into(), json!({"reason":"先查资料","research":true,"planning":true,"reverse":false,"revise":true,"assign":{"planner":"researcher"}}).to_string(),None);
        r.status = "done".into();
        forge_studio::store::Store::open(&ui.app.root)?.checkpoint(&r)?;
        for action in ["调度台", "任务中心", "查看成果", "应用建议并检查分工"] {
            ui.click(Role::Button, action);
            ui.frame();
        }
        assert!(ui.app.worker.is_none());
        assert!(ui.find(Role::Button, "开始执行").is_some());
        ui.click(Role::Button, "保存工作流");
        ui.frame();
        let (plan, team) = forge_studio::store::Store::open(&ui.app.root)?
            .workflow(1)?
            .unwrap();
        assert!(plan.research && plan.planning && plan.revise && !plan.advise);
        assert!(team["planner"] == team["researcher"]);
        Ok(())
    }

    #[test]
    fn history_opens_research_as_an_unsaved_private_draft() -> Result<()> {
        use forge_studio::flow::{Plan, Run, Stage};
        let (_dir, mut ui) = editor()?;
        let mut r = Run::start(
            1,
            5,
            1,
            Plan {
                research: true,
                ..Plan::default()
            },
            Default::default(),
        )?;
        r.record(Stage::Research, "调研员".into(), "# 年鉴摘录".into(), None);
        r.status = "done".into();
        r.at = 1_797_086_820_000;
        r.outputs[0].at = r.at;
        r.note = "调研完成".into();
        forge_studio::store::Store::open(&ui.app.root)?.checkpoint(&r)?;
        ui.click(Role::Button, "调度台");
        ui.frame();
        ui.click(Role::Button, "任务中心");
        ui.frame();
        ui.click(Role::Button, "查看成果");
        ui.frame();
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("dispatch-history");
        }
        ui.click(Role::Button, "转为个人文档草稿");
        ui.frame();
        assert_eq!(ui.app.panel, RESEARCH);
        assert!(ui.app.unsaved_material());
        assert_eq!(ui.app.state["materials"], json!([]));
        ui.click(Role::Button, "保存文档");
        ui.frame();
        assert_eq!(ui.app.state["materials"][0]["shared"], false);
        assert_eq!(
            ui.app.request(json!({"op":"material","id":1}))?["body"],
            "# 年鉴摘录"
        );
        Ok(())
    }

    #[test]
    fn opens_dispatch_and_registers_a2a_without_a_model() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.resize(1050, 680);
        ui.click(Role::Button, "调度台");
        ui.frame();
        assert!(ui.find(Role::Button, "任务中心").is_some());
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("dispatch");
        }
        ui.click(Role::Button, "角色分工");
        ui.frame();
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("dispatch-team");
        }
        ui.click(Role::Button, "保存工作流");
        ui.frame();
        assert!(
            forge_studio::store::Store::open(&ui.app.root)?
                .workflow(1)?
                .is_some()
        );
        ui.click(Role::Button, "Agent 管理");
        ui.frame();
        ui.click(Role::Button, "添加 A2A");
        ui.frame();
        ui.click(Role::TextInput, "配置名称");
        ui.type_text("远程编辑");
        ui.click(Role::TextInput, "Agent Card 地址");
        ui.type_text("http://localhost:9000");
        ui.click(Role::Button, "保存 A2A");
        ui.frame();
        assert_eq!(ui.app.registry.list()?.len(), 1);
        ui.click(Role::Button, "返回调度台");
        ui.frame();
        ui.click(Role::Button, "任务中心");
        ui.frame();
        assert!(ui.find(Role::Button, "工作流").is_some());
        Ok(())
    }

    #[test]
    fn presets_only_change_the_reviewer_and_can_be_saved_without_inference() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.click(Role::Button, "本地 Agent");
        ui.app.form.clients = local::CLIENTS
            .iter()
            .map(|(key, label)| (key.to_string(), label.to_string()))
            .collect();
        ui.app.form.writer = "codex".into();
        ui.app.form.writer_model = "writer".into();
        ui.frame();
        ui.click(Role::Button, "DSH · Flash");
        ui.frame();
        assert_eq!(ui.app.form.review_model, "deepseek-flash");
        ui.click(Role::Button, "Gemini · Flash");
        ui.frame();
        assert_eq!(ui.app.form.reviewer, "gemini");
        assert_eq!(ui.app.form.review_model, "flash");
        assert!(ui.find(Role::Button, "登录 Gemini CLI").is_some());
        ui.click(Role::Button, "WorkBuddy · 默认");
        ui.frame();
        assert!(ui.app.form.review_model.is_empty());
        assert_eq!(ui.app.form.writer_model, "writer");
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("agents");
        }
        ui.click(Role::Button, "保存分工");
        ui.frame();
        assert_eq!(
            local::options(&ui.app.root)["saved"]["reviewer"]["cli"],
            "codebuddy"
        );
        assert!(ui.app.worker.is_none());
        ui.app.form.review_model = "--invalid".into();
        ui.frame();
        ui.click(Role::Button, "测试校验员");
        ui.frame();
        assert!(!ui.app.error.is_empty());
        assert!(ui.app.worker.is_none());
        Ok(())
    }
    #[test]
    fn selecting_a_model_only_updates_the_requested_role() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.resize(1050, 680);
        ui.click(Role::Button, "本地 Agent");
        ui.app.form.clients = vec![("codebuddy".into(), "WorkBuddy Code".into())];
        ui.app.form.reviewer = "codebuddy".into();
        ui.app.form.writer = "codebuddy".into();
        ui.app.form.writer_model = "writer".into();
        ui.app.form.review_model = "fast-model".into();
        ui.frame();
        assert_eq!(
            ui.all(Role::Button)
                .iter()
                .filter(|b| b.name() == Some("选模型"))
                .count(),
            2
        );
        ui.app.form.picker = Some(models::Picker::fixture("reviewer"));
        ui.frame();
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("model-picker");
        }
        ui.click(Role::TextInput, "搜索模型");
        ui.type_text("free");
        ui.frame();
        assert!(ui.find(Role::Button, "hy4std").is_none());
        ui.click(Role::Button, "hy4flash-free");
        ui.frame();
        assert_eq!(ui.app.form.review_model, "hy4flash-free");
        assert_eq!(ui.app.form.writer_model, "writer");
        assert!(ui.app.worker.is_none());
        ui.app.show("调度台")?;
        ui.app.form.picker = Some(models::Picker::fixture("researcher"));
        ui.frame();
        ui.click(Role::Button, "hy4std");
        ui.frame();
        assert_eq!(
            ui.app.form.desk.as_ref().unwrap().team["researcher"].model,
            "hy4std"
        );
        Ok(())
    }

    #[test]
    fn material_sheet_persists_and_guards_unsaved_edits() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.resize(1050, 680);
        ui.click(Role::Button, "作品资料");
        ui.frame();
        ui.click(Role::Button, "新建文档");
        ui.frame();
        ui.click(Role::TextInput, "文档标题");
        ui.type_text("沈砚");
        ui.click(Role::MultilineTextInput, "资料正文");
        ui.type_text("修钟师，随身携带一块铜怀表。");
        ui.key(cpui::Key::Escape);
        ui.frame();
        ui.frame();
        ui.click(Role::Button, "继续编辑");
        ui.frame();
        ui.click(Role::Button, "保存文档");
        ui.frame();
        assert_eq!(ui.app.state["materials"][0]["title"], "沈砚");
        ui.click(Role::Button, "沈砚");
        ui.frame();
        let v = ui.app.request(json!({"op":"material","id":1}))?;
        assert_eq!(v["body"], "修钟师，随身携带一块铜怀表。");
        Ok(())
    }
    #[test]
    fn research_can_seed_a_private_plan_without_copying_the_source() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.resize(1050, 680);
        ui.click(Role::Button, "调研资料");
        ui.frame();
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("research");
        }
        ui.click(Role::Button, "来源笔记");
        ui.frame();
        ui.click(Role::TextInput, "文档标题");
        ui.type_text("潮汐表");
        ui.click(Role::MultilineTextInput, "资料正文");
        ui.type_text("港务年鉴");
        ui.click(Role::Button, "保存文档");
        ui.frame();
        ui.click(Role::TextInput, "搜索资料");
        ui.type_text("港务年鉴");
        ui.frame();
        assert!(ui.find(Role::Button, "潮汐表").is_none());
        ui.click(Role::Button, "搜正文");
        let start = Instant::now();
        while ui.app.busy && start.elapsed() < Duration::from_secs(3) {
            ui.frame();
        }
        ui.frame();
        ui.click(Role::Button, "潮汐表");
        ui.frame();
        ui.click(Role::Button, "据此策划");
        ui.frame();
        assert_eq!(ui.app.panel, "创作策划");
        ui.key(cpui::Key::Escape);
        ui.frame();
        ui.frame();
        ui.click(Role::Button, "继续编辑");
        ui.frame();
        ui.click(Role::TextInput, "文档标题");
        ui.type_text("开篇悬念");
        ui.click(Role::Button, "保存文档");
        ui.frame();
        assert!(ui.find(Role::Button, "潮汐表").is_none());
        ui.click(Role::Button, "开篇悬念");
        ui.frame();
        // A later edit must not silently change the evidence behind the plan.
        ui.app
            .request(json!({"op":"save_material","id":1,"revision":1,
            "kind":"调研资料","title":"潮汐表修订版","body":"新版结论"}))?;
        ui.click(Role::Button, "查看来源");
        ui.frame();
        assert!(ui.find(Role::MultilineTextInput, "来源正文").is_some());
        assert!(ui.find(Role::Label, "调研资料 · 潮汐表").is_some());
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("planning");
        }
        let research = ui
            .app
            .request(json!({"op":"material","id":1,"version":1}))?;
        assert_eq!(research["kind"], "调研资料");
        assert!(s(&research["body"]).contains("港务年鉴"));
        assert!(s(&research["body"]).contains("出处"));
        let plan = ui.app.request(json!({"op":"material","id":2}))?;
        assert_eq!(plan["kind"], "创作策划");
        assert_eq!(plan["shared"], false);
        assert!(!s(&plan["body"]).contains("港务年鉴"));
        assert!(!s(&plan["body"]).contains("潮汐表"));
        ui.click(Role::Button, "新建调研");
        ui.frame();
        assert_eq!(ui.app.panel, RESEARCH);
        ui.click(Role::Button, "查看来源");
        ui.frame();
        assert!(ui.find(Role::Label, "创作策划 · 开篇悬念").is_some());
        Ok(())
    }
    #[test]
    fn workspace_is_accessible_at_minimum_size() -> Result<()> {
        let (dir, mut ui) = editor()?;
        ui.resize(1050, 680);
        ui.click(Role::Button, "工作区");
        ui.frame();
        assert_eq!(ui.app.panel, "工作区");
        assert!(ui.find(Role::Button, "选择其他文件夹").is_some());
        assert!(ui.find(Role::Button, "导出快照到当前工作区").is_some());
        ui.app.form.workspace = Some(dir.path().join("示例"));
        ui.frame();
        assert!(ui.find(Role::Button, "绑定并允许 Agent 使用").is_some());
        ui.key(cpui::Key::Escape);
        ui.frame();
        ui.click(Role::Button, "我的书库");
        ui.frame();
        ui.click(Role::Button, "新建作品");
        ui.frame();
        assert!(ui.find(Role::Button, "选择工作区").is_some());
        Ok(())
    }
    #[test]
    fn unavailable_workspace_blocks_both_terminal_logins() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.click(Role::Button, "本地 Agent");
        ui.app.form.clients = local::CLIENTS
            .iter()
            .map(|(id, label)| (id.to_string(), label.to_string()))
            .collect();
        ui.app.form.reviewer = "codebuddy".into();
        ui.app.form.writer = "gemini".into();
        ui.frame();
        let logins = ["登录 WorkBuddy Code", "登录 Gemini CLI"];
        for name in logins {
            assert!(ui.find(Role::Button, name).is_some(), "{name}");
        }
        // A second window may have changed the binding after the panel opened.
        ui.app.state["workspace"]["path"] = json!("stale");
        for name in logins {
            ui.click(Role::Button, name);
            ui.frame();
            assert!(
                ui.app.error.contains("工作区已变化"),
                "{name} {}",
                ui.app.error
            );
            ui.app.error.clear();
        }
        ui.app.state["workspace"]["error"] = json!("目录已移走");
        ui.frame();
        for name in logins {
            assert!(
                ui.find(Role::Button, name).is_none(),
                "{name} 仍可在工作区失效时启动"
            );
        }
        Ok(())
    }
    #[test]
    fn tencent_authorization_survives_closing_the_workspace_panel() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        let (sender, requests) = mpsc::channel();
        ui.app.remote = sender;
        ui.resize(1050, 680);
        let pending = json!({"name":"tx","id":"original"});
        for pass in 0..2 {
            ui.click(Role::Button, "工作区");
            ui.frame();
            ui.click(Role::Button, "设置云端文件夹");
            ui.frame();
            assert_eq!(requests.try_recv()?["action"], "services");
            ui.app.busy = false;
            if pass == 0 {
                ui.app.cloud_reply(json!({"services":[]}))?;
                ui.frame();
                ui.click(Role::Button, "打开浏览器授权");
                ui.frame();
                assert_eq!(requests.try_recv()?["config"]["operation"], "tencent-start");
                ui.app.busy = false;
                ui.app.cloud_reply(json!({"authorization":pending}))?;
                ui.frame();
                ui.click(Role::Button, "关闭面板");
                ui.frame();
            } else {
                ui.app.cloud_reply(json!({"services":[{"name":"other","provider":"notion"}],"pendingTencent":pending}))?;
                ui.frame();
                let poll = requests.try_recv()?;
                assert_eq!(poll["config"]["operation"], "tencent-poll");
                ui.app.busy = false;
                ui.app.cloud_reply(json!({"waiting":true}))?;
                ui.frame();
                assert!(ui.find(Role::Button, "已授权，保存服务").is_some());
                ui.click(Role::Button, "重新打开同一授权页");
                let reopen = requests.try_recv()?;
                assert_eq!(reopen["config"]["attemptId"], "original");
                assert_eq!(reopen["config"]["operation"], "tencent-start");
                ui.app.busy = false;
                ui.app.cloud_reply(json!({"authorization":pending}))?;
                ui.frame();
                ui.click(Role::Button, "使用个人 Token");
                ui.frame();
                assert!(ui.find(Role::Button, "打开腾讯文档 Token 管理页").is_some());
                ui.click(Role::Button, "返回授权");
                ui.frame();
                ui.click(Role::Button, "已授权，保存服务");
                let req = requests.try_recv()?;
                assert_eq!(req["config"]["operation"], "tencent-finish");
                assert_eq!(req["config"]["attemptId"], "original");
                assert_eq!(req["config"]["name"], "tx");
                ui.app.busy = false;
                ui.app.cloud_reply(json!({"services":[{"name":"other","provider":"notion"},{"name":"tx","provider":"tencent"}]}))?;
                ui.frame();
                assert_eq!(requests.try_recv()?["action"], "list-folders");
                ui.app.busy = false;
                ui.app.cloud_reply(json!({"folders":[]}))?;
                ui.frame();
                assert!(ui.find(Role::Button, "从腾讯文档首页选择").is_some());
            }
        }
        Ok(())
    }

    #[test]
    fn authorized_tencent_opens_folder_list_without_a_second_save() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        let (tx, rx) = mpsc::channel();
        ui.app.remote = tx;
        ui.app.show("云文档")?;
        rx.try_recv()?;
        ui.app.busy = false;
        ui.app
            .cloud_reply(json!({"services":[],"pendingTencent":{"name":"tx","id":"abc"}}))?;
        ui.frame();
        let poll = rx.try_recv()?;
        assert_eq!(poll["config"]["operation"], "tencent-poll");
        assert_eq!(poll["config"]["attemptId"], "abc");
        ui.app.busy = false;
        ui.app.cloud_reply(json!({"waiting":true}))?;
        ui.frame();
        assert!(rx.try_recv().is_err());
        assert!(ui.find(Role::Button, "取消授权").is_some());
        ui.app
            .cloud(json!({"action":"config","config":poll["config"]}))?;
        rx.try_recv()?;
        ui.app.busy = false;
        ui.app
            .cloud_reply(json!({"services":[{"name":"tx","provider":"tencent"}]}))?;
        let list = rx.try_recv()?;
        assert_eq!(list["action"], "list-folders");
        assert_eq!(list["server"], "tx");
        assert_eq!(list["book"], 1);
        ui.app.busy = false;
        ui.app
            .cloud_reply(json!({"folders":[{"id":"F1","title":"小说作品"}]}))?;
        ui.frame();
        assert!(ui.find(Role::Button, "验证并绑定").is_some());
        assert!(rx.try_recv().is_err());
        ui.click(Role::Button, "小说作品   ·   F1");
        ui.frame();
        assert!(rx.try_recv().is_err());
        ui.click(Role::Button, "验证并绑定");
        let bind = rx.try_recv()?;
        assert_eq!(bind["folderId"], "F1");
        assert_eq!(bind["action"], "bind-folder");
        Ok(())
    }

    #[test]
    fn workspace_cloud_folder_gates_sync() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        let (sender, requests) = mpsc::channel();
        ui.app.remote = sender;
        ui.resize(1050, 680);
        ui.click(Role::Button, "工作区");
        ui.frame();
        ui.click(Role::Button, "设置云端文件夹");
        ui.frame();
        assert_eq!(requests.try_recv()?["action"], "services");
        let services = json!({"services":[{"name":"tx","provider":"tencent"}]});
        ui.app.busy = false;
        ui.app.cloud_reply(services.clone())?;
        assert_eq!(requests.try_recv()?["action"], "list-folders");
        ui.app.busy = false;
        ui.app.cloud_reply(json!({"folders":[]}))?;
        ui.frame();
        assert!(ui.find(Role::Button, "对照本地与云端").is_none());
        ui.click(Role::Button, "从腾讯文档首页选择");
        assert_eq!(requests.try_recv()?["action"], "list-folders");
        ui.app.busy = false;
        ui.app
            .cloud_reply(json!({"folders":[{"title":"项目","id":"F1"}]}))?;
        ui.frame();
        ui.click(Role::Button, "项目   ·   F1");
        ui.frame();
        ui.click(Role::Button, "验证并绑定");
        let bind = requests.try_recv()?;
        assert_eq!(bind["folderId"], "F1");
        assert_eq!(bind["book"], 1);
        ui.app.busy = false;
        ui.app.state["cloudFolder"] = json!({"server":"tx","provider":"tencent","title":"项目","id":"F1","binding":"instance"});
        ui.app.cloud(json!({"action":"services"}))?;
        requests.try_recv()?;
        ui.app.busy = false;
        ui.app.cloud_reply(services)?;
        ui.frame();
        assert!(ui.find(Role::Button, "查看项目文档").is_some());
        ui.click(Role::Button, "解除文件夹绑定");
        ui.frame();
        ui.click(Role::Button, "确认解除绑定");
        let remove = requests.try_recv()?;
        assert_eq!(remove["action"], "unbind-folder");
        assert_eq!(remove["binding"], "instance");
        Ok(())
    }
    #[test]
    fn sheets_can_be_dismissed() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        for name in [
            "本地 Agent",
            PLANNING,
            RESEARCH,
            "故事设定",
            "版本记录",
            "我的书库",
            "投稿",
            "新章",
        ] {
            ui.click(Role::Button, name);
            ui.frame();
            assert!(!ui.app.panel.is_empty());
            ui.key(cpui::Key::Escape);
            ui.frame();
            assert_eq!(ui.app.panel, "", "{name}");
        }
        Ok(())
    }
    #[test]
    fn locate_ime_undo_redo_save() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("workbench");
        }
        let initial = ui.app.edit.body.clone();
        ui.click(Role::Button, "定位原文");
        ui.frame();
        ui.compose("san");
        assert_eq!(ui.app.edit.body, initial);
        ui.type_text("三点十七分");
        let edited = initial.replace("四点十七分", "三点十七分");
        assert_eq!(ui.app.edit.body, edited);
        ui.shortcut(Shortcut::command('s'));
        assert_eq!(ui.app.state["draft"]["body"], edited);
        ui.shortcut(Shortcut::command('z'));
        assert_eq!(ui.app.edit.body, initial);
        ui.shortcut(Shortcut::command('z').shift());
        assert_eq!(ui.app.edit.body, edited);
        ui.click(Role::Button, "专注写作");
        ui.frame();
        assert!(ui.app.focus);
        ui.click(Role::Button, "退出专注");
        ui.frame();
        assert!(!ui.app.focus);
        Ok(())
    }
}
