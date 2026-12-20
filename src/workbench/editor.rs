use super::*;
const RUST: Color = Color::hex(0xb44e29);
const GREEN: Color = Color::hex(0x357568);
const PAPER: Color = Color::hex(0xfffefa);
const WASH: Color = Color::hex(0xf5f4ef);

fn issue_cards(
    ui: &mut Ui<'_>,
    records: &[Value],
    editor: Option<&EditorSession>,
) -> Option<String> {
    let mut locate = None;
    for r in records {
        if list(&r["issues"]).is_empty() {
            info(ui, s(&r["summary"]));
        }
        for i in list(&r["issues"]) {
            ui.column()
                .w_fill()
                .bg(WASH)
                .rounded_lg()
                .p(14)
                .gap(10)
                .children(|ui| {
                    let block = i["level"] == "block";
                    ui.text(if block { "需修正" } else { "建议" })
                        .text_color(if block { RUST } else { GREEN })
                        .text_size(12)
                        .font_semibold();
                    ui.text(s(&i["reason"]))
                        .font_semibold()
                        .text_size(15)
                        .w_fill();
                    info(ui, s(&i["evidence"]));
                    let q = s(&i["quote"]);
                    if !q.is_empty() {
                        ui.text(format!("「{q}」")).w_fill().text_color(RUST);
                        if editor.is_some_and(|e| e.body.contains(q) || e.outline.contains(q))
                            && ui
                                .button("定位原文")
                                .small()
                                .link()
                                .icon(I::Locate)
                                .clicked()
                        {
                            locate = Some(q.into());
                        }
                    }
                    ui.text(s(&i["suggestion"])).w_fill();
                    info(ui, s(&r["agent"]));
                });
        }
    }
    locate
}
impl Studio {
    pub(super) fn welcome(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let home = self.snapshot()?.home.to_owned();
        ui.column()
            .fill()
            .py(20)
            .items_center()
            .gap(16)
            .children(|ui| {
                ui.spacer();
                ui.image(&self.logo).size(64, 64);
                ui.text("叙炉").font_semibold().text_size(30);
                ui.text("新建第一部作品，或导入已有的 TXT、Markdown 书稿。")
                    .muted()
                    .text_size(15);
                ui.row().gap(12).children(|ui| -> Result<()> {
                    if ui
                        .button("新建作品")
                        .icon(I::Plus)
                        .primary()
                        .large()
                        .clicked()
                    {
                        self.show(Panel::NewBook)?;
                    }
                    if ui
                        .button("导入书稿")
                        .icon(I::FolderOpen)
                        .outline()
                        .large()
                        .clicked()
                    {
                        self.show(Panel::ImportBook)?;
                    }
                    Ok(())
                })?;
                if ui.button("回收站").icon(I::Trash).ghost().clicked() {
                    self.show(Panel::Trash)?;
                }
                ui.spacer();
                ui.text(format!("本地书库   ·   {home}"))
                    .text_size(12)
                    .muted();
                Ok(())
            })
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        ui.row()
            .w_fill()
            .h(60)
            .px(18)
            .gap(6)
            .items_center()
            .children(|ui| {
                ui.image(&self.logo).size(32, 32);
                ui.text("叙炉  ").font_semibold().text_size(20);
                if tool(ui, I::Folders, "我的书库") {
                    self.show(Panel::Library)?;
                }
                if tool(ui, I::Layers, "故事设定") {
                    self.show(Panel::Settings)?;
                }
                if tool(ui, I::History, "版本记录") {
                    self.show(Panel::Versions)?;
                }
                if tool(ui, I::Send, "投稿") {
                    self.show(Panel::Publish)?;
                }
                ui.spacer();
                if ui
                    .button(if self.session.failed {
                        "保存失败"
                    } else if self.session.dirty.is_some() {
                        "待保存"
                    } else {
                        "已保存到本地"
                    })
                    .ghost()
                    .small()
                    .icon(if self.session.dirty.is_some() {
                        I::Save
                    } else {
                        I::Check
                    })
                    .tooltip(if cfg!(windows) {
                        "保存  Ctrl+S"
                    } else {
                        "保存  ⌘S"
                    })
                    .clicked()
                {
                    self.save()?;
                    self.notice = "已保存到本地".into();
                }
                if tool(ui, I::Cloud, "云文档") {
                    self.show(Panel::Cloud)?;
                }
                if ui.button("自动创作").outline().icon(I::Cpu).clicked() {
                    self.show_local_agent()?;
                }
                if ui.button("外部协作").outline().icon(I::Link).clicked() {
                    self.show(Panel::Mcp)?;
                }
                if ui
                    .button("Agent 管理")
                    .outline()
                    .icon(I::Settings)
                    .clicked()
                {
                    self.show(Panel::ApiManager)?;
                }
                Ok(())
            })
    }
    pub(super) fn library(&mut self, ui: &mut Ui<'_>) {
        let r = ui
            .column()
            .fill()
            .p(16)
            .gap(8)
            .bg(WASH)
            .children(|ui| -> Result<()> {
                let (name, home, toc, current) = {
                    let snapshot = self.snapshot()?;
                    let book = snapshot.require_book()?;
                    (
                        book.name.to_owned(),
                        snapshot.home.to_owned(),
                        book.toc.clone(),
                        book.scope.chapter,
                    )
                };
                ui.image(&self.cover)
                    .size(self.left - 32., (self.left - 32.) * 0.5375);
                ui.text(&name)
                    .w_fill()
                    .truncate()
                    .font_semibold()
                    .text_size(20);
                info(
                    ui,
                    format!(
                        "共 {} 章    ·    {} 字",
                        toc.len(),
                        toc.iter().map(|v| v.count).sum::<u64>()
                    ),
                );
                ui.separator();
                for row in [
                    [
                        (Panel::Planning, "选题定位、剧情设计与连载计划"),
                        (Panel::Research, "来源笔记、事实核验与同类作品分析"),
                    ],
                    [
                        (Panel::Materials, "全部资料、人物设定与分卷大纲"),
                        (
                            Panel::Workspace,
                            "绑定本地文件夹，设置外部 Agent 的工作目录",
                        ),
                    ],
                ] {
                    let panel = ui.row().w_fill().gap(6).children(|ui| {
                        let mut selected = None;
                        for (panel, hint) in row {
                            if ui
                                .button(panel.label())
                                .small()
                                .outline()
                                .w_fill()
                                .tooltip(hint)
                                .clicked()
                            {
                                selected = Some(panel);
                            }
                        }
                        selected
                    });
                    if let Some(panel) = panel {
                        return self.show(panel);
                    }
                }
                let (add, delete) = ui.row().w_fill().items_center().children(|ui| {
                    ui.text("章节目录").font_semibold();
                    ui.spacer();
                    let delete = icon(ui, I::Trash, "删除当前章节");
                    (
                        ui.button("新章").icon(I::Plus).small().outline().clicked(),
                        delete,
                    )
                });
                ui.text_input(&mut self.session.filter)
                    .icon(I::Search)
                    .clearable()
                    .placeholder("搜索章节")
                    .w_fill();
                let mut active = current;
                let reveal = std::mem::take(&mut self.session.reveal_chapter);
                ui.scroll().fill().gap(4).children(|ui| {
                    let mut found = false;
                    for c in toc.iter() {
                        let n = c.chapter;
                        let title = c.title.as_str();
                        if !title.contains(self.session.filter.trim())
                            && !format!("{n:02}").contains(self.session.filter.trim())
                        {
                            continue;
                        }
                        found = true;
                        ui.key(n, |ui| {
                            let mut t = ui.theme();
                            t.muted = Color::hex(0xf3dfd0);
                            if current == n {
                                t.foreground = RUST;
                                t.muted_foreground = RUST;
                            }
                            ui.with_theme(t, |ui| {
                                let item =
                                    ui.sidebar_item(&mut active, n, format!("{n:02}    {title}"));
                                let item = if c.issues {
                                    item.badge("!")
                                } else if c.pending > 0 {
                                    item.badge(c.pending)
                                } else if c.signed {
                                    item.badge("✓")
                                } else {
                                    item
                                };
                                let response = item.response();
                                if reveal && n == current {
                                    ui.scroll_into_view(&response);
                                }
                            });
                        });
                    }
                    if !found {
                        info(ui, "没有匹配的章节");
                    }
                });
                if delete {
                    return self.begin_delete(None);
                }
                if add {
                    self.show(Panel::NewChapter)?;
                }
                if active != current {
                    self.select_chapter(active)?;
                }
                ui.separator();
                ui.row()
                    .w_fill()
                    .items_center()
                    .children(|ui| -> Result<()> {
                        if tool(ui, I::FolderOpen, "书库目录") {
                            open(&home)?;
                        }
                        ui.spacer();
                        if tool(ui, I::Download, "导出") {
                            self.save()?;
                            open(s(&self.request(json!({"op":"export"}))?["exported"]))?;
                        }
                        Ok(())
                    })
            });
        self.handle(r);
    }
    fn tabs(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let (current, toc) = {
            let snapshot = self.snapshot()?;
            let book = snapshot.require_book()?;
            (book.scope.chapter, book.toc.clone())
        };
        let pos = self
            .session
            .tabs
            .iter()
            .position(|n| *n == current)
            .unwrap_or(0);
        let visible = if ui.available_width() < 520. { 2 } else { 3 };
        let first = pos
            .saturating_sub(1)
            .min(self.session.tabs.len().saturating_sub(visible));
        let mut switch = None;
        let mut close = None;
        ui.row()
            .w_fill()
            .h(46)
            .items_center()
            .px(10)
            .gap(4)
            .bg(WASH)
            .children(|ui| {
                for &n in self.session.tabs.iter().skip(first).take(visible) {
                    let name = n
                        .checked_sub(1)
                        .and_then(|i| usize::try_from(i).ok())
                        .and_then(|i| toc.get(i))
                        .map(|c| c.title.as_str())
                        .unwrap_or_default();
                    let short = name.chars().take(4).collect::<String>();
                    ui.row()
                        .items_center()
                        .gap(0)
                        .rounded_md()
                        .bg(if current == n { PAPER } else { WASH })
                        .children(|ui| {
                            let tab = ui.button(format!("{n:02}  {short}")).small().tooltip(name);
                            if (if current == n {
                                tab.link()
                            } else {
                                tab.ghost()
                            })
                            .clicked()
                            {
                                switch = Some(n);
                            }
                            if self.session.tabs.len() > 1
                                && ui
                                    .button("关闭")
                                    .small()
                                    .icon(I::Close)
                                    .icon_only()
                                    .tooltip("关闭")
                                    .ghost()
                                    .clicked()
                            {
                                close = Some(n);
                            }
                        });
                }
                ui.spacer();
                if self.session.tabs.len() > visible {
                    let options: Vec<_> = self
                        .session
                        .tabs
                        .iter()
                        .map(|n| (*n, format!("第 {n} 章")))
                        .collect();
                    let mut val = current;
                    if ui.select(&mut val, &options).w(80).changed() {
                        switch = Some(val);
                    }
                }
            });
        if let Some(n) = close {
            if n == current {
                self.select_chapter(self.session.tabs[if pos == 0 { 1 } else { pos - 1 }])?;
            }
            self.session.tabs.retain(|v| *v != n);
        } else if let Some(n) = switch
            && n != current
        {
            self.select_chapter(n)?;
        }
        Ok(())
    }
    pub(super) fn editor(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let (current, signed, versions) = {
            let snapshot = self.snapshot()?;
            let book = snapshot.require_book()?;
            (book.scope.chapter, book.signed, book.versions.len())
        };
        ui.column().fill().gap(0).bg(PAPER).children(|ui| {
            if !self.session.focus {
                let r = self.tabs(ui);
                self.handle(r);
            }
            ui.column()
                .fill()
                .px(if self.session.focus { 120 } else { 32 })
                .py(16)
                .gap(14)
                .children(|ui| {
                    let n = current;
                    ui.row().items_center().w_fill().gap(8).children(|ui| {
                        ui.text(format!("第 {n:02} 章"))
                            .font_semibold()
                            .text_color(RUST);
                        ui.text(if self.session.dirty.is_some() {
                            "编辑中"
                        } else if signed {
                            "已定稿"
                        } else {
                            "草稿"
                        })
                        .muted()
                        .text_size(13);
                        ui.spacer();
                        for (field, text) in [
                            ("标题", &self.session.title),
                            ("正文", &self.session.body),
                        ] {
                            if ui.button(format!("复制{field}"))
                                .small()
                                .outline()
                                .disabled(text.trim().is_empty())
                                .clicked()
                            {
                                ui.copy_text(text.clone());
                                let status = if signed && self.session.dirty.is_none() {
                                    "已定稿"
                                } else {
                                    "未定稿"
                                };
                                self.notice = format!("已复制第 {n} 章{field} · {status}");
                            }
                        }
                        if icon(ui, I::Font, "调整正文字号") {
                            self.font = if self.font >= 22 { 16 } else { self.font + 2 };
                        }
                        if icon(
                            ui,
                            if self.session.focus {
                                I::Shrink
                            } else {
                                I::Expand
                            },
                            if self.session.focus {
                                "退出专注"
                            } else {
                                "专注写作"
                            },
                        ) {
                            self.session.focus = !self.session.focus;
                        }
                    });
                    let e = &mut self.session;
                    ui.key(e.generation, |ui| {
                        let mut changed = ui.with_theme(ui.theme().with_font_size(26.), |ui| {
                            ui.text_input(&mut e.title)
                                .unframed()
                                .w_fill()
                                .placeholder("章节标题")
                                .changed()
                        });
                        let quote = e.locate.take();
                        let body_hit = quote
                            .as_ref()
                            .and_then(|q| e.body.find(q).map(|i| i..i + q.len()));
                        ui.column()
                            .w_fill()
                            .rounded_lg()
                            .bg(WASH)
                            .px(14)
                            .py(8)
                            .gap(6)
                            .children(|ui| {
                                if ui
                                    .button("本章细纲")
                                    .ghost()
                                    .small()
                                    .icon(if e.expanded {
                                        I::ChevronDown
                                    } else {
                                        I::ChevronRight
                                    })
                                    .clicked()
                                {
                                    e.expanded = !e.expanded;
                                }
                                if e.expanded {
                                    let response = ui
                                        .textarea(&mut e.outline)
                                        .unframed()
                                        .w_fill()
                                        .h(58)
                                        .placeholder("这一章将发生什么？")
                                        .response();
                                    changed |= response.changed();
                                    if body_hit.is_none()
                                        && let Some(q) = &quote
                                        && let Some(i) = e.outline.find(q)
                                    {
                                        ui.focus(&response);
                                        ui.select_text(&response, i..i + q.len());
                                    }
                                }
                            });
                        ui.with_theme(ui.theme().with_font_size(self.font as f32), |ui| {
                            let response = ui
                                .textarea(&mut e.body)
                                .unframed()
                                .w_fill()
                                .h_fill()
                                .placeholder("从这里开始写作…")
                                .response();
                            if response.changed() {
                                changed = true;
                                e.count = count(&e.body);
                            }
                            if let Some(range) = body_hit {
                                ui.focus(&response);
                                ui.select_text(&response, range);
                            }
                        });
                        if changed {
                            e.failed = false;
                            e.dirty = Some(Instant::now());
                        }
                    });
                    ui.separator();
                    ui.row().w_fill().items_center().gap(10).children(|ui| {
                        ui.text(format!(
                            "{} 字    ·    {} 段",
                            e.count,
                            e.body.lines().filter(|p| !p.trim().is_empty()).count()
                        ))
                        .muted()
                        .text_size(13);
                        ui.spacer();
                        ui.text(format!("{} px     ·     版本 {}", self.font, versions))
                            .muted()
                            .text_size(13);
                    });
                });
        });
        Ok(())
    }
    pub(super) fn reports(&mut self, ui: &mut Ui<'_>) {
        let r = ui
            .column()
            .fill()
            .p(18)
            .gap(14)
            .bg(PAPER)
            .children(|ui| -> Result<()> {
                let scope=self.scope()?;
                ui.row().w_fill().items_center().children(|ui| {
                    ui.text("Agent 协作").font_semibold().text_size(18);
                    ui.spacer();
                    if icon(ui, I::Refresh, "刷新报告") {
                        let r = self.select_chapter(scope.chapter);
                        self.handle(r);
                    }
                });
                let snapshot=Snapshot::with_lists(&self.state,Some(&self.lists))?;
                let book=snapshot.require_book()?;
                let (candidates,pre,post,expired_pre,expired_post)=(&book.candidates,book.pre,book.post,book.expired_pre,book.expired_post);
                ui.row().w_fill().gap(6).children(|ui| {
                    for (v, label) in [
                        (false, "校验报告".into()),
                        (true, format!("候选稿  {}", candidates.len())),
                    ] {
                        let tab = ui.button(label).w_fill();
                        if (if self.session.proposals == v {
                            tab.primary()
                        } else {
                            tab.ghost()
                        })
                        .clicked()
                        {
                            self.session.proposals = v;
                        }
                    }
                });
                let mut action = None;
                let mut retry = None;
                #[cfg(unix)]
                let mut revision = None;
                ui.scroll().fill().gap(14).children(|ui| {
                    if self.session.proposals {
                        if candidates.is_empty() {
                            info(
                                ui,
                                "暂无候选稿。从「自动创作」或「外部协作」生成候选后，可在这里预览和采纳新稿。",
                            );
                        }
                        for c in candidates.iter().rev() {
                            let id = c.id;
                            let stale = c.stale(scope);
                            let label = |name: &str| {
                                if candidates.len() > 1 {
                                    format!("{name} #{id}")
                                } else {
                                    name.to_string()
                                }
                            };
                            ui.text(format!("稿件 #{id}   ·   {}", c.agent))
                                .font_semibold()
                                .w_fill();
                            let busy = self.worker.is_some() || self.session.dirty.is_some();
                            let needs_pre = pre.is_empty() || blocked_records(pre);
                            if book.signed {
                                info(ui, "已定稿，仍可采纳。原稿可从版本历史恢复。");
                            }
                            if self.session.dirty.is_some() {
                                info(ui, "请先保存修改，再核对候选稿版本。");
                            }
                            if stale {
                                info(ui, "候选稿已过期。预览对比后可用原文重新提交，替换旧编号并清空旧复核。");
                            }
                            if needs_pre {
                                info(ui, if blocked_records(pre) { "细纲有硬冲突，请修改后重新预检。" } else { "缺少当前版本的细纲预检。" });
                                if ui.button("打开细纲预检").disabled(busy).clicked() {
                                    retry = Some(None);
                                }
                            } else if stale {
                                if ui.button("重新提交").aria_label(label("重新提交")).disabled(busy).clicked() {
                                    action = Some(("resubmit", id));
                                }
                            } else if c.reviews.is_empty() {
                                info(ui, "缺少候选稿写后校验，请点击「复核」。");
                            } else if c.blocked() {
                                info(ui, "复核有硬冲突，请修订后重新提交。");
                            } else {
                                info(ui, "采纳将取消本章及后续定稿，其他候选和校验将过期。");
                            }
                            #[cfg(unix)]
                            if !stale
                                && c.blocked()
                                && ui
                                    .button("按报告修订")
                                    .aria_label(label("按报告修订"))
                                    .outline()
                                    .disabled(self.worker.is_some())
                                    .clicked()
                            {
                                revision = Some(id);
                            }
                            ui.row().gap(4).children(|ui| {
                                if ui
                                    .button("预览")
                                    .aria_label(label("预览"))
                                    .small()
                                    .outline()
                                    .clicked()
                                {
                                    action = Some(("preview", id));
                                }
                                if ui
                                    .button("采纳")
                                    .aria_label(label("采纳"))
                                    .primary()
                                    .small()
                                    .disabled(!c.can_accept(self.session.dirty.is_some()))
                                    .clicked()
                                {
                                    action = Some(("apply", id));
                                }
                                if ui
                                    .button("复核")
                                    .aria_label(label("复核"))
                                    .small()
                                    .disabled(stale || busy || needs_pre)
                                    .clicked()
                                {
                                    retry = Some(Some(id));
                                }
                                if ui
                                    .button("忽略")
                                    .aria_label(label("忽略"))
                                    .small()
                                    .ghost()
                                    .clicked()
                                {
                                    action = Some(("dismiss", id));
                                }
                            });
                            issue_cards(ui, &c.reviews, None);
                            ui.separator();
                        }
                    } else {
                        for (title, data, expired) in [
                            ("细纲预检", pre, expired_pre),
                            ("正文连续性", post, expired_post),
                        ] {
                            let (label, color) = if blocked_records(data) {
                                ("有冲突", RUST)
                            } else if !expired.is_empty() {
                                ("已过期", RUST)
                            } else if data.is_empty() {
                                ("待校验", Color::hex(0x867f72))
                            } else {
                                ("已通过", GREEN)
                            };
                            ui.row().w_fill().items_center().children(|ui| {
                                ui.text(title).font_semibold();
                                ui.spacer();
                                ui.text(label).text_size(13).text_color(color);
                            });
                            if let Some(record) = data.last() {
                                info(ui, s(&record["agent"]));
                            }
                        }
                        ui.separator();
                        for (title, records) in [
                            ("细纲预检", expired_pre),
                            ("正文连续性", expired_post),
                        ] {
                            if !records.is_empty() {
                                info(ui, format!("{title} · 上次报告已过期"));
                                if blocked_records(records) {
                                    info(ui, "仍有硬冲突，请修订本章或重新校验后定稿。");
                                }
                                issue_cards(ui, records, None);
                            }
                        }
                        if pre.is_empty()
                            && post.is_empty()
                            && expired_pre.is_empty()
                            && expired_post.is_empty()
                        {
                            info(
                                ui,
                                "可从「自动创作」运行校验，对照故事设定、前后章检查。手写正文也可以直接定稿。",
                            );
                        }
                        for records in [post, pre] {
                            if let Some(q) =
                                issue_cards(ui, records, Some(&self.session))
                            {
                                self.session.locate = Some(q);
                                self.session.expanded = true;
                                ui.request_repaint();
                            }
                        }
                    }
                });
                if let Some((op, id)) = action {
                    self.save()?;
                    let req = json!({"op":op,"proposal":id});
                    if op == "preview" {
                        self.form.preview = self.request(req)?;
                        self.form.diff = draft_diff::Preview::new(&self.session.body, s(&self.form.preview["body"]));
                        self.panel = Some(Panel::CandidatePreview);
                    } else {
                        self.change(req)?;
                        if op == "resubmit" {
                            self.session.proposals = true;
                            self.notice = "已重新提交，请复核新候选稿。".into();
                        } else if op == "apply" {
                            self.notice = "已采纳，原稿可从版本历史恢复。本章及后续章节需重新定稿，其他候选需重新提交并校验。".into();
                            self.session.proposals = false;
                        }
                    }
                }
                #[cfg(unix)]
                if let Some(id) = revision {
                    self.show(Panel::ChapterTask)?;
                    self.form.chapter_task.selected = Some(id);
                }
                if let Some(id) = retry {
                    self.show(Panel::LocalAgent)?;
                    self.form.agent.proposal = id;
                }
                if self.worker.is_some() {
                    self.task_controls(ui);
                }
                let (signed, can_finalize) = {
                    let snapshot = self.snapshot()?;
                    let book = snapshot.require_book()?;
                    (book.signed, book.can_finalize(self.session.dirty.is_some()))
                };
                if ui
                    .button(if signed { "已定稿" } else { "确认定稿" })
                    .icon(I::Check)
                    .w_fill()
                    .primary()
                    .disabled(!can_finalize)
                    .clicked()
                {
                    self.change(json!({"op":"approve"}))?;
                }
                Ok(())
            });
        self.handle(r);
    }
}
