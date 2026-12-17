mod headless;
mod runner;
mod stream;
pub use runner::Runner;
mod relay;
pub use relay::relay;
// Explicit, one-chapter sharing. No RPC endpoint accepts a filename, arbitrary
// tool, library query, or author command. Only the Studio process owns the store.
use crate::store::Store;
use anyhow::{Context, Result, bail, ensure};
use novel_domain::{Review, ReviewTarget, blocked};
use novel_engine::{Actor, Command, NovelEngine, Role};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};
mod socket;

pub const MAX_TTL: Duration = Duration::from_secs(20 * 60);
#[derive(Default, Clone, Copy)]
pub struct Selection {
    pub previous: bool,
    pub references: bool,
    pub materials: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Pre,
    Draft,
    Post,
}
impl Stage {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "pre" => Ok(Self::Pre),
            "draft" => Ok(Self::Draft),
            "post" => Ok(Self::Post),
            _ => bail!("未知任务阶段，已停止"),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pre => "pre",
            Self::Draft => "draft",
            Self::Post => "post",
        }
    }
    pub fn role(self) -> &'static str {
        match self {
            Self::Draft => "writer",
            Self::Pre | Self::Post => "reviewer",
        }
    }
    fn role_label(self) -> &'static str {
        match self {
            Self::Draft => "主笔",
            Self::Pre | Self::Post => "校验员",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Pre => "预检",
            Self::Draft => "候选稿",
            Self::Post => "复核",
        }
    }
    fn actor(self) -> Role {
        match self {
            Self::Draft => Role::Writer,
            Self::Pre | Self::Post => Role::Reviewer,
        }
    }
    pub fn read_tool(self) -> String {
        format!("task_{}_read", self.role())
    }
    pub fn next(self) -> Option<Self> {
        match self {
            Self::Pre => Some(Self::Draft),
            Self::Draft => Some(Self::Post),
            Self::Post => None,
        }
    }
    pub fn prompt(self) -> &'static str {
        match self {
            Self::Draft => "按预检和细纲续写本章。若有 context.revision，按 revision.reports 逐项修订 revision.original，保留无关情节。提交完整 body 纯正文。",
            Self::Pre | Self::Post => "pre 核对细纲、前文和设定。post 复核 candidate 全文、连贯性和原硬冲突，带上 header 的 proposal。提交 report，含 summary 和 issues 数组，每项含 level、reason、evidence、suggestion、quote。硬冲突用 block，建议用 note。材料不足如实说明。",
        }
    }
}

