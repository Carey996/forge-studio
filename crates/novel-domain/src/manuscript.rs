use crate::{Documents, Level, Record, ReviewTarget, blocked};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize, Deserialize)]
pub struct Version {
    pub date: u64,
    pub reason: String,
    pub title: String,
    pub outline: String,
    pub body: String,
    pub count: usize,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub id: u64,
    pub epoch: u64,
    pub date: u64,
    pub agent: String,
    pub body: String,
    pub reviews: Vec<Record>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Chapter {
    pub versions: Vec<Version>,
    pub signed: bool,
    pub pre: Vec<Record>,
    pub post: Vec<Record>,
    pub candidates: Vec<Proposal>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expired_pre: Vec<Record>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expired_post: Vec<Record>,
}

impl Chapter {
    pub fn head(&self) -> &Version {
        self.versions.last().expect("validated chapter")
    }
    pub fn check_preflight(&self) -> Result<()> {
        ensure!(
            !self.pre.is_empty() && !blocked(&self.pre),
            "请先完成无冲突的细纲预检"
        );
        Ok(())
    }
    pub fn can_accept(&self, proposal: &Proposal, epoch: u64) -> bool {
        self.check_accept(proposal, epoch).is_ok()
    }
    fn check_accept(&self, p: &Proposal, epoch: u64) -> Result<()> {
        ensure!(p.epoch == epoch, "提案已过期，请预检后重新提交并复核");
        self.check_preflight()?;
        ensure!(!p.reviews.is_empty(), "缺少候选稿写后校验，请点击复核");
        ensure!(!blocked(&p.reviews), "候选稿复核有硬冲突，请修订后重新提交");
        Ok(())
    }
    fn clear_expired(&mut self) {
        self.expired_pre.clear();
        self.expired_post.clear();
    }
    pub fn has_conflict(&self) -> bool {
        blocked(&self.pre)
            || blocked(&self.post)
            || blocked(&self.expired_pre)
            || blocked(&self.expired_post)
    }
    pub fn check(&self) -> Result<()> {
        ensure!(
            !blocked(&self.pre) && !blocked(&self.post),
            "请先修改稿件，解决校验冲突"
        );
        ensure!(
            !blocked(&self.expired_pre) && !blocked(&self.expired_post),
            "过期报告仍有硬冲突，请修订本章或重新校验"
        );
        ensure!(self.head().count > 0, "正文不能为空");
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
pub struct Book {
    pub name: String,
    pub lore: String,
    pub documents: Documents,
    pub epoch: u64,
    pub serial: u64,
    pub chapters: Vec<Chapter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recycled: Vec<RecycledChapter>,
}

#[derive(Serialize, Deserialize)]
pub struct RecycledChapter {
    pub token: u64,
    pub position: usize,
    pub chapter: Chapter,
    pub body_link: Option<crate::Link>,
    pub outline_link: Option<crate::Link>,
}

impl Book {
    pub fn chapter(&self, n: usize) -> Result<&Chapter> {
        self.chapters
            .get(n.wrapping_sub(1))
            .ok_or_else(|| anyhow::anyhow!("章节不存在"))
    }
    pub fn expect(&self, epoch: u64) -> Result<()> {
        ensure!(self.epoch == epoch, "书稿已变化，请重新读取上下文后再试");
        Ok(())
    }
    pub fn changed(&mut self, n: usize) {
        self.epoch += 1;
        for (i, c) in self.chapters.iter_mut().enumerate() {
            if i + 1 >= n {
                c.signed = false;
            }
            // Keep only the last round per phase until this chapter changes or is reviewed again.
            if !c.pre.is_empty() {
                c.expired_pre = std::mem::take(&mut c.pre);
            }
            if !c.post.is_empty() {
                c.expired_post = std::mem::take(&mut c.post);
            }
        }
    }
    pub fn review(&mut self, n: usize, target: ReviewTarget, record: Record) -> Result<()> {
        record.review.validate()?;
        self.chapter(n)?;
        let c = &mut self.chapters[n - 1];
        let reports = match target {
            ReviewTarget::Outline => {
                c.expired_pre.clear();
                &mut c.pre
            }
            ReviewTarget::Manuscript => {
                ensure!(c.head().count > 0, "请先写正文");
                c.expired_post.clear();
                &mut c.post
            }
            ReviewTarget::Proposal(id) => {
                &mut c
                    .candidates
                    .iter_mut()
                    .find(|p| p.id == id && p.epoch == self.epoch)
                    .ok_or_else(|| anyhow::anyhow!("提案已过期或不存在"))?
                    .reviews
            }
        };
        let conflict = record.review.issues.iter().any(|i| i.level == Level::Block);
        reports.push(record);
        if !matches!(target, ReviewTarget::Proposal(_)) && conflict {
            c.signed = false;
        }
        Ok(())
    }
}
impl Book {
    pub fn propose(
        &mut self,
        n: usize,
        agent: String,
        text: &str,
        at: u64,
        store_text: impl FnOnce(&str) -> Result<String>,
    ) -> Result<u64> {
        let c = self.chapter(n)?;
        c.check_preflight()?;
        ensure!(!text.trim().is_empty(), "候选稿不能为空");
        ensure!(c.candidates.len() < 20, "请先处理已有提案");
        let body = store_text(text)?;
        ensure!(
            body != c.head().body
                && !c
                    .candidates
                    .iter()
                    .any(|p| p.body == body && p.epoch == self.epoch),
            "与已有稿件相同"
        );
        let pid = self.serial + 1;
        self.chapters[n - 1].candidates.push(Proposal {
            id: pid,
            epoch: self.epoch,
            agent,
            date: at,
            body,
            reviews: vec![],
        });
        Ok(pid)
    }
    pub fn resubmit(&mut self, n: usize, pid: u64, at: u64) -> Result<()> {
        let c = self.chapter(n)?;
        c.check_preflight()?;
        let pos = c
            .candidates
            .iter()
            .position(|p| p.id == pid)
            .context("提案已不存在")?;
        let p = &c.candidates[pos];
        ensure!(p.epoch < self.epoch, "仅可重新提交过期候选稿");
        ensure!(p.body != c.head().body, "与当前正文相同，无需提交");
        ensure!(
            !c.candidates
                .iter()
                .any(|q| q.epoch == self.epoch && q.body == p.body),
            "已有相同候选稿，请直接复核"
        );
        let p = &mut self.chapters[n - 1].candidates[pos];
        p.epoch = self.epoch;
        p.id = self.serial + 1;
        p.date = at;
        p.reviews.clear();
        Ok(())
    }

    pub fn accept(
        &mut self,
        n: usize,
        pid: u64,
        at: u64,
        load_text: impl FnOnce(&str) -> Result<String>,
    ) -> Result<()> {
        let c = self.chapter(n)?;
        let pos = c
            .candidates
            .iter()
            .position(|p| p.id == pid)
            .context("提案已不存在")?;
        let p = &c.candidates[pos];
        c.check_accept(p, self.epoch)?;
        let mut v = c.head().clone();
        v.body = p.body.clone();
        v.count = load_text(&p.body)?
            .chars()
            .filter(|c| !c.is_whitespace())
            .count();
        v.reason = format!("采纳 · {}", p.agent);
        v.date = at;
        let pre = std::mem::take(&mut self.chapters[n - 1].pre);
        let reports = self.chapters[n - 1].candidates.remove(pos).reviews;
        self.changed(n);
        let c = &mut self.chapters[n - 1];
        c.versions.push(v);
        c.clear_expired();
        c.pre = pre;
        c.post = reports;
        Ok(())
    }

    pub fn approve(&mut self, n: usize) -> Result<()> {
        self.chapter(n)?.check()?;
        self.chapters[n - 1].signed = true;
        Ok(())
    }

    pub fn dismiss(&mut self, n: usize, proposal: u64) -> Result<()> {
        self.chapter(n)?;
        self.chapters[n - 1].candidates.retain(|p| p.id != proposal);
        Ok(())
    }

    pub fn append(&mut self, version: Version) -> usize {
        let n = self.chapters.len() + 1;
        self.changed(n);
        self.chapters.push(Chapter {
            versions: vec![version],
            ..Default::default()
        });
        n
    }

    pub fn revise(&mut self, n: usize, v: Version) -> Result<()> {
        let old = self.chapter(n)?.head();
        if (&old.title, &old.outline, &old.body) != (&v.title, &v.outline, &v.body) {
            self.push_version(n, v)?;
        }
        Ok(())
    }

    pub fn push_version(&mut self, n: usize, v: Version) -> Result<()> {
        self.chapter(n)?;
        self.changed(n);
        self.chapters[n - 1].clear_expired();
        self.chapters[n - 1].versions.push(v);
        Ok(())
    }

    pub fn restore(&mut self, n: usize, index: usize, at: u64) -> Result<()> {
        let mut v = self
            .chapter(n)?
            .versions
            .get(index)
            .context("历史版本不存在")?
            .clone();
        v.date = at;
        v.reason = "恢复历史".into();
        self.push_version(n, v)
    }
}
