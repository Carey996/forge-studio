use super::*;
use novel_domain::KINDS;

pub(super) type Hits = std::collections::BTreeMap<u64, String>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MaterialScope {
    #[default]
    Library,
    Planning,
    Research,
}

impl MaterialScope {
    pub(super) fn from_panel(panel: Panel) -> Option<Self> {
        match panel {
            Panel::Materials => Some(Self::Library),
            Panel::Planning => Some(Self::Planning),
            Panel::Research => Some(Self::Research),
            _ => None,
        }
    }
    pub(super) fn panel(self) -> Panel {
        match self {
            Self::Library => Panel::Materials,
            Self::Planning => Panel::Planning,
            Self::Research => Panel::Research,
        }
    }
    pub(super) fn fixed_kind(self) -> Option<&'static str> {
        match self {
            Self::Library => None,
            Self::Planning => Some(PLANNING),
            Self::Research => Some(RESEARCH),
        }
    }
    fn initial_filter(self) -> String {
        self.fixed_kind().unwrap_or_default().to_owned()
    }
    pub(super) fn default_category(self, filter: &str) -> String {
        match self.fixed_kind() {
            Some(kind) => kind.to_owned(),
            None if filter.is_empty() => KINDS[0].to_owned(),
            None => filter.to_owned(),
        }
    }
    fn guide(self) -> Option<preparation::Module> {
        preparation::module(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RelatedRoute {
    ResearchFromPlanning,
    PlanningFromResearch,
}

impl RelatedRoute {
    fn for_kind(kind: &str) -> Option<Self> {
        match kind {
            PLANNING => Some(Self::ResearchFromPlanning),
            RESEARCH => Some(Self::PlanningFromResearch),
            _ => None,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::ResearchFromPlanning => "新建调研",
            Self::PlanningFromResearch => "据此策划",
        }
    }
    fn target(self) -> MaterialScope {
        match self {
            Self::ResearchFromPlanning => MaterialScope::Research,
            Self::PlanningFromResearch => MaterialScope::Planning,
        }
    }
    fn draft(self, id: u64, version: u64) -> String {
        preparation::linked_draft(self.target(), id, version)
    }
}

enum EditorAction {
    Save,
    Copy,
    History {
        id: u64,
        version: u64,
    },
    Related {
        route: RelatedRoute,
        id: u64,
        version: u64,
    },
    Preview {
        id: u64,
        version: u64,
    },
    Back,
}

#[derive(Default)]
pub(super) struct Library {
    scope: MaterialScope,
    filters: Filters,
    editor: EditorState,
}

#[derive(Default)]
struct Filters {
    kind: String,
    query: String,
    hits: Hits,
    searched: bool,
    archived: bool,
}

impl Filters {
    fn reset_search(&mut self) {
        self.hits.clear();
        self.searched = false;
    }
}

#[derive(Default)]
struct EditorState {
    entry: Option<Entry>,
    discard: bool,
    generation: u64,
}
#[derive(Default)]
struct Entry {
    id: Option<u64>,
    revision: u64,
    title: String,
    kind: String,
    body: String,
    shared: bool,
    archived: bool,
    versions: Vec<(u64, String)>,
    selected: u64,
    dirty: bool,
    source: Option<(String, String)>,
}

impl Entry {
    fn save_request(&self, copy: bool) -> Value {
        let mut a = json!({"op":"save_material","kind":self.kind,"body":self.body,"title":self.title,"shared":!copy&&self.shared,"archived":!copy&&self.archived});
        if !copy && let Some(id) = self.id {
            a["id"] = json!(id);
            a["revision"] = json!(self.revision);
        }
        a
    }
}

impl EditorState {
    fn dirty(&self) -> bool {
        self.entry.as_ref().is_some_and(|e| e.dirty)
    }
    fn insert(&mut self, e: Entry) {
        self.generation += 1;
        self.entry = Some(e);
        self.discard = false;
    }
    fn draft(&mut self, kind: String, body: String) {
        self.insert(Entry {
            kind,
            dirty: !body.is_empty(),
            body,
            ..Default::default()
        });
    }
    fn generated(&mut self, kind: String, title: String, body: String) {
        self.insert(Entry {
            title,
            body,
            kind,
            dirty: true,
            ..Default::default()
        });
    }
    fn save_request(&self, copy: bool) -> Value {
        self.entry
            .as_ref()
            .map(|e| e.save_request(copy))
            .unwrap_or(Value::Null)
    }
}

impl Library {
    pub(super) fn for_panel(panel: Panel) -> Self {
        let scope = MaterialScope::from_panel(panel).unwrap_or_default();
        Self {
            scope,
            filters: Filters {
                kind: scope.initial_filter(),
                ..Default::default()
            },
            ..Default::default()
        }
    }
    fn dirty(&self) -> bool {
        self.editor.dirty()
    }
    fn default_category(&self) -> String {
        self.scope.default_category(&self.filters.kind)
    }
    fn draft(&mut self, body: String) {
        let kind = self.default_category();
        self.editor.draft(kind, body);
    }
    pub(super) fn generated(&mut self, title: String, body: String) {
        let kind = self.default_category();
        self.editor.generated(kind, title, body);
    }
    pub(super) fn request_discard(&mut self) {
        self.editor.discard = true;
    }
    pub(super) fn complete_search(&mut self, hits: Hits) {
        self.filters.hits = hits;
    }
}
fn categories() -> Vec<(String, String)> {
    KINDS
        .iter()
        .map(|k| (k.to_string(), k.to_string()))
        .collect()
}

impl Studio {
    pub(super) fn unsaved_material(&self) -> bool {
        self.panel.and_then(MaterialScope::from_panel).is_some() && self.materials.dirty()
    }
    fn finish_material_editor(&mut self) {
        self.materials.editor.entry = None;
        self.materials.editor.discard = false;
        self.error.clear();
        if let Some(parent) = self.form.return_panel.take() {
            self.panel = Some(parent);
        }
    }
    fn apply_editor_action(&mut self, action: EditorAction) -> Result<()> {
        match action {
            EditorAction::Save => {
                let request = self.materials.editor.save_request(false);
                self.commit_material(request)
            }
            EditorAction::Copy => {
                let request = self.materials.editor.save_request(true);
                self.commit_material(request)
            }
            EditorAction::History { id, version } => self.open_material(id, Some(version)),
            EditorAction::Related { route, id, version } => self.open_related(route, id, version),
            EditorAction::Preview { id, version } => self.preview_source(id, version),
            EditorAction::Back => {
                if self.materials.dirty() {
                    self.materials.editor.discard = true;
                } else {
                    self.finish_material_editor();
                }
                Ok(())
            }
        }
    }

    fn open_material(&mut self, id: u64, version: Option<u64>) -> Result<()> {
        let mut v = self.request(json!({"op":"material","id":id,"version":version}))?;
        let revision = num(&v["revision"]);
        let versions = list(&v["dates"])
            .iter()
            .enumerate()
            .rev()
            .map(|(i, date)| {
                (
                    (i + 1) as u64,
                    format!("第 {} 版 · {}", i + 1, panels::date(date)),
                )
            })
            .collect();
        let dirty = version.is_some_and(|v| v != revision);
        self.materials.editor.insert(Entry {
            id: Some(id),
            title: s(&v["title"]).into(),
            kind: s(&v["currentKind"]).into(),
            body: serde_json::from_value(v["body"].take())?,
            shared: v["shared"] == true,
            archived: v["archived"] == true,
            revision,
            versions,
            selected: version.unwrap_or(revision),
            dirty,
            source: None,
        });
        Ok(())
    }
    fn commit_material(&mut self, a: Value) -> Result<()> {
        let state = self.request(a)?;
        self.receive(state)?;
        self.notice = format!(
            "已保存到{}",
            self.panel.map(Panel::label).unwrap_or_default()
        );
        self.finish_material_editor();
        if self.materials.filters.searched {
            self.search_material_body();
        }
        Ok(())
    }
    fn search_material_body(&mut self) {
        let book = match self.scope() {
            Ok(scope) => scope.book,
            Err(error) => {
                self.error = format!("{error:#}");
                return;
            }
        };
        let l = &mut self.materials.filters;
        l.searched = true;
        l.hits.clear();
        let (tx, root) = (self.tx.clone(), self.root.clone());
        let (kind, archived, query) = (l.kind.clone(), l.archived, l.query.clone());
        self.error.clear();
        self.busy = true;
        thread::spawn(move || {
            let result = desktop::search_materials(&root, book, &kind, archived, &query);
            let _ = tx.send(Event::MaterialSearch(result));
        });
    }
    fn open_related(&mut self, route: RelatedRoute, id: u64, version: u64) -> Result<()> {
        let body = route.draft(id, version);
        self.show(route.target().panel())?;
        self.materials.draft(body);
        Ok(())
    }
    fn preview_source(&mut self, id: u64, version: u64) -> Result<()> {
        let mut doc = self.request(json!({"op":"material","id":id,"version":version}))?;
        let label = format!("{} · {}", s(&doc["kind"]), s(&doc["title"]));
        let body = serde_json::from_value(doc["body"].take())?;
        if let Some(e) = self.materials.editor.entry.as_mut() {
            e.source = Some((label, body));
        }
        self.error.clear();
        Ok(())
    }
}

impl Studio {
    pub(super) fn material_ui(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        if self.materials.editor.entry.is_some() {
            return self.material_editor(ui);
        }
        let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
        let materials = snapshot.require_book()?.materials;
        let module = self.materials.scope.guide();
        let l = &mut self.materials;
        let mut draft = None;
        if let Some(module) = &module {
            info(ui, module.description);
            ui.row().gap(8).items_center().w_fill().children(|ui| {
                ui.text("从模板开始").font_semibold();
                for (name, body) in module.templates {
                    if ui.button(name).outline().clicked() {
                        draft = Some(body.to_owned());
                    }
                }
            });
            ui.separator();
        }
        let mut create = false;
        let mut settings = false;
        let mut search = false;
        ui.row().items_center().gap(8).w_fill().children(|ui| {
            if module.is_none() {
                let mut kinds = categories();
                kinds.insert(0, ("".into(), "全部分类".into()));
                if ui.select(&mut l.filters.kind, &kinds).w(145).changed() {
                    l.filters.reset_search();
                }
            }
            if ui
                .text_input(&mut l.filters.query)
                .aria_label("搜索资料")
                .placeholder("按标题查找，或输入关键词搜正文")
                .icon(I::Search)
                .clearable()
                .w_fill()
                .response()
                .changed()
            {
                l.filters.reset_search();
            }
            search = ui
                .button("搜正文")
                .outline()
                .disabled(l.filters.query.trim().is_empty())
                .clicked();
            if ui.checkbox(&mut l.filters.archived, "已归档").changed() {
                l.filters.reset_search();
            }
        });
        ui.row().items_center().gap(8).w_fill().children(|ui| {
            create = ui.button("新建文档").primary().icon(I::Plus).clicked();
            if ui
                .button("批量导入")
                .outline()
                .icon(I::FolderOpen)
                .clicked()
            {
                ui.show_file_dialog(
                    "materials",
                    FileDialog::open_files().filter("UTF-8 文档", &["md", "txt"]),
                );
            }
            ui.spacer();
            ui.text(format!("导入到「{}」", l.default_category()))
                .muted();
        });
        info(
            ui,
            "可导入 Markdown 或 TXT，每份最多 2 MB。新建和导入的文档默认不提供给 Agent。",
        );
        ui.row().gap(8).children(|ui| {
            settings = ui
                .button("全书大纲与故事设定")
                .link()
                .icon(I::Layers)
                .clicked();
        });
        if search {
            self.search_material_body();
            return Ok(());
        }
        if settings {
            return self.show(Panel::Settings);
        }
        if create || draft.is_some() {
            l.draft(draft.unwrap_or_default());
            return Ok(());
        }
        if let Some(paths) = ui.file_dialog_result("materials")
            && !paths.is_empty()
        {
            let files = panels::import(&mut paths.to_vec(), false)?;
            let kind = l.default_category();
            return self
                .commit_material(json!({"op":"import_materials","files":files,"kind":kind}));
        }
        let mut open = None;
        let mut found = false;
        for kind in KINDS {
            if !l.filters.kind.is_empty() && kind != l.filters.kind {
                continue;
            }
            let mut group = false;
            for item in materials.iter().filter(|m| {
                m["kind"] == kind
                    && m["archived"] == l.filters.archived
                    && (s(&m["title"]).contains(l.filters.query.trim())
                        || l.filters.hits.contains_key(&num(&m["id"])))
            }) {
                if !group {
                    ui.separator();
                    ui.text(kind).font_semibold().text_size(16);
                    group = true;
                    found = true;
                }
                let id = num(&item["id"]);
                ui.key(id, |ui| {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        let title = s(&item["title"]);
                        let short = title.chars().take(19).collect::<String>();
                        let caption = if short == title {
                            short
                        } else {
                            format!("{short}…")
                        };
                        if ui
                            .button(caption)
                            .link()
                            .icon(I::Files)
                            .tooltip(title)
                            .clicked()
                        {
                            open = Some(id);
                        }
                        ui.spacer();
                        let scope = if item["shared"] == true && !l.filters.archived {
                            "Agent"
                        } else {
                            "个人"
                        };
                        ui.text(format!(
                            "{}  ·  {} 字  ·  v{}",
                            scope, item["count"], item["revision"]
                        ))
                        .muted()
                        .text_size(13);
                    });
                    if let Some(snippet) = l.filters.hits.get(&id) {
                        info(ui, snippet);
                    }
                });
            }
        }
        if !found {
            info(ui, "这里还没有符合条件的文档。");
        }
        if let Some(id) = open {
            self.open_material(id, None)?;
        }
        Ok(())
    }
    fn material_editor(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        if self.materials.editor.discard {
            ui.text("文档有未保存的修改").font_semibold();
            let mut discard = false;
            ui.row().gap(8).children(|ui| {
                if ui.button("继续编辑").primary().clicked() {
                    self.materials.editor.discard = false;
                }
                discard = ui.button("放弃修改").danger().clicked();
            });
            if discard {
                self.finish_material_editor();
            }
            return Ok(());
        }
        let generation = self.materials.editor.generation;
        let e = self.materials.editor.entry.as_mut().unwrap();
        let mut save = ui.shortcut_pressed(Shortcut::command('s'));
        let mut copy = false;
        let mut back = false;
        let mut history = false;
        let mut related = None;
        let mut preview = None;

        ui.row().gap(8).items_center().w_fill().children(|ui| {
            back = ui
                .button(if self.form.return_panel == Some(Panel::Dispatch) {
                    "返回任务中心"
                } else {
                    "返回目录"
                })
                .ghost()
                .clicked();
            ui.spacer();
            if let Some(id) = e.id
                && !e.archived
                && let Some(route) = RelatedRoute::for_kind(&e.kind)
                && ui
                    .button(route.label())
                    .outline()
                    .disabled(e.dirty)
                    .tooltip("先保存当前版本，再创建关联文档。仅引用编号和版本。")
                    .clicked()
            {
                related = Some((route, id, e.revision));
            }
            if e.id.is_some() {
                copy = ui.button("另存副本").outline().clicked();
            }
            save |= ui
                .button("保存文档")
                .primary()
                .icon(I::Save)
                .disabled(e.title.trim().is_empty())
                .clicked();
        });
        ui.key(generation, |ui| {
            ui.row().gap(8).w_fill().children(|ui| {
                e.dirty |= ui.select(&mut e.kind, &categories()).w(148).changed();
                e.dirty |= ui
                    .text_input(&mut e.title)
                    .w_fill()
                    .max_length(120)
                    .aria_label("文档标题")
                    .placeholder("文档标题")
                    .response()
                    .changed();
            });
            let source = preparation::source(&e.body);
            if let Some((id, version)) = source {
                ui.row().gap(8).items_center().children(|ui| {
                    ui.text(format!("关联资料 #{id} · v{version}")).muted();
                    if e.source.is_none() {
                        if ui.button("查看来源").link().clicked() {
                            preview = Some((id, version));
                        }
                    } else if ui.button("收起来源").link().clicked() {
                        e.source = None;
                    }
                });
                if let Some((title, text)) = &mut e.source {
                    ui.text(title.as_str()).w_fill().truncate().font_semibold();
                    ui.textarea(text)
                        .aria_label("来源正文")
                        .read_only()
                        .w_fill()
                        .h(148);
                }
            }
            ui.with_theme(ui.theme().with_font_size(16.), |ui| {
                let changed = ui
                    .textarea(&mut e.body)
                    .aria_label("资料正文")
                    .w_fill()
                    .h(350)
                    .placeholder(match e.kind.as_str() {
                        PLANNING => "写下创作目标、读者期待与情节安排…",
                        RESEARCH => "记录问题、出处、核验结论和可用的细节…",
                        _ => "用 Markdown 记录人物经历、关系变化、资料出处或任意长文…",
                    })
                    .response()
                    .changed();
                if changed {
                    e.dirty = true;
                    if preparation::source(&e.body) != source {
                        e.source = None;
                    }
                }
            });
            ui.row().gap(12).items_center().w_fill().children(|ui| {
                e.dirty |= ui.checkbox(&mut e.shared, "供 Agent 使用").changed();
                if e.id.is_some() {
                    e.dirty |= ui.checkbox(&mut e.archived, "归档").changed();
                }
                ui.spacer();
                ui.text(format!(
                    "{} 字  ·  {}",
                    count(&e.body),
                    if e.dirty { "待保存" } else { "本地文档" }
                ))
                .muted();
            });
        });
        info(
            ui,
            "授权后，模型会收到相关摘录，MCP 可读取全文。修改已授权资料或切换授权会取消全书定稿和校验。归档可撤销。",
        );
        if e.versions.len() > 1 {
            ui.row().gap(8).children(|ui| {
                ui.select(&mut e.selected, &e.versions).w(280);
                history = ui
                    .button("载入旧版")
                    .outline()
                    .disabled(e.dirty || e.selected == e.revision)
                    .clicked();
            });
            info(
                ui,
                "载入旧版后保存为新版本。分类、授权与归档状态沿用当前设置。",
            );
        }
        let action = if let Some((route, id, version)) = related {
            EditorAction::Related { route, id, version }
        } else if let Some((id, version)) = preview {
            EditorAction::Preview { id, version }
        } else if copy {
            EditorAction::Copy
        } else if save {
            EditorAction::Save
        } else if history {
            EditorAction::History {
                id: e.id.unwrap(),
                version: e.selected,
            }
        } else if back {
            EditorAction::Back
        } else {
            return Ok(());
        };
        self.apply_editor_action(action)
    }
}