pub struct Preview {
    root: PathBuf,
    book: u64,
    chapter: usize,
    epoch: u64,
    serial: u64,
    context: Value,
    proposal: Option<u64>,
}
impl Preview {
    pub fn prepare(root: &Path, state: &Value, share: Selection) -> Result<Self> {
        Self::selected(root, state, share, None)
    }
    pub fn selected(
        root: &Path,
        state: &Value,
        share: Selection,
        selected: Option<u64>,
    ) -> Result<Self> {
        let book = state["book"].as_u64().context("请选择作品")?;
        let chapter = state["chapter"].as_u64().context("请选择章节")? as usize;
        let store = Store::open_existing(root)?;
        let b = store.read(book)?;
        ensure!(
            state["epoch"] == b.epoch && state["serial"] == b.serial,
            "作品已变化，请关闭面板并刷新本章"
        );
        let c = b.chapter(chapter)?;
        ensure!(
            c.head().count == 0,
            "本章已有正文，请选择空章。不会覆盖正文"
        );
        ensure!(!blocked(&c.pre), "预检有硬冲突，请先修改细纲");
        let outline = store.text(book, &c.head().outline)?;
        ensure!(!outline.trim().is_empty(), "请先保存非空细纲");
        let mut context = json!({"title":c.head().title,"outline":outline});
        if share.previous {
            let mut prev = vec![];
            for n in chapter.saturating_sub(2).max(1)..chapter {
                let body = store.text(book, &b.chapter(n)?.head().body)?;
                let end: String = body
                    .chars()
                    .skip(body.chars().count().saturating_sub(1200))
                    .collect();
                prev.push(json!({"chapter":n,"ending":end}));
            }
            context["previous"] = json!(prev);
        }
        if share.references {
            context["lore"] = json!(store.text(book, &b.lore)?);
            context["plan"] = json!(novel_engine::plan(&store, book, &b)?);
        }
        if share.materials {
            let mut excerpts = vec![];
            for (i, m) in b
                .documents
                .materials
                .iter()
                .enumerate()
                .filter(|(_, m)| m.head().visible())
                .take(8)
            {
                let text = store.material_text(book, &b, i + 1, m.revision())?;
                excerpts.push(json!({"kind":m.head().kind,"title":m.head().title,"excerpt":text.chars().take(1000).collect::<String>()}));
            }
            context["materials"] = json!(excerpts);
        }
        let mut pending = c
            .candidates
            .iter()
            .filter(|p| p.epoch == b.epoch && selected.is_none_or(|id| id == p.id));
        let proposal = if let Some(p) = pending.next() {
            ensure!(
                pending.next().is_none(),
                "有多份候选稿，请在候选稿列表指定需要复核或修订的一份"
            );
            c.check_preflight()?;
            if blocked(&p.reviews) {
                ensure!(
                    selected == Some(p.id),
                    "请在候选稿列表选择「按报告修订」，核对原稿与复核报告"
                );
                context["revision"] = json!({"source":p.id,"original":store.text(book,&p.body)?,"reports":p.reviews.iter().map(|r|&r.review).collect::<Vec<_>>()});
                None
            } else {
                ensure!(p.reviews.is_empty(), "已有通过的复核结论，请先核对候选稿");
                context["candidate"] = json!(store.text(book, &p.body)?);
                Some(p.id)
            }
        } else {
            ensure!(selected.is_none(), "指定的候选稿不存在或已过期");
            None
        };
        ensure!(
            context.to_string().len() <= 1_000_000,
            "内容过长，请缩小分享范围"
        );
        Ok(Self {
            root: store.root.clone(),
            book,
            chapter,
            epoch: b.epoch,
            serial: b.serial,
            context,
            proposal,
        })
    }
    pub fn text(&self) -> String {
        serde_json::to_string_pretty(&self.context).unwrap()
    }
    pub fn proposal(&self) -> Option<u64> {
        self.proposal
    }
    pub fn revision(&self) -> Option<u64> {
        self.context["revision"]["source"].as_u64()
    }
    fn checked_store(&self) -> Result<Store> {
        let store = Store::open_existing(&self.root)?;
        let b = store.read(self.book)?;
        ensure!(
            b.epoch == self.epoch && b.serial == self.serial,
            "书稿、资料或报告已变化，授权已终止，请刷新并重新确认"
        );
        Ok(store)
    }
    pub fn authorize(self, home: &Path, ttl: Duration) -> Result<Task> {
        let (task, run) = self.begin(ttl, None, false)?;
        socket::listen(home, &task, Arc::new(Mutex::new(run)))?;
        Ok(task)
    }
    fn begin(self, ttl: Duration, runner: Option<Runner>, retry: bool) -> Result<(Task, Run)> {
        ensure!(ttl <= MAX_TTL && !ttl.is_zero(), "授权期限无效");
        self.checked_store()?;
        let code = uuid::Uuid::new_v4().simple().to_string();
        let stage = if self.proposal.is_some() {
            Stage::Post
        } else {
            Stage::Pre
        }
        .as_str();
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status {
            stage,
            proposal: self.proposal,
            message: if runner.is_some() {
                "准备启动 CLI"
            } else {
                "未自动发送 · 等待 MCP 工具领取"
            }
            .into(),
            results: vec![],
            live: None,
            last_event: None,
            revising: false,
            done: false,
        }));
        let clock = Clock {
            start: Instant::now(),
            wall: SystemTime::now(),
            ttl,
        };
        let run = Run {
            runner,
            retry,
            scope: self,
            code: code.clone(),
            clock,
            stage,
            read: false,
            stop: stop.clone(),
            status: status.clone(),
        };
        let task = Task {
            code,
            clock,
            stop,
            status,
        };
        Ok((task, run))
    }
}

