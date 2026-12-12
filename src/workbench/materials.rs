use super::*;
use novel_domain::KINDS;

#[derive(Default)]
pub(super) struct Library {
    kind: String,
    query: String,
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
}
impl Library {
    pub(super) fn dirty(&self) -> bool {
        self.entry.as_ref().is_some_and(|e| e.dirty)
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
    pub(super) fn close_sheet(&mut self) {
        if self.panel == "作品资料" && self.materials.dirty() {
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
        });
        Ok(())
    }
    fn commit_material(&mut self, a: Value) -> Result<()> {
        let state = self.request(a)?;
        self.receive(state);
        self.materials = Library::default();
        self.notice = "已保存到作品资料".into();
        self.error.clear();
        Ok(())
    }
    pub(super) fn material_ui(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        if self.materials.entry.is_some() {
            return self.material_editor(ui);
        }
        let l = &mut self.materials;
        let mut kinds = categories();
        kinds.insert(0, ("".into(), "全部分类".into()));
        let mut create = false;
        let mut settings = false;
        ui.row().items_center().gap(8).w_fill().children(|ui| {
            ui.select(&mut l.kind, &kinds).w(145);
            ui.text_input(&mut l.query)
                .placeholder("按标题查找")
                .icon(I::Search)
                .clearable()
                .w_fill();
            ui.checkbox(&mut l.archived, "已归档");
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
            "每个人物、地点或参考来源都可以单独成篇。先选分类，再导入 Markdown 或 TXT。每份最多 2 MB，默认不提供给 Agent。",
        );
        ui.row().gap(8).children(|ui| {
            settings = ui
                .button("全书大纲与故事设定")
                .link()
                .icon(I::Layers)
                .clicked();
        });
        if settings {
            return self.show("故事设定");
        }
        if create {
            l.insert(Entry {
                kind: l.category(),
                ..Default::default()
            });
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
                    && s(&m["title"]).contains(l.query.trim())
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
        ui.row().gap(8).items_center().w_fill().children(|ui| {
            back = ui.button("返回目录").ghost().clicked();
            ui.spacer();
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
            ui.with_theme(ui.theme().with_font_size(16.), |ui| {
                e.dirty |= ui
                    .textarea(&mut e.body)
                    .aria_label("资料正文")
                    .w_fill()
                    .h(350)
                    .placeholder("用 Markdown 记录人物经历、关系变化、资料出处或任意长文…")
                    .response()
                    .changed();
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
        if save || copy {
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
