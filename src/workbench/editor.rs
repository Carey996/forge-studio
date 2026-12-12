use super::*;
const RUST: Color = Color::hex(0xb44e29);
const GREEN: Color = Color::hex(0x357568);
const PAPER: Color = Color::hex(0xfffefa);
const WASH: Color = Color::hex(0xf5f4ef);

fn issue_cards(ui: &mut Ui<'_>, records: &Value, editor: Option<&Editor>) -> Option<String> {
    let mut locate = None;
    for r in list(records) {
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
                        self.show("新建作品")?;
                    }
                    if ui
                        .button("导入书稿")
                        .icon(I::FolderOpen)
                        .outline()
                        .large()
                        .clicked()
                    {
                        self.show("导入书稿")?;
                    }
                    Ok(())
                })?;
                ui.spacer();
                ui.text(format!("本地书库   ·   {}", s(&self.state["home"])))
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
                    self.show("我的书库")?;
                }
                if tool(ui, I::Layers, "故事设定") {
                    self.show("故事设定")?;
                }
                if tool(ui, I::History, "版本记录") {
                    self.show("版本记录")?;
                }
                if tool(ui, I::Send, "投稿") {
                    self.show("投稿")?;
                }
                ui.spacer();
                if ui
                    .button(if self.edit.failed {
                        "保存失败"
                    } else if self.edit.dirty.is_some() {
                        "待保存"
                    } else {
                        "已保存到本地"
                    })
                    .ghost()
                    .small()
                    .icon(if self.edit.dirty.is_some() {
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
                    self.show("云文档")?;
                }
                if ui.button("MCP 接入").outline().icon(I::Link).clicked() {
                    self.show("MCP 接入")?;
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
                ui.image(&self.cover)
                    .size(self.left - 32., (self.left - 32.) * 0.5375);
                let toc = list(&self.state["toc"]);
                ui.text(s(&self.state["name"]))
                    .w_fill()
                    .truncate()
                    .font_semibold()
                    .text_size(20);
                info(
                    ui,
                    format!(
                        "共 {} 章    ·    {} 字",
                        toc.len(),
                        toc.iter().map(|v| num(&v["count"])).sum::<u64>()
                    ),
                );
                ui.separator();
                for row in [
                    [
                        (PLANNING, "选题定位、剧情设计与连载计划"),
                        (RESEARCH, "来源笔记、事实核验与同类作品分析"),
                    ],
                    [
                        ("作品资料", "全部资料、人物设定与分卷大纲"),
                        ("工作区", "绑定本地文件夹，设置外部 Agent 的工作目录"),
                    ],
                ] {
                    let panel = ui.row().w_fill().gap(6).children(|ui| {
                        let mut selected = None;
                        for (name, hint) in row {
                            if ui
                                .button(name)
                                .small()
                                .outline()
                                .w_fill()
                                .tooltip(hint)
                                .clicked()
                            {
                                selected = Some(name);
                            }
                        }
                        selected
                    });
                    if let Some(panel) = panel {
                        return self.show(panel);
                    }
                }
                let add = ui.row().w_fill().items_center().children(|ui| {
                    ui.text("章节目录").font_semibold();
                    ui.spacer();
                    ui.button("新章").icon(I::Plus).small().outline().clicked()
                });
                ui.text_input(&mut self.filter)
                    .icon(I::Search)
                    .clearable()
                    .placeholder("搜索章节")
                    .w_fill();
                let current = num(&self.state["chapter"]);
                let mut active = current;
                let reveal = std::mem::take(&mut self.reveal_chapter);
                ui.scroll().fill().gap(4).children(|ui| {
                    let mut found = false;
                    for c in toc {
                        let n = num(&c["chapter"]);
                        let title = s(&c["title"]);
                        if !title.contains(self.filter.trim())
                            && !format!("{n:02}").contains(self.filter.trim())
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
                                let item = if c["issues"] == true {
                                    item.badge("!")
                                } else if num(&c["pending"]) > 0 {
                                    item.badge(num(&c["pending"]))
                                } else if c["signed"] == true {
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
                if add {
                    self.show("新建章节")?;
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
                            open(s(&self.state["home"]))?;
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
        let current = num(&self.state["chapter"]);
        let pos = self.tabs.iter().position(|n| *n == current).unwrap_or(0);
        let visible = if ui.available_width() < 520. { 2 } else { 3 };
        let first = pos
            .saturating_sub(1)
            .min(self.tabs.len().saturating_sub(visible));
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
                for &n in self.tabs.iter().skip(first).take(visible) {
                    let name = s(&self.state["toc"][n as usize - 1]["title"]);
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
                            if self.tabs.len() > 1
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
                if self.tabs.len() > visible {
                    let options: Vec<_> = self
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
                self.select_chapter(self.tabs[if pos == 0 { 1 } else { pos - 1 }])?;
            }
            self.tabs.retain(|v| *v != n);
        } else if let Some(n) = switch
            && n != current
        {
            self.select_chapter(n)?;
        }
        Ok(())
    }
    pub(super) fn editor(&mut self, ui: &mut Ui<'_>) {
        ui.column().fill().gap(0).bg(PAPER).children(|ui| {
            if !self.focus {
                let r = self.tabs(ui);
                self.handle(r);
            }
            ui.column()
                .fill()
                .px(if self.focus { 120 } else { 32 })
                .py(16)
                .gap(14)
                .children(|ui| {
                    let n = num(&self.state["chapter"]);
                    ui.row().items_center().w_fill().gap(8).children(|ui| {
                        ui.text(format!("第 {n:02} 章"))
                            .font_semibold()
                            .text_color(RUST);
                        ui.text(if self.edit.dirty.is_some() {
                            "编辑中"
                        } else if self.state["signed"] == true {
                            "已定稿"
                        } else {
                            "草稿"
                        })
                        .muted()
                        .text_size(13);
                        ui.spacer();
                        if icon(ui, I::Font, "调整正文字号") {
                            self.font = if self.font >= 22 { 16 } else { self.font + 2 };
                        }
                        if icon(
                            ui,
                            if self.focus { I::Shrink } else { I::Expand },
                            if self.focus {
                                "退出专注"
                            } else {
                                "专注写作"
                            },
                        ) {
                            self.focus = !self.focus;
                        }
                    });
                    let e = &mut self.edit;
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
                                    .icon(if self.expanded {
                                        I::ChevronDown
                                    } else {
                                        I::ChevronRight
                                    })
                                    .clicked()
                                {
                                    self.expanded = !self.expanded;
                                }
                                if self.expanded {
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
                        ui.text(format!(
                            "{} px     ·     版本 {}",
                            self.font,
                            list(&self.state["versions"]).len()
                        ))
                        .muted()
                        .text_size(13);
                    });
                });
        });
    }
    pub(super) fn reports(&mut self, ui: &mut Ui<'_>) {
        let r=ui.column().fill().p(18).gap(14).bg(PAPER).children(|ui|->Result<()>{
            ui.row().w_fill().items_center().children(|ui|{
                ui.text("Agent 协作").font_semibold().text_size(18);ui.spacer();
                if ui.button("调度台").small().outline().clicked(){let r=self.show("调度台");self.handle(r);}
                if icon(ui,I::Refresh,"刷新报告"){let r=self.select_chapter(num(&self.state["chapter"]));self.handle(r);}
            });
            let candidates=list(&self.state["candidates"]);
            ui.row().w_fill().gap(6).children(|ui|{
                for (v,label) in [(false,"校验报告".into()),(true,format!("候选稿  {}",candidates.len()))]{
                    let tab=ui.button(label).w_fill();
                    if (if self.proposals==v{tab.primary()}else{tab.ghost()}).clicked(){self.proposals=v;}
                }
            });
            let mut action=None;
            let mut retry=None;
            ui.scroll().fill().gap(14).children(|ui|{
                if self.proposals{
                    if candidates.is_empty(){info(ui,"暂无候选稿。运行本地 Agent 或接入外部写作 Agent 后，可在这里预览和采纳新稿。");}
                    for c in candidates.iter().rev(){
                        let id=num(&c["id"]);let reviews=&c["reviews"];
                        let stale=c["epoch"]!=self.state["epoch"];
                        ui.text(format!("稿件 #{id}   ·   {}",s(&c["agent"]))).font_semibold().w_fill();
                        if stale{info(ui,"基准稿已更新，仅供预览");}
                        else if list(reviews).is_empty(){info(ui,"等待复核");}
                        issue_cards(ui,reviews,None);
                        ui.row().gap(4).children(|ui|{
                            if ui.button("预览").small().outline().clicked(){action=Some(("preview",id));}
                            if ui.button("采纳").primary().small().disabled(stale||blocked(reviews)||list(reviews).is_empty()||blocked(&self.state["pre"])).clicked(){action=Some(("apply",id));}
                            if ui.button("复核").small().disabled(stale||self.worker.is_some()).clicked(){retry=Some(id);}
                            if ui.button("忽略").small().ghost().clicked(){action=Some(("dismiss",id));}
                        });
                        ui.separator();
                    }
                }else{
                    for (k,t) in [("pre","细纲预检"),("post","正文连续性")]{
                        let data=&self.state[k];
                        let (label,color)=if blocked(data){("有冲突",RUST)}else if list(data).is_empty(){("待校验",Color::hex(0x867f72))}else{("已通过",GREEN)};
                        ui.row().w_fill().items_center().children(|ui|{
                            ui.text(t).font_semibold();ui.spacer();ui.text(label).text_size(13).text_color(color);
                        });
                        if let Some(record)=list(data).last(){info(ui,s(&record["agent"]));}
                    }
                    ui.separator();
                    if list(&self.state["pre"]).is_empty()&&list(&self.state["post"]).is_empty(){info(ui,"可让本地 Agent 对照故事设定、前后章进行校验。手写正文也可以直接定稿。");}
                    for k in ["post","pre"]{
                        if let Some(q)=issue_cards(ui,&self.state[k],Some(&self.edit)){self.edit.locate=Some(q);self.expanded=true;ui.request_repaint();}
                    }
                }
            });
            if let Some((op,id))=action{
                self.save()?;
                let req=json!({"op":op,"proposal":id});
                if op=="preview"{self.form.preview=self.request(req)?;self.panel="候选稿预览";}
                else{self.change(req)?;if op=="apply"{self.proposals=false;}}
            }
            if let Some(id)=retry{self.show("本地 Agent")?;self.form.proposal=Some(id);}
            if !self.progress.is_empty(){info(ui,&self.progress);}
            if let Some(cancel)=&self.worker{
                if ui.button("停止任务").danger().w_fill().clicked(){cancel.store(true,Ordering::Relaxed);}
            }else if ui.button("本地 Agent").icon(I::Cpu).outline().w_fill().clicked(){self.show("本地 Agent")?;}
            let signed=self.state["signed"]==true;
            if ui.button(if signed{"已定稿"}else{"确认定稿"}).icon(I::Check).w_fill().primary()
            .disabled(signed||self.edit.dirty.is_some()||self.edit.count==0||blocked(&self.state["pre"])||blocked(&self.state["post"])).clicked(){self.change(json!({"op":"approve"}))?;}
            Ok(())
        });
        self.handle(r);
    }
}