#[derive(Clone, Copy)]
struct Clock {
    start: Instant,
    wall: SystemTime,
    ttl: Duration,
}
impl Clock {
    fn remaining(&self) -> Duration {
        self.ttl.saturating_sub(
            self.start
                .elapsed()
                .max(self.wall.elapsed().unwrap_or(self.ttl)),
        )
    }
}
#[derive(Clone)]
pub struct Status {
    pub stage: &'static str,
    pub proposal: Option<u64>,
    pub message: String,
    pub done: bool,
    pub results: Vec<String>,
    pub revising: bool,
    pub live: Option<LiveDraft>,
    pub last_event: Option<Instant>,
}
#[derive(Clone, Default)]
pub struct LiveDraft {
    pub chars: usize,
    pub tail: String,
}
pub struct Task {
    code: String,
    clock: Clock,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
}
impl Task {
    pub fn code(&self) -> &str {
        &self.code
    }
    pub fn remaining(&self) -> Duration {
        self.clock.remaining()
    }
    pub fn status(&self) -> Status {
        if self.remaining().is_zero() {
            end(&self.stop, &self.status, "本次授权已过期，请重新预览");
        }
        self.status.lock().unwrap().clone()
    }
    pub fn revoke(&self) {
        end(&self.stop, &self.status, "已撤销，已提交的报告和候选稿保留")
    }
}
impl Drop for Task {
    fn drop(&mut self) {
        self.revoke()
    }
}
fn end(stop: &AtomicBool, status: &Mutex<Status>, message: &str) {
    let mut s = status.lock().unwrap();
    if !stop.swap(true, Ordering::SeqCst) {
        s.message = message.into();
        s.live = None;
        s.done = true;
    }
}
struct Run {
    runner: Option<Runner>,
    retry: bool,
    scope: Preview,
    code: String,
    clock: Clock,
    stage: &'static str,
    read: bool,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
}
impl Run {
    fn active(&self) -> bool {
        if self.clock.remaining().is_zero() {
            self.finish("授权已过期，请重新预览");
        }
        !self.stop.load(Ordering::SeqCst)
    }
    fn finish(&self, msg: &str) {
        end(&self.stop, &self.status, msg)
    }
    fn update(&self, msg: &str) {
        let mut s = self.status.lock().unwrap();
        if !s.done {
            s.stage = self.stage;
            s.proposal = self.scope.proposal;
            s.message = msg.into();
        }
    }
    fn header(&self) -> Value {
        let mut h = json!({"book":self.scope.book,"chapter":self.scope.chapter,"epoch":self.scope.epoch,"stage":self.stage});
        if self.runner.is_some()
            && let Some(source) = self.scope.revision()
        {
            h["source"] = json!(source);
        }
        if let Some(pid) = self.scope.proposal {
            h["proposal"] = json!(pid)
        }
        h
    }
    fn handle(&mut self, role: &str, read: bool, args: &Value) -> Result<Value> {
        ensure!(
            args["task"] == self.code && self.active(),
            "授权无效或已结束"
        );
        let stage = match Stage::parse(self.stage) {
            Ok(stage) => stage,
            Err(err) => {
                self.finish("任务阶段异常，已安全停止。请返回叙炉重新确认任务");
                return Err(err);
            }
        };
        ensure!(
            role == stage.role(),
            "阶段或角色不匹配，当前需要 {} 处理 {}",
            stage.role(),
            stage.as_str()
        );
        let store = match self.scope.checked_store() {
            Ok(store) => store,
            Err(_) => {
                self.finish("作品已变化或不可访问，已停止。请刷新并重新确认范围");
                bail!("版本已过期或书库不可用")
            }
        };
        ensure!(self.active(), "授权已结束");
        let header = self.header();
        if read {
            ensure!(
                args.as_object().is_some_and(|a| a.len() == 1),
                "领取只接受任务码"
            );
            self.read = true;
            if self.runner.is_none() {
                self.update("任务工具已领取，等待提交结果");
            }
            return Ok(json!({"header":header,"context":self.scope.context}));
        }
        ensure!(self.read, "请先领取当前步骤");
        let keys = header.as_object().unwrap();
        ensure!(
            keys.iter().all(|(k, v)| args.get(k) == Some(v))
                && args.as_object().is_some_and(|a| a.len() == keys.len() + 2),
            "作品、章节、版本、阶段、候选编号或字段错误"
        );
        let client = self.runner.map_or("CodeBuddy CN IDE", Runner::label);
        let role_label = format!("{client} · {}", stage.role_label());
        let (cmd, hard) = match stage {
            Stage::Draft => {
                let body = args["body"].as_str().context("缺少候选正文")?;
                ensure!(body.len() <= 1_000_000, "候选稿过长");
                (
                    Command::Propose {
                        agent: &role_label,
                        body,
                    },
                    false,
                )
            }
            Stage::Pre | Stage::Post => {
                let report: Review =
                    serde_json::from_value(args["report"].clone()).context("校验报告格式错误")?;
                report.validate()?;
                let hard = report
                    .issues
                    .iter()
                    .any(|i| i.level == novel_domain::Level::Block);
                let target = self
                    .scope
                    .proposal
                    .map_or(ReviewTarget::Outline, ReviewTarget::Proposal);
                (
                    Command::Review {
                        agent: &role_label,
                        target,
                        report,
                    },
                    hard,
                )
            }
        };
        let engine = NovelEngine::new(
            &store,
            Actor::Agent {
                role: stage.actor(),
                scope: Some(self.scope.book),
            },
        );
        // Serialize final authorization check and commit with the user's revoke action.
        let mut status = self.status.lock().unwrap();
        ensure!(
            !status.done && !self.clock.remaining().is_zero(),
            "任务已结束"
        );
        let change = engine
            .execute(self.scope.book, self.scope.chapter, self.scope.epoch, cmd)
            .context("提交失败，请检查结果或回到叙炉")?;
        let summary = match stage {
            Stage::Draft => format!(
                "候选稿 #{} · {} 字",
                change.proposal.unwrap_or_default(),
                args["body"].as_str().unwrap_or_default().chars().count()
            ),
            Stage::Pre | Stage::Post => format!(
                "{} · {} · {}",
                stage.label(),
                if hard { "阻断" } else { "通过" },
                args["report"]["summary"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(100)
                    .collect::<String>()
            ),
        };
        status.live = None;
        status.last_event = None;
        status.results.push(summary);
        self.scope.serial += 1;
        self.read = false;
        // One explicitly authorized retry, never on a failed preflight.
        // Use only the candidate and report committed by this exact step.
        if hard && stage == Stage::Post && self.retry && self.runner.is_some() {
            self.retry = false;
            let source = self.scope.proposal.take().context("复核缺少候选编号")?;
            let ctx = &mut self.scope.context;
            let original = ctx
                .as_object_mut()
                .unwrap()
                .remove("candidate")
                .context("复核缺少原稿")?;
            ctx.as_object_mut().unwrap().remove("pre");
            ctx["revision"] =
                json!({"source":source,"original":original,"reports":[args["report"].clone()]});
            self.stage = Stage::Pre.as_str();
            status.stage = self.stage;
            status.proposal = None;
            status.revising = true;
            status
                .results
                .push(format!("按报告修订 #{source} · 最后一次，重新预检"));
            status.message = "复核阻断，准备修订".into();
            drop(status);
            if ctx.to_string().len() > 1_000_000 {
                bail!("修订内容过长，已保留旧稿和报告，请缩小分享范围")
            }
            return Ok(json!({"next":"pre","source":source}));
        }
        if hard || stage == Stage::Post {
            let reason = if hard {
                "发现硬冲突，已停止。请查看报告"
            } else {
                "复核通过，等待作者预览并手动采纳"
            };
            drop(status);
            self.finish(reason);
            return Ok(
                json!({"finished":true,"blocked":hard,"proposal":self.scope.proposal,"message":reason}),
            );
        }
        let next = match stage.next() {
            Some(next) => next,
            None => {
                let reason = "复核完成，等待作者预览并手动采纳";
                drop(status);
                self.finish(reason);
                return Ok(json!({"finished":true,"blocked":false,"proposal":self.scope.proposal,"message":reason}));
            }
        };
        match next {
            Stage::Draft => {
                self.scope.context["pre"] = args["report"].clone();
            }
            Stage::Post => {
                self.scope.proposal = Some(change.proposal.context("未生成候选编号")?);
                self.scope.context["candidate"] = args["body"].clone();
            }
            Stage::Pre => {
                drop(status);
                self.finish("任务阶段异常，已安全停止。请返回叙炉重新确认任务");
                bail!("未知任务阶段，已停止")
            }
        }
        self.stage = next.as_str();
        status.stage = self.stage;
        status.proposal = self.scope.proposal;
        status.message = if self.runner.is_some() {
            "已保存，准备下一步"
        } else {
            "上一步已保存，等待任务工具领取下一步"
        }
        .into();
        Ok(
            json!({"next":self.stage,"proposal":self.scope.proposal,"tool":next.read_tool()}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_mapping_covers_roles_tools_and_handoff() {
        let pre = Stage::parse("pre").unwrap();
        let draft = Stage::parse("draft").unwrap();
        let post = Stage::parse("post").unwrap();
        assert_eq!(
            [pre, draft, post].map(Stage::as_str),
            ["pre", "draft", "post"]
        );
        assert_eq!(
            [pre, draft, post].map(Stage::role),
            ["reviewer", "writer", "reviewer"]
        );
        assert_eq!(pre.read_tool(), "task_reviewer_read");
        assert_eq!(draft.read_tool(), "task_writer_read");
        assert_eq!(post.read_tool(), "task_reviewer_read");
        assert_eq!(pre.next(), Some(draft));
        assert_eq!(draft.next(), Some(post));
        assert_eq!(post.next(), None);
        for bad in ["", "Pre", "post ", "unknown"] {
            let err = Stage::parse(bad).unwrap_err();
            assert!(err.to_string().contains("未知"), "{bad}");
        }
    }

    #[test]
    fn unknown_stage_stops_before_reading_or_committing() {
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status {
            stage: "unknown",
            proposal: None,
            message: String::new(),
            done: false,
            results: vec![],
            revising: false,
            live: None,
            last_event: None,
        }));
        let mut run = Run {
            runner: None,
            retry: false,
            scope: Preview {
                root: PathBuf::new(),
                book: 1,
                chapter: 1,
                epoch: 0,
                serial: 0,
                context: json!({}),
                proposal: None,
            },
            code: "task-code".into(),
            clock: Clock {
                start: Instant::now(),
                wall: SystemTime::now(),
                ttl: Duration::from_secs(60),
            },
            stage: "unknown",
            read: false,
            stop: stop.clone(),
            status: status.clone(),
        };
        let err = run
            .handle("reviewer", true, &json!({"task":"task-code"}))
            .unwrap_err();
        assert!(err.to_string().contains("未知"));
        assert!(stop.load(Ordering::SeqCst));
        let locked = status.lock().unwrap();
        assert!(locked.done);
        assert!(locked.message.contains("阶段"));
    }
}