#[cfg(test)]
mod regression {
    use super::*;
    #[test]
    fn restoring_keeps_current_kind_and_search_context() -> Result<()> {
        let dir = tempfile::tempdir()?;
        crate::support::seed(dir.path())?;
        let mut app = Studio::new(dir.path().into())?;
        app.show(Panel::Planning)?;
        app.commit_material(
            json!({"op":"save_material","title":"原文","kind":RESEARCH,"body":"旧正文"}),
        )?;
        app.commit_material(json!({"op":"save_material","id":1,"revision":1,"title":"修改","kind":PLANNING,"body":"新正文","shared":true}))?;
        app.materials.filters.query = "旧正文".into();
        app.materials.filters.searched = true;
        app.open_material(1, Some(1))?;
        let e = app.materials.editor.entry.as_ref().unwrap();
        assert_eq!(e.kind, PLANNING);
        assert!(e.shared && e.dirty);
        assert_eq!(e.body, "旧正文");
        app.commit_material(json!({"op":"save_material","id":1,"revision":e.revision,"title":e.title,"kind":e.kind,"body":e.body,"shared":e.shared}))?;
        assert_eq!(app.materials.filters.kind, PLANNING);
        assert_eq!(app.materials.filters.query, "旧正文");
        let Event::MaterialSearch(hits) = app.rx.recv_timeout(Duration::from_secs(3))? else {
            panic!("missing search")
        };
        assert!(hits?.contains_key(&1));
        Ok(())
    }
}
