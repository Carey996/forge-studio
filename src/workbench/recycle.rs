use super::*;

impl Studio {
    pub(super) fn library_dialog(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let library = self.snapshot()?.library;
        let mut selected = None;
        let mut delete = None;
        for b in library {
            let id = num(&b["book"]);
            ui.row().w_fill().items_center().gap(8).children(|ui| {
                if ui
                    .button(format!("{}     ·     {} 章", s(&b["name"]), b["chapters"]))
                    .icon(I::Files)
                    .outline()
                    .large()
                    .w_fill()
                    .clicked()
                {
                    selected = Some(id);
                }
                if ui
                    .button("删除")
                    .aria_label(format!("删除作品 #{id} · {}", s(&b["name"])))
                    .icon(I::Trash)
                    .ghost()
                    .small()
                    .disabled(self.busy || self.worker.is_some())
                    .clicked()
                {
                    delete = Some(id);
                }
            });
        }
        if let Some(id) = delete {
            return self.begin_delete(Some(id));
        }
        if let Some(id) = selected {
            return self.change(json!({"op":"load","book":id,"chapter":0}));
        }
        ui.row().gap(8).children(|ui| -> Result<()> {
            if tool(ui, I::FolderOpen, "导入书稿") {
                self.show(Panel::ImportBook)?;
            }
            if ui.button("新建作品").primary().icon(I::Plus).clicked() {
                self.show(Panel::NewBook)?;
            }
            if tool(ui, I::Trash, "回收站") {
                self.show(Panel::Trash)?;
            }
            Ok(())
        })
    }
    pub(super) fn begin_delete(&mut self, book: Option<u64>) -> Result<()> {
        ensure!(
            !self.busy && self.worker.is_none(),
            "请先等任务结束，再删除"
        );
        self.save()?;
        let (panel, preview) = if let Some(id) = book {
            (
                Panel::DeleteBook,
                self.request(json!({"op":"book_info","book":id}))?,
            )
        } else {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let b = snapshot.require_book()?;
            (
                Panel::DeleteChapter,
                json!({"book":b.scope.book,"chapter":b.scope.chapter,"epoch":b.scope.epoch,"serial":b.serial,"name":b.name,"title":b.draft.title,"chapters":b.toc.len()}),
            )
        };
        self.show(panel)?;
        self.form.preview = preview;
        Ok(())
    }

    pub(super) fn recycle_dialog(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let data = &self.form.preview;
        if self.panel != Some(Panel::Trash) {
            let whole = self.panel == Some(Panel::DeleteBook);
            let label = if whole {
                format!("《{}》 · 共 {} 章", s(&data["name"]), data["chapters"])
            } else {
                format!(
                    "《{}》 · 第 {} 章  {}",
                    s(&data["name"]),
                    data["chapter"],
                    s(&data["title"])
                )
            };
            ui.text(label).w_fill().text_size(19).font_semibold();
            if whole {
                info(
                    ui,
                    "整部作品、版本、候选稿和作品资料将移入本地回收站。保留工作区、导出文件和云端文档。恢复后原有提案需要重新核对。",
                );
            } else {
                info(
                    ui,
                    "本章及历史版本将移入回收站。后续章节自动重排，云文档关联随章节移动。章节顺序变化后旧候选失效，需重新校验并确认后续定稿。",
                );
                if data["chapters"] == 1 {
                    info(ui, "这是唯一一章。删除后将保留一个空白章节，作品仍在书库。");
                }
            }
            info(ui, "可在「我的书库 → 回收站」恢复。");
            if ui.button("确认移入回收站").danger().clicked() {
                return self.recycle_apply(
                    if whole {
                        "delete_book"
                    } else {
                        "delete_chapter"
                    },
                    data.clone(),
                );
            }
            if ui.button("取消").outline().clicked() {
                if whole {
                    self.show(Panel::Library)?;
                } else {
                    self.panel = None;
                }
            }
            return Ok(());
        }
        info(
            ui,
            "这里保留整部作品和当前作品删除的章节。要查看其他作品的章节，请先打开对应作品。",
        );
        let mut restore = None;
        for (key, label, op) in [
            ("books", "已删除作品", "restore_book"),
            ("chapters", "本书已删除章节", "restore_chapter"),
        ] {
            ui.text(label).font_semibold();
            if list(&data[key]).is_empty() {
                info(ui, "暂无记录");
            }
            for entry in list(&data[key]) {
                let title = if key == "books" {
                    format!("《{}》 · {} 章", s(&entry["name"]), entry["count"])
                } else {
                    format!(
                        "原第 {} 章  {} · {} 字",
                        entry["chapter"],
                        s(&entry["title"]),
                        entry["count"]
                    )
                };
                ui.row().items_center().w_fill().gap(8).children(|ui| {
                    ui.text(title).w_fill();
                    if ui
                        .button("恢复")
                        .small()
                        .outline()
                        .disabled(self.worker.is_some() || self.busy)
                        .clicked()
                    {
                        restore = Some((op, entry.clone()));
                    }
                });
            }
        }
        if let Some((op, item)) = restore {
            self.recycle_apply(op, item)?;
        }
        Ok(())
    }
    fn recycle_apply(&mut self, op: &str, mut item: Value) -> Result<()> {
        ensure!(!self.busy && self.worker.is_none(), "请先等任务结束");
        item["op"] = json!(op);
        let next = self.request(item)?;
        self.session.tabs.clear();
        self.session.filter.clear();
        self.session.reveal_chapter = true;
        self.session.proposals = false;
        self.receive(next)?;
        self.panel = None;
        self.notice = if op.starts_with("delete") {
            "已移入本地回收站"
        } else {
            "已恢复，请核对章节与版本"
        }
        .into();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role, Setup};

    #[test]
    fn delete_cancel_and_restore_from_empty_library() -> Result<()> {
        let dir = tempfile::tempdir()?;
        desktop::handle(
            dir.path(),
            &json!({"op":"create","name":"纸灯镇","lore":"","files":[{"title":"风筝","body":"蓝风筝"}]}),
        )?;
        let mut ui = Harness::with(
            Setup::new()
                .size(1050, 680)
                .theme(crate::theme())
                .fonts(cpui::FontSet::default()),
            Studio::new(dir.path().into())?,
        );
        let click = |ui: &mut Harness<Studio>, label: &str| {
            ui.click(Role::Button, label);
            ui.frame();
            assert!(ui.app.error.is_empty(), "{label}: {}", ui.app.error);
        };
        click(&mut ui, "删除当前章节");
        click(&mut ui, "取消");
        assert_eq!(ui.app.session.body, "蓝风筝");
        click(&mut ui, "删除当前章节");
        click(&mut ui, "确认移入回收站");
        assert_eq!(ui.app.session.body, "");
        click(&mut ui, "我的书库");
        click(&mut ui, "回收站");
        click(&mut ui, "恢复");
        assert_eq!(ui.app.session.body, "蓝风筝");
        assert_eq!(list(&ui.app.state["toc"]).len(), 1);
        click(&mut ui, "我的书库");
        click(&mut ui, "删除作品 #1 · 纸灯镇");
        click(&mut ui, "取消");
        assert_eq!(ui.app.session.body, "蓝风筝");
        click(&mut ui, "删除作品 #1 · 纸灯镇");
        click(&mut ui, "确认移入回收站");
        assert!(ui.app.state["book"].is_null());
        assert!(ui.app.session.tabs.is_empty());
        click(&mut ui, "回收站");
        click(&mut ui, "恢复");
        assert_eq!(ui.app.session.body, "蓝风筝");
        Ok(())
    }
}
