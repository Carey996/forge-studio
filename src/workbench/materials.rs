use super::*;
use novel_domain::KINDS;

pub(super) type Hits = std::collections::BTreeMap<u64, String>;

#[derive(Default)]
pub(super) struct Library {
    kind: String,
    query: String,
    pub(super) hits: Hits,
    archived: bool,
    entry: Option<Entry>,
    pub(super) discard: bool,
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
impl Library {
    pub(super) fn for_panel(panel: &str) -> Self {
        let kind = match panel {
            PLANNING | RESEARCH => panel.to_owned(),
            _ => String::new(),
        };
        Self {
            kind,
            ..Default::default()
        }
    }
    fn draft(&mut self, body: String) {
        self.insert(Entry {
            kind: self.category(),
            dirty: !body.is_empty(),
            body,
            ..Default::default()
        });
    }
    fn dirty(&self) -> bool {
        self.entry.as_ref().is_some_and(|e| e.dirty)
    }
    pub(super) fn generated(&mut self, title: String, body: String) {
        self.insert(Entry {
            title,
            body,
            kind: self.category(),
            dirty: true,
            ..Default::default()
        });
    }
    fn insert(&mut self, e: Entry) {
        self.generation += 1;
        self.entry = Some(e);
        self.discard = false;
    }
    fn category(&self) -> String {
        if self.kind.is_empty() {
            KINDS[0].into()
        } else {
            self.kind.clone()
        }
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
        matches!(self.panel, "作品资料" | PLANNING | RESEARCH) && self.materials.dirty()
    }
    pub(super) fn close_sheet(&mut self) {
        if self.unsaved_material() {
            self.materials.discard = true;
        } else {
            self.panel = "";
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
        self.materials.insert(Entry {
            id: Some(id),
            title: s(&v["title"]).into(),
            kind: s(&v["kind"]).into(),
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
        self.receive(state);
        self.materials = Library::for_panel(self.panel);
        self.notice = format!("已保存到{}", self.panel);
        self.error.clear();
        Ok(())
    }
    pub(super) fn material_ui(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        if self.materials.entry.is_some() {
            return self.material_editor(ui);
        }
        let l = &mut self.materials;
        let module = preparation::module(self.panel);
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
                if ui.select(&mut l.kind, &kinds).w(145).changed() {
                    l.hits.clear();
                }
            }
            if ui
                .text_input(&mut l.query)
                .aria_label("搜索资料")
                .placeholder("按标题查找，或输入关键词搜正文")
                .icon(I::Search)
                .clearable()
                .w_fill()
                .response()
                .changed()
            {
                l.hits.clear();
            }
            search = ui
                .button("搜正文")
                .outline()
                .disabled(l.query.trim().is_empty())
                .clicked();
            if ui.checkbox(&mut l.archived, "已归档").changed() {
                l.hits.clear();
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
            ui.text(format!("导入到「{}」", l.category())).muted();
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
            let (tx, root, book) = (self.tx.clone(), self.root.clone(), num(&self.state["book"]));
            let (kind, archived, query) = (l.kind.clone(), l.archived, l.query.clone());
            self.error.clear();
            self.busy = true;
            thread::spawn(move || {
                let result = desktop::search_materials(&root, book, &kind, archived, &query);
                let _ = tx.send(Event::MaterialSearch(result));
            });
            return Ok(());
        }
        if settings {
            return self.show("故事设定");
        }
        if create || draft.is_some() {
            l.draft(draft.unwrap_or_default());
            return Ok(());
        }
        if let Some(paths) = ui.file_dialog_result("materials")
            && !paths.is_empty()
        {
            let files = panels::import(&mut paths.to_vec(), false)?;
            let kind = l.category();
            return self
                .commit_material(json!({"op":"import_materials","files":files,"kind":kind}));
        }
        let mut open = None;
        let mut found = false;
        for kind in KINDS {
            if !l.kind.is_empty() && kind != l.kind {
                continue;
            }
            let mut group = false;
            for item in list(&self.state["materials"]).iter().filter(|m| {
                m["kind"] == kind
                    && m["archived"] == l.archived
                    && (s(&m["title"]).contains(l.query.trim())
                        || l.hits.contains_key(&num(&m["id"])))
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
                        let scope = if item["shared"] == true && !l.archived {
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
                    if let Some(snippet) = l.hits.get(&id) {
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
        let l = &mut self.materials;
        if l.discard {
            ui.text("文档有未保存的修改").font_semibold();
            let mut discard = false;
            ui.row().gap(8).children(|ui| {
                if ui.button("继续编辑").primary().clicked() {
                    l.discard = false;
                }
                discard = ui.button("放弃修改").danger().clicked();
            });
            if discard {
                l.entry = None;
                l.discard = false;
                self.error.clear();
            }
            return Ok(());
        }
        let e = l.entry.as_mut().unwrap();
        let mut save = ui.shortcut_pressed(Shortcut::command('s'));
        let mut copy = false;
        let mut back = false;
        let mut history = false;
        let mut follow = None;
        let mut preview = None;
        let dedicated = matches!(self.panel, PLANNING | RESEARCH);
        ui.row().gap(8).items_center().w_fill().children(|ui| {
            back = ui.button("返回目录").ghost().clicked();
            ui.spacer();
            if let Some(id) = e.id
                && !e.archived
                && dedicated
            {
                let (name, target) = if self.panel == PLANNING {
                    ("新建调研", RESEARCH)
                } else {
                    ("据此策划", PLANNING)
                };
                if ui
                    .button(name)
                    .outline()
                    .disabled(e.dirty)
                    .tooltip("先保存当前版本，再创建关联文档。仅引用编号和版本。")
                    .clicked()
                {
                    follow = Some((target, id, e.revision));
                }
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
        ui.key(l.generation, |ui| {
            ui.row().gap(8).w_fill().children(|ui| {
                if dedicated {
                    ui.text(&e.kind).font_semibold();
                } else {
                    e.dirty |= ui.select(&mut e.kind, &categories()).w(148).changed();
                }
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
            info(ui, "载入旧版后保存为新版本。授权与归档状态沿用当前设置。");
        }
        if let Some((target, id, version)) = follow {
            self.show(target)?;
            self.materials
                .draft(preparation::linked_draft(target, id, version));
        } else if let Some((id, version)) = preview {
            let mut doc = self.request(json!({"op":"material","id":id,"version":version}))?;
            let label = format!("{} · {}", s(&doc["kind"]), s(&doc["title"]));
            let body = serde_json::from_value(doc["body"].take())?;
            self.materials.entry.as_mut().unwrap().source = Some((label, body));
            self.error.clear();
        } else if save || copy {
            let mut a = json!({"op":"save_material","kind":e.kind,"body":e.body,"title":e.title,"shared":!copy&&e.shared,"archived":!copy&&e.archived});
            if !copy && let Some(id) = e.id {
                a["id"] = json!(id);
                a["revision"] = json!(e.revision);
            }
            self.commit_material(a)?;
        } else if history {
            let (id, v) = (e.id.unwrap(), e.selected);
            self.open_material(id, Some(v))?;
        } else if back {
            if e.dirty {
                l.discard = true;
            } else {
                l.entry = None;
                self.error.clear();
            }
        }
        Ok(())
    }
}
