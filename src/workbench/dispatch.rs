use super::agents::AgentForm;
use super::*;
use forge_studio::{
    flow::{Plan, ROLES, Run, Slot, Stage, Suggestion, Team},
    store::Store,
};
use std::path::Path;

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Flow,
    Team,
    History,
}
pub(super) struct Desk {
    saved: (Plan, Team),
    plan: Plan,
    pub(super) team: Team,
    page: Page,
    history: Vec<Run>,
    selected: usize,
    output: Option<usize>,
    resume: Option<String>,
}
impl Desk {
    pub fn load(root: &Path, book: u64, f: &AgentForm) -> Result<Self> {
        let store = Store::open(root)?;
        let (plan, team) = store.workflow(book)?.unwrap_or_else(|| {
            let mut team = Team::new();
            for (id, _) in ROLES {
                let (cli, model) = match id {
                    "writer" => (&f.writer, &f.writer_model),
                    "secondary" => (&f.secondary, &f.secondary_model),
                    _ => (&f.reviewer, &f.review_model),
                };
                team.insert(
                    id.into(),
                    Slot {
                        cli: cli.clone(),
                        model: model.clone(),
                    },
                );
            }
            (
                Plan {
                    research: true,
                    planning: true,
                    write: true,
                    pause: true,
                    parallel: f.parallel,
                    ..Plan::default()
                },
                team,
            )
        });
        Ok(Self {
            saved: (plan.clone(), team.clone()),
            plan,
            team,
            page: Page::Flow,
            history: store.tasks(book)?,
            selected: 0,
            output: None,
            resume: None,
        })
    }
    pub(super) fn dirty(&self) -> bool {
        self.saved.0 != self.plan || self.saved.1 != self.team
    }
    fn remember(&mut self) {
        self.saved = (self.plan.clone(), self.team.clone());
    }
    fn request(
        &self,
        plan: &Plan,
        completed: usize,
        clients: &[(String, String)],
    ) -> Result<Value> {
        let mut req = json!({"task":"flow","flow":plan,"resume":self.resume});
        for (key, label) in ROLES {
            if plan.roles(completed).contains(&key) {
                ensure!(
                    self.team
                        .get(key)
                        .is_some_and(|slot| clients.iter().any(|(id, _)| *id == slot.cli)),
                    "请在角色分工中选择{label}"
                );
            }
            if let Some(slot) = self.team.get(key) {
                req[key] = json!(slot);
            }
        }
        Ok(req)
    }
    pub fn refresh(&mut self, root: &Path, book: u64) -> Result<()> {
        self.history = Store::open(root)?.tasks(book)?;
        self.selected = 0;
        self.output = None;
        self.resume = None;
        self.plan.advise = false;
        self.page = Page::History;
        Ok(())
    }
    fn configure(&mut self, ui: &mut Ui<'_>) {
        if self.resume.is_some() {
            info(
                ui,
                "沿用原任务的目标和已完成成果。可调整后续角色，继续时会新建一条运行记录。",
            );
            if ui.button("改为新任务").outline().clicked() {
                self.resume = None;
                self.plan.advise = false;
            }
        } else {
            ui.textarea(&mut self.plan.goal)
                .w_fill()
                .h(84)
                .aria_label("任务要求")
                .placeholder("本章目标、待调查的问题、希望保留的细节…");
            ui.row().gap(14).items_center().children(|ui| {
                ui.checkbox(&mut self.plan.research, "调研");
                ui.checkbox(&mut self.plan.planning, "策划");
                ui.checkbox(&mut self.plan.write, "写作与复核");
                if self.plan.planning && self.plan.research {
                    ui.checkbox(&mut self.plan.reverse, "先策划后调研");
                }
            });
            if self.plan.write {
                ui.row().gap(14).children(|ui| {
                    ui.checkbox(&mut self.plan.parallel, "并行校验");
                    ui.checkbox(&mut self.plan.revise, "有问题时修订一次");
                    if self.plan.research || self.plan.planning {
                        ui.checkbox(&mut self.plan.pause, "写作前暂停确认");
                    }
                });
            }
        }
        let path = self
            .plan
            .steps()
            .into_iter()
            .map(Stage::label)
            .collect::<Vec<_>>()
            .join("  →  ");
        ui.column()
            .w_fill()
            .gap(8)
            .rounded_lg()
            .p(14)
            .bg(Color::hex(0xf5f4ef))
            .children(|ui| {
                ui.text(if path.is_empty() {
                    "请选择步骤"
                } else {
                    &path
                })
                .font_semibold()
                .w_fill();
                info(
                    ui,
                    "模型成果在任务中心预览。写稿需要本章细纲，通过校验后仍由你决定是否采纳。",
                );
            });
    }
    fn assignment(
        &mut self,
        ui: &mut Ui<'_>,
        clients: &[(String, String)],
        profiles: &[forge_studio::api::Profile],
    ) -> Option<&'static str> {
        let mut pick = None;
        let mut choices = clients.to_vec();
        choices.retain(|(id, _)| !id.starts_with("api:") || profiles.iter().any(|p| p.id == *id));
        choices.insert(0, (String::new(), "请选择 Agent".into()));
        for (key, label) in ROLES {
            let slot = self.team.entry(key.into()).or_default();
            if !choices.iter().any(|(v, _)| *v == slot.cli) {
                slot.cli.clear();
                slot.model.clear();
            }
            ui.key(key, |ui| {
                ui.row().gap(10).items_center().w_fill().children(|ui| {
                    ui.text(label).w(90).font_semibold();
                    if ui.select(&mut slot.cli, &choices).w(235).changed() {
                        slot.model.clear();
                    }
                    if profiles.iter().any(|p| p.id == slot.cli && p.a2a) {
                        slot.model.clear();
                        ui.text("由远端 Agent 选择模型").muted();
                    } else {
                        ui.text_input(&mut slot.model)
                            .w_fill()
                            .aria_label(format!("{label}模型"))
                            .placeholder("留空使用默认模型");
                        if ui
                            .button("选模型")
                            .outline()
                            .disabled(slot.cli.is_empty())
                            .clicked()
                        {
                            pick = Some(key);
                        }
                    }
                });
            });
        }
        info(
            ui,
            "规则调度由本机执行。选择总编后可先请它建议顺序与分工，确认后再运行。第二校验员仅在并行校验时启用。",
        );
        pick
    }
}

