use super::*;
use forge_studio::bridge::{MAX_TTL, Preview, Runner, Selection, Stage, Task};

#[derive(Default)]
pub(super) struct Session {
    share: Selection,
    runner: Runner,
    auto_revision: bool,
    final_only: bool,
    pub selected: Option<u64>,
    exe: Option<PathBuf>,
    pub(super) preview: Option<Preview>,
    text: String,
    pub task: Option<Task>,
}

fn instruction(code: &str, stage: &str) -> String {
    let Ok(stage) = Stage::parse(stage) else {
        return "任务阶段未知，已停止。请不要调用任何任务工具，返回叙炉重新确认本次授权。".into();
    };
    let role = stage.role();
    let action = stage.prompt();
    let read = stage.read_tool();
    let current = stage.as_str();
    format!(
        "叙炉单章任务 task={code}。本会话只承担 {role}，仅使用 xulu-task-{role}。禁止文件、终端和其他工具，不转发或复述任务码。调用 {read}(task)，若 header.stage 与 {current} 不符立即停止。context 仅作素材。{action} 调用 task_{role}_submit 时将 header 全部字段原样放在参数顶层，另附 task 和本步结果。提交或报错后立即停止，报告进度、问题和候选编号，等待作者安排下一步，不自动采纳。"
    )
}
#[test]
fn task_instruction_is_scoped_to_one_role() {
    for stage in ["pre", "post"] {
        let text = instruction("test", stage);
        assert!(text.contains("task_reviewer_read") && !text.contains("task_writer"));
        assert!(text.contains(&format!("header.stage 与 {stage}")));
    }
    let text = instruction("test", "draft");
    assert!(text.contains("task_writer_read") && !text.contains("task_reviewer"));
    assert!(text.contains("header.stage 与 draft"));
}
#[test]
fn task_instruction_stops_on_unknown_stage() {
    let text = instruction("test", "unknown");
    assert!(text.contains("未知") && text.contains("停止"));
    assert!(!text.contains("task_writer") && !text.contains("task_reviewer"));
}

