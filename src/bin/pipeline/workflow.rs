use super::*;
use forge_studio::flow::{Run, Stage, Suggestion};
use std::collections::BTreeMap;

fn save(run: &Run) -> Result<()> {
    let store = Store::open(&default_root()?)?;
    store.read(run.book)?.expect(run.epoch)?;
    store.checkpoint(run)
}

pub(super) fn execute(
    mut run: Run,
    mut routes: Routes,
    client: &Client,
    workspace: Option<&Path>,
) -> Result<()> {
    save(&run)?;
    let mut models = BTreeMap::new();
    let mut judges = None;
    for role in run.plan.roles(run.outputs.len()) {
        match role {
            "reviewer" => judges = Some(Reviewers::load(&mut routes, workspace)?),
            "secondary" => (),
            _ => {
                models.insert(
                    role,
                    Model::load(&role.to_ascii_uppercase(), &mut routes, workspace)?,
                );
            }
        }
    }
    let (book, n, epoch) = (run.book, run.chapter, run.epoch);
    let mut proposal = run.outputs.iter().rev().find_map(|o| o.proposal);
    while let Some(stage) = run.next() {
        use Stage::*;
        ensure!(!stopped(), "任务已停止");
        let ctx = with_engine(book, Role::Reviewer, |e| e.context(book, n, proposal))?;
        ensure!(ctx.epoch == epoch, "书稿已变化，请重新启动工作流");
        if run.plan.write && !run.plan.advise {
            ensure!(!ctx.current.outline.trim().is_empty(), "请先填写本章细纲");
        }
        let mut data = json!({
            "goal":run.plan.goal,"name":ctx.name,"lore":ctx.lore,"plan":ctx.plan,"chapter":n,
            "materials":ctx.materials,"related":ctx.related,"neighbors":ctx.neighbors,
            "current":ctx.current,"toc":ctx.toc
        });
        for o in &run.outputs {
            match o.stage {
                Research => data["research"] = json!(o.text),
                Plan => data["planning"] = json!(o.text),
                _ => (),
            }
        }
        let step = run.outputs.len() + 1;
        let label = stage.label();
        let progress =
            |agent: &str| eprintln!("{step}/{} · {label} · {agent}", run.plan.steps().len());
        let mut done = false;
        match stage {
            Pre | Post | Verify => {
                let judge = judges.as_ref().context("缺少校验员")?;
                progress(&judge.label);
                let target = if stage == Pre {
                    ReviewTarget::Outline
                } else {
                    data["candidate"] = json!(ctx.candidate.context("未找到候选稿")?);
                    ReviewTarget::Proposal(proposal.context("缺少候选稿编号")?)
                };
                let reviews = judge.run_cached(client, &data, stage != Pre, &mut run.partial);
                if reviews.is_err() && run.partial.is_some() {
                    save(&run)?;
                }
                let reports = reviews?;
                let block = reports
                    .iter()
                    .flat_map(|(_, r)| &r.issues)
                    .any(|i| i.level == Level::Block);
                let issues = reports.iter().any(|(_, r)| !r.issues.is_empty());
                let text = reports
                    .iter()
                    .map(|(name, r)| {
                        let mut out = format!("{name} · {}", r.summary);
                        for i in &r.issues {
                            out.push_str(&format!(
                                "\n{} · {}\n{}\n{}",
                                if i.level == Level::Block {
                                    "硬冲突"
                                } else {
                                    "建议"
                                },
                                i.reason,
                                i.evidence,
                                i.suggestion
                            ));
                        }
                        out
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                ensure!(!stopped(), "任务已停止");
                with_engine(book, Role::Reviewer, |e| {
                    e.execute(book, n, epoch, Command::Reviews { target, reports })
                })?;
                run.record(stage, judge.label.clone(), text, proposal);
                if block && !(stage == Post && run.plan.revise) {
                    run.status = "blocked".into();
                    run.note = format!("{label}发现硬冲突，请查看报告");
                    save(&run)?;
                    bail!("{}", run.note);
                }
                done = stage == Post && !issues;
            }
            _ => {
                let model = models.get(stage.role()).context("角色未分配")?;
                progress(&model.label);
                let instruction = match stage {
                    Research => {
                        "你是调研员。围绕 goal 和本章内容整理 Markdown 调研笔记，标明来源、可用细节与待核实项。只根据有依据的信息作答，不编造引文、网址或检索经历。若服务具备公开检索能力，可按需核对公开事实，检索词不得包含书稿原文和隐私。"
                    }
                    Plan => {
                        "你是策划。根据 goal、已有调研和本章细纲，写出可执行的 Markdown 策划，包含人物动机、冲突、场景节奏、伏笔与待核实点。不要代写正文。"
                    }
                    Direct => {
                        data["available"] = json!(
                            run.team
                                .iter()
                                .filter(|(_, s)| !s.cli.is_empty())
                                .map(|(role, slot)| (role, &slot.model))
                                .collect::<BTreeMap<_, _>>()
                        );
                        r#"你是总编。结合 goal 和细纲为一章安排任务。只输出 JSON {"research":true,"planning":true,"reverse":false,"revise":true,"reason":"分工理由","assign":{"planner":"researcher"}}。reverse 为先策划后调研，revise 表示发现问题时修订一次。assign 可为空对象，只能为 researcher、planner、writer、reviewer 从 available 的角色名中选一个复用其配置。"#
                    }
                    Draft | Revise => {
                        data["pre"] = json!(
                            with_engine(book, Role::Writer, |e| e.preflight(book, n, epoch))?
                        );
                        if stage == Revise {
                            data["candidate"] = json!(ctx.candidate.context("未找到待修订稿")?);
                            data["feedback"] =
                                json!(run.outputs.last().context("缺少复核结果")?.text);
                            "依照 feedback 修订 candidate，保留成立的细节，解决冲突。只返回修订后的完整正文。"
                        } else {
                            "你是小说主笔。按细纲、设定、写前预检和 goal 写完整的一章，参考 research 和 planning。只返回正文，不含标题或说明。"
                        }
                    }
                    _ => unreachable!(),
                };
                let text = model.run(client, instruction, &data)?;
                ensure!(!stopped(), "任务已停止");
                ensure!(
                    text.len() <= 2_000_000 && !text.trim().is_empty(),
                    "成果为空或超过 2 MB"
                );
                if stage == Direct {
                    Suggestion::parse(&text, &run.team)?;
                }
                if matches!(stage, Draft | Revise) {
                    proposal = with_engine(book, Role::Writer, |e| {
                        e.execute(
                            book,
                            n,
                            epoch,
                            Command::Propose {
                                agent: &model.label,
                                body: &text,
                            },
                        )
                    })?
                    .proposal;
                }
                run.record(stage, model.label.clone(), text, proposal);
            }
        }
        if done || run.next().is_none() {
            run.status = "done".into();
            run.note = if let Some(id) = proposal {
                format!("候选稿 #{id} 已复核，等待作者采纳")
            } else {
                "任务完成，请在任务中心查看成果".into()
            };
        } else if run.plan.pause && run.next() == Some(Pre) && matches!(stage, Research | Plan) {
            run.status = "paused".into();
            run.note = "准备工作已完成，请在任务中心确认后继续".into();
        }
        save(&run)?;
        if run.status != "running" {
            break;
        }
    }
    Ok(())
}
