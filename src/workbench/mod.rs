mod agents;
#[cfg(unix)]
mod chapter_task;
mod dispatch;
mod draft_diff;
mod editor;
mod ide;
mod materials;
mod models;
mod panels;
mod preparation;
mod recycle;
mod services;
mod session;
use session::*;
mod tasks;
mod workspace;
use crate::jobs;
use anyhow::{Context, Result, ensure};
use cpui::{App, Bitmap, Color, FileDialog, IconName as I, Shortcut, Ui, Window};
use forge_studio::{cloud, connect, desktop, local};
use novel_domain::{PLANNING, RESEARCH};
use serde_json::{Value, json};
use services::Documents;
#[cfg(test)]
use std::sync::atomic::Ordering;
use std::{
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tasks::RunningTask;

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn num(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
#[cfg(all(test, unix))]
fn blocked(v: &Value) -> bool {
    blocked_records(list(v))
}
fn blocked_records(records: &[Value]) -> bool {
    records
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
pub(super) const MCP_ROLES: [(&str, &str, &str); 5] = [
    ("reader", "读者", "只读 · 查阅书稿和资料"),
    ("writer", "主笔", "提交候选稿"),
    ("reviewer", "校验员", "预检与复核报告"),
    ("planner", "策划", "直接修改大纲和共享资料"),
    ("publisher", "投稿助手", "仅读取已定稿投稿包"),
];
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
    discard: bool,
    agent: agents::AgentForm,
    name: String,
    plan: String,
    lore: String,
    paths: Vec<PathBuf>,
    workspace: Option<PathBuf>,
    version: usize,
    preview: Value,
    diff: draft_diff::Preview,
    desk: Option<dispatch::Desk>,
    role: String,
    client: String,
    status: String,
    mcp_path: String,
    mcp_name: String,
    mcp_roles: [bool; 5],
    mcp_status: Value,
    mcp_results: Value,
    mcp_verify: Value,
    mcp_seq: u64,
    mcp_busy_seq: u64,
    mcp_remove: bool,
    return_panel: Option<Panel>,
    ide: ide::Setup,
    #[cfg(unix)]
    chapter_task: chapter_task::Session,
}
enum Event {
    Progress(Value),
    Client(Result<Value>),
    Mcp {
        seq: u64,
        op: &'static str,
        reply: Value,
    },
    Cloud(Result<Value>),
    MaterialSearch(Result<materials::Hits>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Library,
    Materials,
    Planning,
    Research,
    Settings,
    Versions,
    Cloud,
    CodeBuddyIde,
    LocalAgent,
    Dispatch,
    Mcp,
    ApiManager,
    NewBook,
    NewChapter,
    ImportBook,
    DeleteBook,
    DeleteChapter,
    EditConflict,
    CandidatePreview,
    Publish,
    Workspace,
    ChapterTask,
    Trash,
}

impl Panel {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Library => "我的书库",
            Self::Materials => "作品资料",
            Self::Planning => PLANNING,
            Self::Research => RESEARCH,
            Self::Settings => "故事设定",
            Self::Versions => "版本记录",
            Self::Cloud => "云文档",
            Self::CodeBuddyIde => "单章临时授权",
            Self::LocalAgent => "分步任务",
            Self::Dispatch => "调度台",
            Self::Mcp => "外部协作",
            Self::ApiManager => "Agent 管理",
            Self::NewBook => "新建作品",
            Self::NewChapter => "新建章节",
            Self::ImportBook => "导入书稿",
            Self::DeleteBook => "删除作品",
            Self::DeleteChapter => "删除章节",
            Self::EditConflict => "编辑冲突",
            Self::CandidatePreview => "候选稿预览",
            Self::Publish => "投稿",
            Self::Workspace => "工作区",
            Self::ChapterTask => "简易 CLI",
            Self::Trash => "回收站",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::ChapterTask => "自动创作 · 简易 CLI",
            Self::CodeBuddyIde => "外部协作 · 单章临时授权",
            Self::LocalAgent => "自动创作 · 分步任务",
            Self::Dispatch => "自动创作 · 调度台",
            Self::Mcp => "外部协作 · 按作品 MCP",
            Self::ApiManager => "Agent 管理",
            _ => self.label(),
        }
    }
    fn wide(self) -> bool {
        matches!(
            self,
            Self::Cloud
                | Self::CodeBuddyIde
                | Self::ChapterTask
                | Self::LocalAgent
                | Self::Mcp
                | Self::Materials
                | Self::Planning
                | Self::Research
                | Self::Dispatch
                | Self::ApiManager
        )
    }
}
pub struct Studio {
    root: PathBuf,
    registry: forge_studio::api::Registry,
    state: Value,
    lists: BookLists,
    session: EditorSession,
    left: f32,
    right: f32,
    font: u32,
    cover: Bitmap,
    pub(super) logo: Bitmap,
    panel: Option<Panel>,
    form: Form,
    docs: Documents,
    materials: materials::Library,
    error: String,
    notice: String,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    remote: mpsc::Sender<Value>,
    worker: Option<RunningTask>,
    next_mcp_seq: u64,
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
            lists: BookLists::default(),
            session: EditorSession {
                reveal_chapter: true,
                expanded: true,
                ..Default::default()
            },
            left: 245.,
            right: 324.,
            font: 18,
            cover: Bitmap::from_png(include_bytes!("../../assets/cover.png")).unwrap(),
            logo: Bitmap::from_png(include_bytes!("../../assets/icon.png")).unwrap(),
            panel: None,
            form: Form::default(),
            docs: Documents::default(),
            materials: Default::default(),
            error: String::new(),
            notice: String::new(),
            tx,
            rx,
            remote,
            worker: None,
            next_mcp_seq: 0,
            busy: false,
            last_poll: Instant::now(),
        };
        app.receive(state)?;
        Ok(app)
    }
    fn snapshot(&self) -> Result<Snapshot<'_>> {
        Snapshot::with_lists(&self.state, Some(&self.lists))
    }
    fn scope(&self) -> Result<Scope> {
        Ok(self.snapshot()?.require_book()?.scope)
    }
    fn is_empty(&self) -> bool {
        matches!(self.state.get("book"), None | Some(Value::Null))
    }
    fn receive(&mut self, state: Value) -> Result<()> {
        let lists = BookLists::read(&state)?;
        let snapshot = Snapshot::with_lists(&state, Some(&lists))?;
        let empty = snapshot.book.is_none();
        if empty {
            self.session.tabs.clear();
            self.session.clear_editor();
            self.lists = lists;
            self.state = state;
            return Ok(());
        }
        let book = snapshot.require_book()?;
        let scope = book.scope;
        let (book_changed, changed, draft_changed) = if self.state.is_null() {
            (true, true, true)
        } else {
            let old = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let previous = old.book.as_ref();
            let old_book = previous.map(|b| b.scope.book);
            let old_chapter = previous.map(|b| b.scope.chapter);
            let book_changed = old_book != Some(scope.book);
            let changed = book_changed || old_chapter != Some(scope.chapter);
            let draft_changed = previous.is_none_or(|b| b.draft != book.draft);
            (book_changed, changed, draft_changed)
        };
        if book_changed {
            self.session.tabs.clear();
            self.session.filter.clear();
        }
        if changed {
            self.session.reveal_chapter = true;
            self.session.proposals = !book.candidates.is_empty();
        }
        self.session
            .tabs
            .retain(|tab| *tab <= book.toc.len() as u64);
        if !self.session.tabs.contains(&scope.chapter) {
            self.session.tabs.push(scope.chapter);
        }
        if changed || draft_changed || self.session.dirty.is_some() {
            self.session.load_draft(&book.draft);
        }
        self.lists = lists;
        self.state = state;
        Ok(())
    }
    fn scoped(&self, a: Value) -> Result<Value> {
        let snapshot = self.snapshot()?;
        if let Some(book) = snapshot.book.as_ref() {
            return book.scope.fill(a);
        }
        ensure!(a.is_object(), "书稿请求必须是 JSON 对象");
        let mut a = a;
        for key in ["book", "chapter", "epoch"] {
            let missing = match a.get(key) {
                None => true,
                Some(value) => value.is_null(),
            };
            if missing {
                a[key] = Value::Null;
            }
        }
        Ok(a)
    }
    fn request(&self, a: Value) -> Result<Value> {
        desktop::handle(&self.root, &self.scoped(a)?)
    }
    fn change(&mut self, a: Value) -> Result<()> {
        let state = self.request(a)?;
        self.receive(state)?;
        self.panel = None;
        Ok(())
    }
    fn save(&mut self) -> Result<()> {
        if self.session.dirty.is_none() {
            return Ok(());
        }
        let e = &self.session;
        let r =
            self.request(json!({"op":"save","title":e.title,"body":e.body,"outline":e.outline}));
        match r {
            Ok(v) => {
                let lists = match BookLists::read(&v).and_then(|lists| {
                    Snapshot::with_lists(&v, Some(&lists))?.require_book()?;
                    Ok(lists)
                }) {
                    Ok(lists) => lists,
                    Err(error) => {
                        self.session.failed = true;
                        return Err(error);
                    }
                };
                self.lists = lists;
                self.state = v;
                self.session.dirty = None;
                self.session.failed = false;
                Ok(())
            }
            Err(err) => {
                self.session.failed = true;
                if err.to_string().contains("书稿已变化") {
                    self.panel = Some(Panel::EditConflict);
                }
                Err(err)
            }
        }
    }
    fn select_chapter(&mut self, n: u64) -> Result<()> {
        self.save()?;
        self.change(json!({"op":"load","chapter":n}))
    }
    fn show(&mut self, panel: Panel) -> Result<()> {
        self.save()?;
        self.form = Form::default();
        self.error.clear();
        self.panel = Some(panel);
        match panel {
            Panel::Trash => {
                self.form.preview = self.request(json!({"op":"trash_list"}))?;
            }
            Panel::Materials | Panel::Planning | Panel::Research => {
                self.materials = materials::Library::for_panel(panel)
            }
            Panel::Settings => {
                let (name, plan, lore) = {
                    let snapshot = self.snapshot()?;
                    let book = snapshot.require_book()?;
                    (
                        book.name.to_owned(),
                        book.plan.to_owned(),
                        book.lore.to_owned(),
                    )
                };
                self.form.name = name;
                self.form.plan = plan;
                self.form.lore = lore;
            }
            Panel::Versions => {
                let i = {
                    let snapshot = self.snapshot()?;
                    snapshot
                        .require_book()?
                        .versions
                        .len()
                        .checked_sub(1)
                        .context("暂无历史版本")?
                };
                self.preview(i)?;
            }
            Panel::Cloud => {
                self.docs = Documents::new();
                self.cloud(json!({"action":"services"}))?;
            }
            #[cfg(unix)]
            Panel::CodeBuddyIde => {
                self.form.client = "codebuddy-ide".into();
                self.form.ide.active = true;
                self.client("status");
            }
            Panel::LocalAgent | Panel::Dispatch | Panel::Mcp | Panel::ApiManager => {
                self.init_agent_panel(panel)?;
                if panel == Panel::Dispatch {
                    let book = self.scope()?.book;
                    let desk = dispatch::Desk::load(&self.root, book, &self.form.agent)?;
                    self.form.desk = Some(desk);
                }
            }
            _ => (),
        }
        Ok(())
    }
    fn tick(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Event::Progress(v) => self.task_progress(v)?,
                Event::Client(r) => {
                    if self.panel == Some(Panel::Mcp) && self.form.ide.page == ide::Page::Manual {
                        continue;
                    }
                    self.busy = false;
                    let reply = r?;
                    if self.form.ide.active {
                        self.form.ide.pair = reply;
                        continue;
                    }
                    self.form.status = s(&reply["status"]).into();
                    self.form.mcp_path = s(&reply["path"]).into();
                    self.form.mcp_name = s(&reply["name"]).into();
                }
                Event::Mcp { seq, op, reply } => {
                    if seq == self.form.mcp_seq {
                        self.form.mcp_seq = 0;
                        if self.form.mcp_busy_seq == seq {
                            self.busy = false;
                            self.form.mcp_busy_seq = 0;
                        }
                        self.mcp_reply(op, reply);
                    }
                }
                Event::MaterialSearch(r) => {
                    self.busy = false;
                    self.materials.complete_search(r?);
                }
                Event::Cloud(r) => {
                    self.busy = false;
                    self.cloud_reply(r?)?;
                }
            }
        }
        if self.is_empty() {
            if self.panel.is_none() && self.last_poll.elapsed() >= Duration::from_secs(3) {
                self.last_poll = Instant::now();
                self.change(json!({"op":"load"}))?;
            }
            return Ok(());
        }
        if self.panel.is_none() {
            if ui.shortcut_pressed(Shortcut::command('s')) {
                self.save()?;
                self.notice = "已保存到本地".into();
            }
            if self
                .session
                .dirty
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(1600))
                && !self.session.failed
            {
                self.save()?;
            }
            if self.last_poll.elapsed() >= Duration::from_secs(3) && self.session.dirty.is_none() {
                self.last_poll = Instant::now();
                let poll = self.request(json!({"op":"poll"}))?;
                let changed = {
                    let snapshot = self.snapshot()?;
                    let book = snapshot.require_book()?;
                    poll.get("serial").and_then(Value::as_u64) != Some(book.serial)
                        || poll.get("workspace") != self.state.get("workspace")
                };
                if changed {
                    let old = {
                        let snapshot = self.snapshot()?;
                        snapshot.require_book()?.candidates.len()
                    };
                    self.change(json!({"op":"load"}))?;
                    let now = {
                        let snapshot = self.snapshot()?;
                        snapshot.require_book()?.candidates.len()
                    };
                    if now > old {
                        self.session.proposals = true;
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
                if self.is_empty() {
                    let r = self.welcome(ui);
                    self.handle(r);
                    return;
                }
                if !self.session.focus {
                    let r = self.toolbar(ui);
                    self.handle(r);
                    ui.separator();
                }
                if self.session.focus {
                    let r = self.editor(ui);
                    self.handle(r);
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
                                .first(|ui| {
                                    let r = self.editor(ui);
                                    self.handle(r);
                                })
                                .second(|ui| self.reports(ui));
                        });
                    (self.left, self.right) = (l, r);
                }
            });
        if let Some(panel) = self.panel {
            if !ui.is_dialog_open("panel") {
                ui.open_dialog("panel");
            }
            ui.sheet("panel")
                .title(panel.title())
                .size(if panel.wide() { 720 } else { 600 })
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
                    ui.key(panel.label(), |ui| {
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
        if self.panel.is_none() {
            #[cfg(unix)]
            {
                self.form.chapter_task.task = None;
            }
            if ui.is_dialog_open("panel") {
                ui.close_dialog("panel");
            }
            self.docs = Documents::default();
            self.form.agent.api = agents::ApiEditor::default();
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
            } else if self.session.dirty.is_some() {
                400
            } else {
                3000
            },
        ));
    }
    fn close_requested(&mut self, _: Window) -> bool {
        if self.guard_close() {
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
    #[cfg(unix)]
    mod ide_tests;
    #[test]
    fn invalid_snapshot_keeps_active_session_and_cached_lists() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        let mut invalid = ui.app.state.clone();
        invalid["epoch"] = Value::Null;
        let before = ui.app.lists.toc.clone();
        let draft = ui.app.session.body.clone();
        assert!(
            ui.app
                .receive(invalid)
                .unwrap_err()
                .to_string()
                .contains("epoch")
        );
        let view = ui.app.snapshot()?;
        assert!(std::sync::Arc::ptr_eq(&before, &view.require_book()?.toc));
        assert_eq!(ui.app.session.body, draft);
        Ok(())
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
        assert!(ui.app.session.tabs.is_empty());
        assert!(ui.find(Role::Button, "自动创作").is_none());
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
        assert_eq!(ui.app.session.tabs, [1]);
        assert_eq!(ui.app.state["draft"]["body"], "");
        assert!(ui.find(Role::Button, "自动创作").is_some());
        Ok(())
    }
    #[test]
    fn quick_copy_uses_current_editor_fields() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.resize(1050, 680);
        ui.app.select_chapter(1)?;
        ui.frame();
        let title = ui.app.session.title.clone();
        let body = ui.app.session.body.clone();
        assert_eq!(ui.click(Role::Button, "复制标题").clipboard, Some(title));
        assert_eq!(ui.click(Role::Button, "复制正文").clipboard, Some(body));
        assert_eq!(ui.app.state["signed"], true);
        ui.app.select_chapter(5)?;
        ui.app.session.title = "风起时".into();
        ui.app.session.body = "　　第一段。\n\n第二段。🌙\n".into();
        ui.app.session.dirty = Some(Instant::now());
        ui.app.session.focus = true;
        ui.frame();
        assert_eq!(ui.click(Role::Button, "复制标题").clipboard.as_deref(), Some("风起时"));
        assert_eq!(ui.click(Role::Button, "复制正文").clipboard.as_deref(), Some("　　第一段。\n\n第二段。🌙\n"));
        ui.app.session.body = "　\n".into();
        ui.frame();
        assert!(ui.find(Role::Button, "复制正文").unwrap().node.is_disabled());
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
        assert_eq!(ui.app.session.tabs.len(), 5);
        ui.click(Role::Button, "定位原文");
        ui.frame();
        let long = "晚霞散去，桥上的灯一盏盏亮起来。\n".repeat(6000);
        let start = Instant::now();
        ui.type_text(&long);
        ui.frame();
        eprintln!("CPUI paste + frame {:?}", start.elapsed());
        assert!(ui.app.session.body.contains(&long));
        let start = Instant::now();
        ui.type_text("远处传来汽笛声。");
        eprintln!("CPUI edit {:?}", start.elapsed());
        assert!(ui.app.session.body.contains("远处传来汽笛声。"));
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
        for action in [
            "自动创作",
            "调度台",
            "任务中心",
            "查看成果",
            "应用建议并检查分工",
        ] {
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
        ui.click(Role::Button, "自动创作");
        ui.frame();
        ui.click(Role::Button, "调度台");
        ui.frame();
        let desk = ui.app.form.desk.as_mut().unwrap();
        desk.team.get_mut("writer").unwrap().model = "尚未保存的分工".into();
        assert!(desk.dirty());
        ui.click(Role::Button, "任务中心");
        ui.frame();
        ui.click(Role::Button, "查看成果");
        ui.frame();
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("dispatch-history");
        }
        ui.click(Role::Button, "转为个人文档草稿");
        ui.frame();
        assert_eq!(ui.app.panel, Some(Panel::Research));
        assert!(ui.app.unsaved_material());
        assert_eq!(ui.app.state["materials"], json!([]));
        ui.click(Role::Button, "关闭面板");
        ui.frame();
        ui.click(Role::Button, "放弃修改");
        ui.frame();
        assert_eq!(ui.app.panel, Some(Panel::Dispatch));
        assert_eq!(
            ui.app.form.desk.as_ref().unwrap().team["writer"].model,
            "尚未保存的分工"
        );
        ui.click(Role::Button, "转为个人文档草稿");
        ui.frame();
        ui.click(Role::Button, "保存文档");
        ui.frame();
        assert_eq!(ui.app.panel, Some(Panel::Dispatch));
        assert_eq!(
            ui.app.form.desk.as_ref().unwrap().team["writer"].model,
            "尚未保存的分工"
        );
        assert!(ui.app.guard_close());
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
        ui.click(Role::Button, "自动创作");
        ui.frame();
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
        ui.click(Role::Button, "打开 Agent 管理");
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
        ui.click(Role::Button, "自动创作");
        #[cfg(unix)]
        {
            ui.frame();
            ui.click(Role::Button, "分步任务");
            ui.frame();
        }
        ui.app.form.agent.clients = local::CLIENTS
            .iter()
            .map(|(key, label)| (key.to_string(), label.to_string()))
            .collect();
        ui.app.form.agent.writer = "codex".into();
        ui.app.form.agent.writer_model = "writer".into();
        ui.frame();
        ui.click(Role::Button, "DSH · 桌面账号");
        ui.frame();
        assert_eq!(ui.app.form.agent.review_model, local::DSH_ACCOUNT_MODEL);
        assert_eq!(ui.app.form.agent.reviewer, "dsh");
        ui.click(Role::Button, "DSH · API Key");
        ui.frame();
        assert_eq!(ui.app.form.agent.review_model, "deepseek-flash");
        ui.click(Role::Button, "Gemini · Flash");
        ui.frame();
        assert_eq!(ui.app.form.agent.reviewer, "gemini");
        assert_eq!(ui.app.form.agent.review_model, "flash");
        assert!(ui.find(Role::Button, "登录 Gemini CLI").is_some());
        ui.click(Role::Button, "WorkBuddy · 默认");
        ui.frame();
        assert!(ui.app.form.agent.review_model.is_empty());
        assert_eq!(ui.app.form.agent.writer_model, "writer");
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
        ui.app.form.agent.review_model = "--invalid".into();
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
        ui.click(Role::Button, "自动创作");
        #[cfg(unix)]
        {
            ui.frame();
            ui.click(Role::Button, "分步任务");
            ui.frame();
        }
        ui.app.form.agent.clients = vec![("codebuddy".into(), "WorkBuddy Code".into())];
        ui.app.form.agent.reviewer = "codebuddy".into();
        ui.app.form.agent.writer = "codebuddy".into();
        ui.app.form.agent.writer_model = "writer".into();
        ui.app.form.agent.review_model = "fast-model".into();
        ui.frame();
        assert_eq!(
            ui.all(Role::Button)
                .iter()
                .filter(|b| b.name() == Some("选模型"))
                .count(),
            2
        );
        ui.app.form.agent.picker = Some(models::Picker::fixture("reviewer"));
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
        assert_eq!(ui.app.form.agent.review_model, "hy4flash-free");
        assert_eq!(ui.app.form.agent.writer_model, "writer");
        assert!(ui.app.worker.is_none());
        ui.app.show(Panel::Dispatch)?;
        ui.app.form.agent.picker = Some(models::Picker::fixture("researcher"));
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
        assert_eq!(ui.app.panel, Some(Panel::Planning));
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
        assert_eq!(ui.app.panel, Some(Panel::Research));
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
        assert_eq!(ui.app.panel, Some(Panel::Workspace));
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
        ui.click(Role::Button, "自动创作");
        #[cfg(unix)]
        {
            ui.frame();
            ui.click(Role::Button, "分步任务");
            ui.frame();
        }
        ui.app.form.agent.clients = local::CLIENTS
            .iter()
            .map(|(id, label)| (id.to_string(), label.to_string()))
            .collect();
        ui.app.form.agent.reviewer = "codebuddy".into();
        ui.app.form.agent.writer = "gemini".into();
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
        ui.app.show(Panel::Cloud)?;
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
    fn library_and_research_share_link_actions() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.app.change(
            json!({"op":"save_material","title":"潮汐表","kind":RESEARCH,"body":"海港记录"}),
        )?;
        ui.app.show(Panel::Materials)?;
        ui.frame();
        ui.frame();
        ui.click(Role::Button, "潮汐表");
        ui.frame();
        ui.click(Role::Button, "据此策划");
        ui.frame();
        assert_eq!(ui.app.panel, Some(Panel::Planning));
        assert!(ui.app.unsaved_material());
        Ok(())
    }
    #[test]
    fn agent_role_edits_require_confirmation() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        ui.app.show(Panel::LocalAgent)?;
        ui.app.form.agent.writer_model = "临时选择".into();
        ui.app.close_sheet();
        assert!(ui.app.form.discard);
        assert_eq!(ui.app.panel, Some(Panel::LocalAgent));
        ui.app.form.agent.remember_roles();
        ui.app.close_sheet();
        assert!(ui.app.panel.is_none());
        Ok(())
    }
    #[test]
    fn empty_library_drains_task_completion_after_external_delete() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        let chapter = ui.app.scope()?.chapter;
        ui.app.worker = Some(RunningTask {
            book: 1,
            chapter,
            kind: "flow".into(),
            progress: "运行中".into(),
            cancel: Default::default(),
        });
        ui.app
            .request(json!({"op":"delete_book","serial":ui.app.state["serial"]}))?;
        ui.app.last_poll = Instant::now() - Duration::from_secs(5);
        ui.frame();
        assert!(ui.app.is_empty());
        ui.app
            .tx
            .send(Event::Progress(json!({"done":false,"line":"正在停止"})))
            .unwrap();
        ui.app
            .tx
            .send(Event::Progress(
                json!({"done":true,"success":false,"task":"flow","book":1,"line":"已停止"}),
            ))
            .unwrap();
        ui.frame();
        assert!(ui.app.worker.is_none());
        assert!(ui.app.is_empty());
        Ok(())
    }
    #[test]
    fn task_controls_follow_owner_and_settings_guard_escape() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        let chapter = num(&ui.app.state["chapter"]);
        let cancel = jobs::Cancel::default();
        ui.app.worker = Some(RunningTask {
            book: 1,
            chapter,
            kind: "flow".into(),
            progress: "工作中".into(),
            cancel: cancel.clone(),
        });
        ui.frame();
        assert!(ui.find(Role::Button, "停止任务").is_some());
        ui.app
            .change(json!({"op":"create","name":"另一本书","lore":""}))?;
        ui.frame();
        assert!(ui.find(Role::Button, "停止任务").is_none());
        ui.app.show(Panel::Dispatch)?;
        ui.frame();
        assert!(ui.find(Role::Button, "停止任务").is_none());
        ui.app.close_sheet();
        ui.app
            .change(json!({"op":"load","book":1,"chapter":chapter}))?;
        ui.frame();
        ui.click(Role::Button, "停止任务");
        assert!(cancel.load(Ordering::Relaxed));
        ui.app.select_chapter(if chapter == 1 { 2 } else { 1 })?;
        ui.frame();
        assert!(ui.find(Role::Button, "停止任务").is_none());
        ui.app
            .tx
            .send(Event::Progress(
                json!({"task":"flow","book":1,"done":true,"success":true,"line":"完成"}),
            ))
            .unwrap();
        ui.frame();
        assert!(ui.app.worker.is_none());
        ui.app.show(Panel::Settings)?;
        ui.app.form.plan = "未保存的情节".into();
        ui.frame();
        ui.key(cpui::Key::Escape);
        ui.frame();
        ui.frame();
        ui.click(Role::Button, "继续编辑");
        ui.frame();
        assert_eq!(ui.app.form.plan, "未保存的情节");
        ui.click(Role::Button, "关闭面板");
        ui.frame();
        ui.click(Role::Button, "放弃修改");
        ui.frame();
        assert!(ui.app.panel.is_none());
        Ok(())
    }
    #[test]
    fn sheets_can_be_dismissed() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        for (panel, name) in [
            #[cfg(unix)]
            (Panel::ChapterTask, "自动创作"),
            #[cfg(not(unix))]
            (Panel::LocalAgent, "自动创作"),
            (Panel::Planning, PLANNING),
            (Panel::Research, RESEARCH),
            (Panel::Settings, "故事设定"),
            (Panel::Versions, "版本记录"),
            (Panel::Library, "我的书库"),
            (Panel::Publish, "投稿"),
            (Panel::NewChapter, "新章"),
        ] {
            ui.click(Role::Button, name);
            ui.frame();
            assert_eq!(ui.app.panel, Some(panel));
            ui.key(cpui::Key::Escape);
            ui.frame();
            assert!(ui.app.panel.is_none(), "{name}");
        }
        Ok(())
    }
    #[test]
    fn locate_ime_undo_redo_save() -> Result<()> {
        let (_dir, mut ui) = editor()?;
        if std::env::var_os("CPUI_UPDATE_SNAPSHOTS").is_some() {
            ui.assert_snapshot("workbench");
        }
        let initial = ui.app.session.body.clone();
        ui.click(Role::Button, "定位原文");
        ui.frame();
        ui.compose("san");
        assert_eq!(ui.app.session.body, initial);
        ui.type_text("三点十七分");
        let edited = initial.replace("四点十七分", "三点十七分");
        assert_eq!(ui.app.session.body, edited);
        ui.shortcut(Shortcut::command('s'));
        assert_eq!(ui.app.state["draft"]["body"], edited);
        ui.shortcut(Shortcut::command('z'));
        assert_eq!(ui.app.session.body, initial);
        ui.shortcut(Shortcut::command('z').shift());
        assert_eq!(ui.app.session.body, edited);
        ui.click(Role::Button, "专注写作");
        ui.frame();
        assert!(ui.app.session.focus);
        ui.click(Role::Button, "退出专注");
        ui.frame();
        assert!(!ui.app.session.focus);
        Ok(())
    }
}