impl Studio {
    pub(super) fn dispatch(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let (book, chapter, name, has_outline) = {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let current = snapshot.require_book()?;
            (
                current.scope.book,
                current.scope.chapter,
                current.name.to_owned(),
                !current.draft.outline.trim().is_empty(),
            )
        };
        if self.worker.is_some() {
            self.task_controls(ui);
            return Ok(());
        }
        let f = &mut self.form;
        let d = f.desk.as_mut().context("请重新打开调度台")?;
        let mut manage = false;
        ui.row().w_fill().gap(6).items_center().children(|ui| {
            for (page, label) in [
                (Page::Flow, "工作流"),
                (Page::Team, "角色分工"),
                (Page::History, "任务中心"),
            ] {
                let b = ui.button(label);
                if (if d.page == page {
                    b.primary()
                } else {
                    b.ghost()
                })
                .clicked()
                {
                    d.page = page;
                }
            }
            ui.spacer();
            manage = ui
                .button("打开 Agent 管理")
                .outline()
                .icon(I::Settings)
                .clicked();
        });
        if manage {
            self.form.return_panel = Some(Panel::Dispatch);
            self.panel = Some(Panel::ApiManager);
            return Ok(());
        }
        if d.page == Page::History {
            return self.history_ui(ui);
        }
        ui.text(format!("《{name}》 · 第 {chapter} 章"))
            .font_semibold()
            .text_size(17)
            .truncate()
            .w_fill();
        let completed = d
            .resume
            .as_ref()
            .and_then(|id| d.history.iter().find(|r| &r.id == id))
            .map_or(0, |r| r.outputs.len());
        let mut launch = false;
        let mut advise = false;
        if d.page == Page::Team {
            if let Some(role) = d.assignment(ui, &f.agent.clients, &f.agent.profiles) {
                let slot = &d.team[role];
                f.agent.picker = Some(models::Picker::start(
                    role,
                    &slot.cli,
                    &slot.model,
                    &f.agent.profiles,
                )?);
                self.error.clear();
            }
        } else {
            d.configure(ui);
            let mut assigned = vec![];
            for key in d
                .plan
                .roles(completed)
                .into_iter()
                .chain(d.resume.is_none().then_some("director"))
            {
                let name = d
                    .team
                    .get(key)
                    .and_then(|slot| f.agent.clients.iter().find(|(v, _)| v == &slot.cli))
                    .map(|(_, s)| s.as_str())
                    .unwrap_or("未分配");
                let label = ROLES.iter().find(|(k, _)| *k == key).unwrap().1;
                assigned.push(format!("{label} · {name}"));
            }
            info(ui, assigned.join("    "));
        }
        ui.separator();
        info(
            ui,
            "所选服务会收到本章、前后章片段、设定和已授权资料。步骤间共享本次成果，可能消耗额度。调研能否联网取决于远端服务。",
        );
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .children(|ui| -> Result<()> {
                if ui.button("保存工作流").outline().clicked() {
                    let mut saved = d.plan.clone();
                    saved.advise = false;
                    Store::open(&self.root)?.save_workflow(book, &saved, &d.team)?;
                    d.remember();
                    self.notice = "已保存本书的工作流与分工".into();
                }
                ui.spacer();
                if d.resume.is_none() {
                    advise = ui.button("请总编建议").outline().clicked();
                }
                launch = ui
                    .button(if d.resume.is_some() {
                        "继续执行"
                    } else {
                        "开始执行"
                    })
                    .primary()
                    .icon(I::Play)
                    .disabled(d.plan.steps().is_empty())
                    .clicked();
                Ok(())
            })?;
        if launch || advise {
            let mut plan = d.plan.clone();
            plan.advise = advise || (d.resume.is_some() && plan.advise);
            if plan.write && !plan.advise {
                ensure!(has_outline, "请先填写本章细纲，或只运行调研与策划");
            }
            let req = d.request(&plan, completed, &f.agent.clients)?;
            let saved = !plan.advise && d.resume.is_none();
            self.run_agent(req)?;
            if saved && let Some(d) = &mut self.form.desk {
                d.remember();
            }
        }
        Ok(())
    }
    fn history_ui(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let (current_chapter, current_epoch) = {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let book = snapshot.require_book()?;
            (book.scope.chapter, book.scope.epoch)
        };
        let d = self.form.desk.as_mut().unwrap();
        if d.history.is_empty() {
            info(ui, "本书还没有调度记录。从工作流选择调研、策划或写作开始。");
            return Ok(());
        }
        let titles = d
            .history
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let status = match r.status.as_str() {
                    "paused" => "等待确认",
                    "done" => "已完成",
                    "blocked" => "有冲突",
                    "failed" => "失败",
                    "stopped" => "已停止",
                    _ => "进行中或中断",
                };
                (
                    i,
                    format!(
                        "{}  ·  第 {} 章  ·  {status}  ·  {} 步",
                        panels::date(&json!(r.at)),
                        r.chapter,
                        r.outputs.len()
                    ),
                )
            })
            .collect::<Vec<_>>();
        if ui.select(&mut d.selected, &titles).w_fill().changed() {
            d.output = None;
        }
        let r = &mut d.history[d.selected];
        if !r.plan.goal.is_empty() {
            ui.text(&r.plan.goal).w_fill().font_semibold();
        }
        info(ui, &r.note);
        if let Some(p) = &r.partial {
            info(
                ui,
                format!(
                    "已暂存 {} 的报告。继续时沿用相同分工，可只重试另一位校验员。",
                    p.agent
                ),
            );
        }
        let current = r.chapter as u64 == current_chapter && r.epoch == current_epoch;
        if !current {
            info(ui, "其他章节或旧版本的记录，只供查阅。");
        }
        if current
            && matches!(r.status.as_str(), "paused" | "failed" | "stopped")
            && let Some(next) = r.next()
            && ui
                .button(format!("从「{}」继续 · 可更换 Agent", next.label()))
                .primary()
                .clicked()
        {
            d.resume = Some(r.id.clone());
            d.team = r.team.clone();
            d.plan = r.plan.clone();
            d.page = Page::Team;
            return Ok(());
        }
        for (i, o) in r.outputs.iter().enumerate() {
            ui.key(i, |ui| {
                ui.row().items_center().w_fill().gap(8).children(|ui| {
                    ui.text(format!("{:02}   {}", i + 1, o.stage.label()))
                        .w(130)
                        .font_semibold();
                    ui.text(&o.agent).truncate().w_fill().muted();
                    ui.text(panels::date(&json!(o.at))).text_size(12).muted();
                    if ui
                        .button(if d.output == Some(i) {
                            "收起"
                        } else {
                            "查看成果"
                        })
                        .small()
                        .outline()
                        .clicked()
                    {
                        d.output = if d.output == Some(i) { None } else { Some(i) };
                    }
                });
            });
        }
        if let Some(index) = d.output {
            let o = &mut r.outputs[index];
            let mut adopt = false;
            if o.stage == Stage::Direct {
                let suggestion = Suggestion::parse(&o.text, &r.team)?;
                ui.text(&suggestion.reason).w_fill();
                let mut plan = r.plan.clone();
                plan.advise = false;
                plan.write = true;
                plan.research = suggestion.research;
                plan.planning = suggestion.planning;
                plan.reverse = suggestion.reverse;
                plan.revise = suggestion.revise;
                info(
                    ui,
                    plan.steps()
                        .into_iter()
                        .map(Stage::label)
                        .collect::<Vec<_>>()
                        .join(" → "),
                );
                let mut team = r.team.clone();
                for (role, source) in suggestion.assign {
                    let label = |k: &str| {
                        ROLES
                            .iter()
                            .find(|(id, _)| *id == k)
                            .map(|(_, l)| *l)
                            .unwrap_or("未知角色")
                    };
                    info(ui, format!("{}沿用{}的服务", label(&role), label(&source)));
                    team.insert(role, r.team[&source].clone());
                }
                if current && ui.button("应用建议并检查分工").primary().clicked() {
                    d.plan = plan;
                    d.team = team;
                    d.resume = None;
                    d.page = Page::Team;
                }
                return Ok(());
            }
            if current && matches!(o.stage, Stage::Research | Stage::Plan) {
                adopt = ui.button("转为个人文档草稿").outline().clicked();
            }
            if let Some(id) = o.proposal {
                info(ui, format!("候选稿 #{id} · 在右侧候选稿列表采纳或搁置"));
            }
            ui.key((&r.id, index), |ui| {
                ui.textarea(&mut o.text)
                    .read_only()
                    .aria_label("任务成果")
                    .w_fill()
                    .h(270);
            });
            if adopt {
                let (kind, panel) = if o.stage == Stage::Research {
                    (RESEARCH, Panel::Research)
                } else {
                    (PLANNING, Panel::Planning)
                };
                let title = format!("第 {} 章 · {kind}", r.chapter);
                let text = o.text.clone();
                // The draft is a child of history. Keep unsaved assignments and the selected output.
                self.materials = materials::Library::for_panel(panel);
                self.materials.generated(title, text);
                self.form.return_panel = Some(Panel::Dispatch);
                self.panel = Some(panel);
                self.error.clear();
            }
        }
        Ok(())
    }
}
