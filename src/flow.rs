//! Per-book checkpoints contain user choices and generated artifacts, never resolved credentials.
use crate::store::{Store, atomic, directory, now, secure};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::PathBuf};
use uuid::Uuid;

pub const ROLES: [(&str, &str); 6] = [
    ("researcher", "调研员"),
    ("planner", "策划"),
    ("writer", "主笔"),
    ("reviewer", "校验员"),
    ("secondary", "第二校验员"),
    ("director", "总编"),
];

#[derive(Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct Slot {
    pub cli: String,
    pub model: String,
}
pub type Team = BTreeMap<String, Slot>;

#[derive(Default, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub goal: String,
    pub research: bool,
    pub planning: bool,
    pub reverse: bool,
    pub write: bool,
    pub parallel: bool,
    pub revise: bool,
    pub pause: bool,
    pub advise: bool,
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum Stage {
    Direct,
    Research,
    Plan,
    Pre,
    Draft,
    Post,
    Revise,
    Verify,
}
impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Direct => "总编建议",
            Self::Research => "调研",
            Self::Plan => "策划",
            Self::Pre => "写前预检",
            Self::Draft => "生成候选稿",
            Self::Post => "写后复核",
            Self::Revise => "修订",
            Self::Verify => "修订复核",
        }
    }
    pub fn role(self) -> &'static str {
        match self {
            Self::Direct => "director",
            Self::Research => "researcher",
            Self::Plan => "planner",
            Self::Pre | Self::Post | Self::Verify => "reviewer",
            Self::Draft | Self::Revise => "writer",
        }
    }
}
impl Plan {
    pub fn steps(&self) -> Vec<Stage> {
        use Stage::*;
        if self.advise {
            return vec![Direct];
        }
        let mut v = Vec::new();
        if self.research {
            v.push(Research);
        }
        if self.planning {
            v.push(Plan);
        }
        if self.reverse {
            v.reverse();
        }
        if self.write {
            v.extend([Pre, Draft, Post]);
            if self.revise {
                v.extend([Revise, Verify]);
            }
        }
        v
    }
    pub fn roles(&self, completed: usize) -> Vec<&'static str> {
        let stages = self.steps();
        ROLES
            .iter()
            .map(|&(id, _)| id)
            .filter(|id| {
                stages.iter().skip(completed).any(|s| s.role() == *id)
                    || (*id == "secondary" && self.write && self.parallel && !self.advise)
            })
            .collect()
    }
}
#[derive(Serialize, Deserialize)]
pub struct Suggestion {
    pub research: bool,
    pub planning: bool,
    pub reverse: bool,
    pub revise: bool,
    pub reason: String,
    #[serde(default)]
    pub assign: BTreeMap<String, String>,
}
impl Suggestion {
    pub fn parse(text: &str, team: &Team) -> Result<Self> {
        let s: Self = serde_json::from_str(text.trim()).context("总编没有返回有效的调度建议")?;
        ensure!(
            !s.reason.trim().is_empty() && s.reason.len() <= 3000,
            "总编说明为空或过长"
        );
        for (role, source) in &s.assign {
            ensure!(
                matches!(
                    role.as_str(),
                    "researcher" | "planner" | "writer" | "reviewer"
                ) && team.get(source).is_some_and(|slot| !slot.cli.is_empty()),
                "总编选择了分工以外的服务"
            );
        }
        Ok(s)
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Output {
    pub stage: Stage,
    pub agent: String,
    pub at: u64,
    pub text: String,
    pub proposal: Option<u64>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct PartialReview {
    pub role: String,
    pub agent: String,
    pub report: novel_domain::Review,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub book: u64,
    pub chapter: usize,
    pub epoch: u64,
    pub at: u64,
    pub plan: Plan,
    pub team: Team,
    pub outputs: Vec<Output>,
    pub partial: Option<PartialReview>,
    pub status: String,
    pub note: String,
}
impl Run {
    pub fn start(book: u64, chapter: usize, epoch: u64, plan: Plan, team: Team) -> Result<Self> {
        ensure!(!plan.steps().is_empty(), "请至少选择一个步骤");
        ensure!(plan.goal.len() <= 8000, "任务要求过长");
        Ok(Self {
            id: Uuid::new_v4().to_string(),
            book,
            chapter,
            epoch,
            at: now(),
            plan,
            team,
            outputs: vec![],
            partial: None,
            status: "running".into(),
            note: String::new(),
        })
    }
    pub fn next(&self) -> Option<Stage> {
        self.plan.steps().get(self.outputs.len()).copied()
    }
    pub fn resume(&mut self, old: Self) -> Result<()> {
        ensure!(
            old.book == self.book && old.epoch == self.epoch && old.chapter == self.chapter,
            "任务所属章节或版本已变，请重新开始"
        );
        ensure!(
            old.plan == self.plan
                && matches!(old.status.as_str(), "paused" | "failed" | "stopped")
                && old.next().is_some(),
            "仅可续跑同一流程的暂停或失败任务"
        );
        ensure!(
            old.outputs
                .iter()
                .zip(self.plan.steps())
                .all(|(o, s)| o.stage == s),
            "任务步骤损坏"
        );
        self.partial = old
            .partial
            .filter(|p| self.team.get(&p.role) == old.team.get(&p.role));
        self.outputs = old.outputs;
        Ok(())
    }
    pub fn record(&mut self, stage: Stage, agent: String, text: String, proposal: Option<u64>) {
        self.outputs.push(Output {
            stage,
            agent,
            text,
            proposal,
            at: now(),
        });
    }
}
impl Store {
    fn task_folder(&self, book: u64) -> Result<PathBuf> {
        let dir = self.dir(book)?.join(".tasks");
        directory(&dir)?;
        Ok(dir)
    }
    pub fn checkpoint(&self, run: &Run) -> Result<()> {
        let id = Uuid::parse_str(&run.id)?;
        let path = self.task_folder(run.book)?.join(format!("{id}.json"));
        atomic(&path, &serde_json::to_vec(run)?)
    }
    pub fn task(&self, book: u64, id: &str) -> Result<Run> {
        let uuid = Uuid::parse_str(id)?;
        let path = self.task_folder(book)?.join(format!("{uuid}.json"));
        secure(&path)?;
        let run: Run = serde_json::from_slice(&fs::read(path)?)?;
        ensure!(run.id == id && run.book == book, "任务归属错误");
        Ok(run)
    }
    pub fn tasks(&self, book: u64) -> Result<Vec<Run>> {
        let mut entries = Vec::new();
        for entry in fs::read_dir(self.task_folder(book)?)? {
            let path = entry?.path();
            if path.extension().is_some_and(|v| v == "json") {
                secure(&path)?;
                entries.push((fs::metadata(&path)?.modified()?, path));
            }
        }
        entries.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut runs = vec![];
        for (_, path) in entries.into_iter().take(30) {
            let id = path
                .file_stem()
                .and_then(|v| v.to_str())
                .context("任务文件名无效")?;
            runs.push(self.task(book, id)?);
        }
        Ok(runs)
    }
    pub fn workflow(&self, book: u64) -> Result<Option<(Plan, Team)>> {
        let file = self.dir(book)?.join(".workflow.json");
        secure(&file)?;
        if !file.try_exists()? {
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice(&fs::read(file)?)?))
    }
    pub fn save_workflow(&self, book: u64, plan: &Plan, team: &Team) -> Result<()> {
        let path = self.dir(book)?.join(".workflow.json");
        atomic(&path, &serde_json::to_vec(&(plan, team))?)
    }
}
