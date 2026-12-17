use super::*;

fn pick(ui: &mut Ui<'_>, key: &'static str, selected: &mut Option<PathBuf>, label: &str) {
    if ui.button(label).icon(I::FolderOpen).outline().clicked() {
        ui.show_file_dialog(key, FileDialog::open_folder().title("选择这部作品的工作区"));
    }
    if let Some(paths) = ui.file_dialog_result(key)
        && let Some(path) = paths.first()
    {
        *selected = Some(path.to_owned());
    }
}
fn trust(ui: &mut Ui<'_>, path: &std::path::Path) {
    ui.text(path.display().to_string()).w_fill().font_semibold();
    info(
        ui,
        "请只绑定可信文件夹。外部 Agent 会在这里启动，可能读取目录中的文件、项目规则和客户端配置。",
    );
}
pub(super) fn create(ui: &mut Ui<'_>, selected: &mut Option<PathBuf>) {
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        pick(ui, "create-workspace", selected, "选择工作区");
        if selected.is_some() {
            if ui.button("使用默认目录").link().clicked() {
                *selected = None;
            }
        } else {
            ui.text("默认在书库内创建独立文件夹").muted().text_size(13);
        }
    });
    if let Some(path) = selected {
        trust(ui, path);
    }
}
impl Studio {
    pub(super) fn workspace_panel(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let (name, path, error, custom, folder) = {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let book = snapshot.require_book()?;
            let workspace = book.workspace;
            (
                book.name.to_owned(),
                workspace.path.unwrap_or_default().to_owned(),
                workspace.error.map(str::to_owned),
                workspace.custom,
                (*book.cloud_folder).clone(),
            )
        };
        let unavailable = error.is_some();
        ui.text(&name).font_semibold().text_size(19).w_fill();
        ui.column()
            .w_fill()
            .gap(8)
            .p(16)
            .bg(Color::hex(0xf5f4ef))
            .rounded_lg()
            .children(|ui| {
                ui.text(if custom {
                    "已绑定文件夹"
                } else {
                    "默认工作区"
                })
                .font_semibold();
                ui.text(&path).w_fill();
                if let Some(error) = error.as_deref() {
                    ui.text(error).text_color(Color::hex(0xb34426)).w_fill();
                }
            });
        let mut open_dir = false;
        let mut reset = false;
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            open_dir = ui
                .button("打开文件夹")
                .icon(I::FolderOpen)
                .outline()
                .disabled(unavailable)
                .clicked();
            if ui
                .button("复制路径")
                .ghost()
                .disabled(path.is_empty())
                .clicked()
            {
                ui.copy_text(path.to_owned());
                self.notice = "已复制工作区路径".into();
            }
        });
        info(
            ui,
            "外部主笔和校验员都从当前工作区启动。内置 API 只接收任务上下文。书稿和历史版本保存在书库，换绑不会移动或删除文件。",
        );
        ui.separator();
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            pick(
                ui,
                "bind-workspace",
                &mut self.form.workspace,
                "选择其他文件夹",
            );
            if custom {
                reset = ui
                    .button("恢复默认工作区")
                    .ghost()
                    .disabled(self.worker.is_some())
                    .clicked();
            }
        });
        let mut bind = false;
        if let Some(chosen) = &self.form.workspace {
            trust(ui, chosen);
            bind = ui
                .button("绑定并允许 Agent 使用")
                .primary()
                .disabled(self.worker.is_some())
                .clicked();
        }
        if self.worker.is_some() {
            info(ui, "请等当前 Agent 任务结束后再切换工作区。");
        }
        if reset || bind {
            let v=self.request(json!({"op":"bind_workspace","previous":path.as_str(),"reset":reset,"workspacePath":self.form.workspace}))?;
            self.receive(v)?;
            self.form.workspace = None;
            self.notice = if reset {
                "已恢复默认工作区"
            } else {
                "已绑定工作区"
            }
            .into();
            self.error.clear();
            return Ok(());
        }
        ui.separator();
        ui.text("云端文件夹").font_semibold();
        if folder.is_null() {
            info(
                ui,
                "尚未绑定。云文档按作品单独设置，外部 Agent 仍在本地工作区运行。",
            );
        } else {
            info(
                ui,
                format!("{}   ·   {}", s(&folder["server"]), s(&folder["title"])),
            );
        }
        if ui.button("设置云端文件夹").outline().clicked() {
            self.show(Panel::Cloud)?;
            return Ok(());
        }
        ui.separator();
        ui.text("工作区快照").font_semibold();
        info(
            ui,
            "按需生成独立的 Markdown 副本，包含未定稿章节、细纲、全书大纲、故事设定和已授权资料。不会自动更新或回写，撤销授权后旧副本仍会保留。",
        );
        let export = ui
            .button("导出快照到当前工作区")
            .icon(I::Download)
            .outline()
            .disabled(unavailable)
            .clicked();
        if export || open_dir {
            let result = self.request(
                json!({"op":if export{"workspace_export"}else{"workspace_open"},"previous":path.as_str()}),
            )?;
            open(s(&result["exported"]))?;
        }
        Ok(())
    }
}