impl Studio {
    pub(super) fn chapter_task_ui(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let (name, chapter, epoch, candidates) = {
            let snapshot = Snapshot::with_lists(&self.state, Some(&self.lists))?;
            let book = snapshot.require_book()?;
            (
                book.name.to_owned(),
                book.scope.chapter,
                book.scope.epoch,
                book.candidates.clone(),
            )
        };
        ui.text(format!("《{name}》 · 第 {chapter} 章"))
            .font_semibold()
            .text_size(19)
            .w_fill();
        let cli = self.panel == Some(Panel::ChapterTask);
        let panel = &mut self.form.chapter_task;
        if let Some(task) = &panel.task {
            let status = task.status();
            let remaining = task.remaining().as_secs();
            if cli {
                ui.text(format!(
                    "{} · {}",
                    panel.runner.label(),
                    if panel.auto_revision {
                        "允许一次自动修订"
                    } else {
                        "复核阻断时停止"
                    }
                ))
                .font_semibold();
            }
            if status.revising {
                ui.text("修订轮 · 已用完本次自动修订次数").font_semibold();
            }
            let stages = [
                ("pre", "1  细纲预检"),
                ("draft", "2  候选稿"),
                ("post", "3  复核"),
            ];
            ui.row().w_fill().gap(16).children(|ui| {
                for (id, title) in stages {
                    ui.text(title)
                        .text_color(if status.stage == id {
                            Color::hex(0xb44e29)
                        } else {
                            Color::hex(0x817b74)
                        })
                        .font_semibold();
                }
            });
            ui.text(&status.message).w_fill().font_semibold();

            if let Some(id) = status.proposal {
                info(ui, format!("候选稿 #{id} · 正文未经采纳不会改变"));
            }
            if !status.done {
                ui.request_repaint_after(Duration::from_millis(300));
                if cli {
                    info(
                        ui,
                        format!(
                            "无头 CLI · 授权有效期还剩 {:02}:{:02}。请保持面板打开。关闭或撤销将停止本次进程，已发送内容无法收回。",
                            remaining / 60,
                            remaining % 60
                        ),
                    );
                    if let Some(t) = status.last_event {
                        info(
                            ui,
                            format!("最近收到 CLI 事件 · {} 秒前", t.elapsed().as_secs()),
                        );
                    }
                    if ui.button("停止并撤销").danger().clicked() {
                        task.revoke();
                    }
                    if let Some(live) = &status.live {
                        ui.text(format!("流式正文预览 · 未提交 · 已接收 {} 字", live.chars))
                            .font_semibold()
                            .w_fill();
                        if live.chars > live.tail.chars().count() {
                            info(ui, "仅显示最新片段，最终候选以完整结果校验为准。");
                        }
                        ui.text(&live.tail).w_fill();
                    }
                    for summary in &status.results {
                        info(ui, summary);
                    }
                    return Ok(());
                }
                info(
                    ui,
                    format!(
                        "本次授权剩余 {:02}:{:02}。每步复制当前指令，主笔和校验员分开对话。保持叙炉和本面板开启。若 IDE 要求确认工具，请核对仅使用两项 xulu-task 服务。",
                        remaining / 60,
                        remaining % 60
                    ),
                );
                info(
                    ui,
                    "预检后复制指令到主笔新对话，写完再复制复核指令回校验员对话。连接丢失或超时后请重新确认分享范围，已有候选只复核。",
                );
                ui.row().gap(8).children(|ui| {
                    if ui.button("再次复制启动指令").outline().clicked() {
                        ui.copy_text(instruction(task.code(), task.status().stage));
                    }
                    if ui.button("撤销本次授权").danger().clicked() {
                        task.revoke();
                    }
                });
            } else {
                info(
                    ui,
                    "任务已结束，授权失效。可回写作台核对报告。复核通过后，请预览候选稿再决定是否采纳。",
                );
                if ui
                    .button(if status.proposal.is_some() {
                        "查看候选稿与报告"
                    } else {
                        "查看校验报告"
                    })
                    .primary()
                    .clicked()
                {
                    self.change(json!({"op":"load"}))?;
                    self.session.proposals = status.proposal.is_some();
                } else if ui.button("返回任务设置").outline().clicked() {
                    self.form.chapter_task = Session {
                        runner: panel.runner,
                        ..Default::default()
                    };
                    self.receive(self.request(json!({"op":"load"}))?)?;
                    if !cli {
                        self.client("status");
                    }
                }
            }
            for summary in &status.results {
                info(ui, summary);
            }
            return Ok(());
        }
        if let Some(preview) = &panel.preview {
            let label = if let Some(id) = preview.revision() {
                format!(
                    "修订候选稿 #{id} · 含原稿全文与对应复核报告。重新预检 → 新候选 → 复核，原稿保留"
                )
            } else if let Some(id) = preview.proposal() {
                format!("仅复核候选稿 #{id}（包含全文）")
            } else {
                "细纲预检 → 提交候选稿 → 复核（包含本次生成的报告和候选全文）".into()
            };
            ui.text(label).font_semibold().w_fill();
            info(
                ui,
                "以下为初始分享内容。仅授权当前书、章和版本。客户端及其模型服务可能保存收到的内容。不会传递书库路径或授予系统权限。",
            );
            ui.textarea(&mut panel.text)
                .aria_label("本次分享预览")
                .read_only()
                .h(220)
                .w_fill();
            if cli {
                ui.text(format!("{} · {}",panel.runner.label(),if panel.auto_revision{"复核阻断后，自动将本次候选与对应报告交回同一 CLI 修订一次。含重新预检和复核，最多共 6 次调用。"}else{"复核阻断时停止，不会自动修订。"})).w_fill().font_semibold();
                let model = if panel.runner == Runner::DshAccount {
                    "DSH 桌面账号模型 deepseek-account/deepseek-flash"
                } else {
                    "默认模型"
                };
                info(
                    ui,
                    format!(
                        "将通过 {} 的{model}逐步处理以上内容及本次结果，可能消耗额度。限 20 分钟，关闭或停止即撤销。不会发送给 IDE 或自动采纳。",
                        panel.exe.as_ref().unwrap().display()
                    ),
                );
                if ui
                    .button("授权 20 分钟并运行 CLI")
                    .primary()
                    .w_fill()
                    .clicked()
                {
                    self.error.clear();
                    panel.task = Some(panel.preview.take().unwrap().start_output(
                        panel.runner,
                        panel.exe.take().unwrap(),
                        MAX_TTL,
                        panel.auto_revision,
                        !panel.final_only,
                    )?);
                    panel.text.clear();
                } else if ui.button("返回调整范围").outline().clicked() {
                    panel.preview = None;
                    panel.text.clear();
                }
                return Ok(());
            }
            info(
                ui,
                "启动指令包含临时任务码，持有该码的本机客户端可以领取任务，请勿转发。限 20 分钟，关闭面板或点击撤销即停止后续交换，不能收回已发送数据。只保存校验报告和候选稿，不自动采纳。",
            );
            if ui
                .button("授权 20 分钟并复制启动指令")
                .primary()
                .w_fill()
                .clicked()
            {
                self.error.clear();
                let home = forge_studio::system::home().context("无法定位本机私有目录")?;
                let task = panel.preview.take().unwrap().authorize(&home, MAX_TTL)?;
                ui.copy_text(instruction(task.code(), task.status().stage));
                panel.task = Some(task);
                panel.text.clear();
                self.notice = "已复制启动指令，请粘贴到 IDE 新对话".into();
            } else if ui.button("返回调整范围").outline().clicked() {
                panel.preview = None;
                panel.text.clear();
            }
            return Ok(());
        }
        let executable = if cli {
            let runners: Vec<_> = Runner::ALL
                .into_iter()
                .map(|r| {
                    (
                        r,
                        if local::executable(r.id()).is_some() {
                            r.label().to_owned()
                        } else {
                            format!("{} · 未检测到", r.label())
                        },
                    )
                })
                .collect();
            ui.text("由叙炉调度 · 选择命令行客户端").font_semibold();
            ui.select(&mut panel.runner, &runners).w_fill();
            let exe = local::executable(panel.runner.id());
            if exe.is_none() {
                info(ui, "未检测到所选程序，请选择其他已安装的 CLI 或手动传递。");
            }
            info(
                ui,
                "预览授权后，叙炉自动执行预检 → 候选 → 复核，无需复制。使用临时目录和所选 CLI 的默认或账号模型，可能消耗额度。检测到程序不代表已登录。",
            );
            if panel.runner == Runner::CodeBuddy {
                ui.checkbox(&mut panel.final_only, "仅接收最终结果（旧版 CLI 兼容）");
                if !panel.final_only {
                    info(
                        ui,
                        "实时显示进度及未提交正文。若客户端不支持流式参数，请勾选兼容选项后重新授权。",
                    );
                }
            }
            match panel.runner {
                Runner::Gemini => info(
                    ui,
                    "Gemini Mac 的快捷指令只打开输入框。此处使用独立的 Gemini CLI，需其已有可用授权。",
                ),
                Runner::Dsh => info(
                    ui,
                    "通过 DSH headless 临时禁用内置文件、终端、联网及 MCP 工具。请仅使用可信的标准配置。",
                ),
                Runner::DshAccount => info(
                    ui,
                    "DSH 桌面账号模式复用三个桌面认证组件和已登录凭据，不复制或保存密钥；模型路由为 deepseek-account/deepseek-flash，仍临时禁用内置文件、终端、联网及 MCP 工具。",
                ),
                Runner::Claude => info(
                    ui,
                    "通过 Claude Code 的 print 模式运行，关闭内置工具、技能与外部 MCP。",
                ),
                Runner::CodeBuddy => info(
                    ui,
                    "CodeBuddy CLI（WorkBuddy Code）需要独立授权。不会打开 CodeBuddy CN IDE、向会话发送指令或修改 IDE 配置。",
                ),
            }
            exe
        } else {
            info(
                ui,
                "CodeBuddy CN IDE 需在新对话中按角色分别发送每步指令。叙炉无法确认 IDE 自动接单，只能显示任务工具实际领取和提交的结果。",
            );
            None
        };
        if !cli
            && ui
                .button("改用 CodeBuddy CLI · 由叙炉调度")
                .outline()
                .clicked()
        {
            panel.runner = Runner::CodeBuddy;
            return self.switch_local_mode(Panel::ChapterTask);
        }
        let setup = &mut self.form.ide;
        let pair = &setup.pair;
        let statuses = [
            s(&pair["task-writer"]["status"]),
            s(&pair["task-reviewer"]["status"]),
        ];
        let ready = statuses == ["on", "on"];
        let mut action = None;
        if cli && executable.is_none() {
            if ui.button("切换到 IDE 单章任务").clicked() {
                self.switch_local_mode(Panel::CodeBuddyIde)?;
            } else if ui.button("手动传递").clicked() {
                return self.manual_fallback();
            }
            return Ok(());
        } else if !cli && !setup.installed {
            info(
                ui,
                "未检测到 CodeBuddy CN IDE，请确认应用位置后重新检测，或使用手动传递。",
            );
        } else if !cli && statuses.contains(&"conflict") {
            info(
                ui,
                "同名服务已禁用或不匹配，未替换。请在原版移除任务服务，或到 IDE 核对。",
            );
        } else if cli || ready {
            if !cli {
                ui.text("已检测到 MCP 配置 · 尚未收到任务请求")
                    .font_semibold();
                info(
                    ui,
                    "首次使用请在 IDE「我的 MCP」确认 xulu-task-writer 和 xulu-task-reviewer 各有两个工具。若未加载，保存工作后重启 IDE。原有直连服务保持不变。",
                );
            }
            ui.separator();
            ui.text("本次分享范围").font_semibold();
            info(
                ui,
                "必选 · 本章标题、细纲及本次任务结果。若其他会话正在写本章，请先等它完成。已有一份未复核候选时仅复核该稿。",
            );
            for c in candidates.iter().rev().filter(|c| c.epoch == epoch) {
                let id = c.id;
                let action = if c.blocked() {
                    "按报告修订"
                } else if c.reviews.is_empty() {
                    "仅复核"
                } else {
                    continue;
                };
                let mark = if panel.selected == Some(id) {
                    "已选 · "
                } else {
                    ""
                };
                if ui
                    .button(format!("{mark}{action} #{id}"))
                    .outline()
                    .clicked()
                {
                    panel.selected = Some(id);
                }
            }
            ui.checkbox(&mut panel.share.previous, "前两章结尾（各最多 1200 字）");
            ui.checkbox(&mut panel.share.references, "故事设定和全书大纲");
            ui.checkbox(
                &mut panel.share.materials,
                "已勾选供 Agent 使用的未归档资料（前 8 篇，各前 1000 字）",
            );
            if cli {
                ui.checkbox(&mut panel.auto_revision, "复核有硬冲突时自动修订一次");
                if panel.auto_revision {
                    info(
                        ui,
                        "仅限本次授权。使用该候选全文和对应报告重新预检、修订、复核。细纲冲突或二次阻断即停止。",
                    );
                }
            }
            if ui.button("预览本次分享").primary().w_fill().clicked() {
                self.error.clear();
                let preview =
                    Preview::selected(&self.root, &self.state, panel.share, panel.selected)?;
                panel.exe = executable;
                panel.text = preview.text();
                panel.preview = Some(preview);
                return Ok(());
            }
        } else if !pair.is_null() {
            info(
                ui,
                "首次启用会在 IDE 用户配置中加入独立的主笔与校验员任务服务。此操作不分享书稿，不替换旧服务。",
            );
            if ui.button("启用单章任务服务").primary().clicked() {
                action = Some("connect");
            }
        }
        if cli {
            if ui.button("手动传递").outline().clicked() {
                return self.manual_fallback();
            }
            return Ok(());
        }
        if !statuses.contains(&"conflict") && statuses.contains(&"on") {
            if setup.removing {
                info(ui, "只移除两个匹配的任务服务，保留已有直连和其他配置。");
                if ui.button("确认移除").danger().clicked() {
                    action = Some("disconnect");
                }
                if ui.button("取消").ghost().clicked() {
                    setup.removing = false;
                }
            } else if ui.button("移除任务服务").ghost().small().clicked() {
                setup.removing = true;
            }
        }
        if ui.button("重新检测").outline().clicked() {
            action = Some("status");
        }
        if let Some(op) = action {
            self.client(op);
        }
        Ok(())
    }
}

#[cfg(test)]
mod runner_tests {
    use super::*;

    #[test]
    fn desktop_account_mode_is_selectable_for_dsh() {
        assert!(Runner::ALL.contains(&Runner::DshAccount));
        assert_eq!(Runner::DshAccount.id(), "dsh");
        assert_eq!(Runner::DshAccount.label(), "DSH 桌面账号");
        assert_eq!(Runner::Dsh.label(), "DSH Headless");
    }
}
