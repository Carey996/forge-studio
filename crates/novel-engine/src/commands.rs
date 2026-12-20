use crate::{Actor, NovelEngine, Repository, Role};
use anyhow::{Context, Result, ensure};
use novel_domain::{Book, KINDS, Material, Record, Review, ReviewTarget, Revision, Version};

pub struct DocumentEdit<'a> {
    pub existing: Option<(usize, usize)>,
    pub kind: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub shared: bool,
    pub archived: bool,
}

pub enum Command<'a> {
    Save {
        title: &'a str,
        outline: &'a str,
        body: &'a str,
    },
    Append {
        title: &'a str,
        outline: &'a str,
    },
    Settings {
        name: &'a str,
        lore: &'a str,
        plan: Option<&'a str>,
    },
    SaveDocuments(Vec<DocumentEdit<'a>>),
    Restore(usize),
    Approve,
    Dismiss(u64),
    Accept(u64),
    Resubmit(u64),
    Propose {
        agent: &'a str,
        body: &'a str,
    },
    Reviews {
        target: ReviewTarget,
        reports: Vec<(String, Review)>,
    },
    Review {
        agent: &'a str,
        target: ReviewTarget,
        report: Review,
    },
}

pub struct Change {
    pub chapter: usize,
    pub epoch: u64,
    pub proposal: Option<u64>,
}

fn agent_name(name: &str) -> Result<String> {
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 80,
        "Agent 名称应为 1–80 个字符"
    );
    Ok(name.into())
}

pub fn label(s: &str) -> Result<String> {
    ensure!(
        !s.trim().is_empty() && s.chars().count() <= 120 && !s.contains(['\r', '\n']),
        "名称应为 1–120 个字符"
    );
    Ok(s.trim().into())
}

pub fn version(
    repo: &dyn Repository,
    id: u64,
    title: &str,
    outline: &str,
    body: &str,
    reason: &str,
) -> Result<Version> {
    Ok(Version {
        title: label(title)?,
        outline: repo.put(id, outline)?,
        body: repo.put(id, body)?,
        reason: reason.into(),
        date: repo.now(),
        count: body.chars().filter(|c| !c.is_whitespace()).count(),
    })
}

impl NovelEngine<'_> {
    pub fn execute(&self, id: u64, n: usize, epoch: u64, command: Command<'_>) -> Result<Change> {
        self.commit_command(id, Some(n), epoch, command)
            .map(|(change, _)| change)
    }

    /// Only an author can receive the entire manifest, including private documents.
    pub fn edit(
        &self,
        id: u64,
        chapter: Option<usize>,
        epoch: u64,
        command: Command<'_>,
    ) -> Result<(usize, Book)> {
        ensure!(self.actor == Actor::Author, "角色无此工具");
        let (change, book) = self.commit_command(id, chapter, epoch, command)?;
        Ok((change.chapter, book))
    }

    fn commit_command(
        &self,
        id: u64,
        chapter: Option<usize>,
        epoch: u64,
        command: Command<'_>,
    ) -> Result<(Change, Book)> {
        self.check_scope(id)?;
        let required = match &command {
            Command::Propose { .. } => Some(Role::Writer),
            Command::Review { .. } | Command::Reviews { .. } => Some(Role::Reviewer),
            _ => None,
        };
        let actual = match self.actor {
            Actor::Author => None,
            Actor::Agent { role, .. } => Some(role),
        };
        ensure!(required == actual, "角色无此工具");
        let s = self.repo;
        let mut b = s.read(id)?;
        b.expect(epoch)?;
        let mut n = chapter.unwrap_or(b.chapters.len());
        b.chapter(n)?;
        let at = s.now();
        let mut proposal = None;
        let saving = matches!(command, Command::Save { .. });
        match command {
            Command::Save {
                title,
                outline,
                body,
            } => b.revise(n, version(s, id, title, outline, body, "编辑保存")?)?,
            Command::Append { title, outline } => {
                n = b.append(version(s, id, title, outline, "", "新建章节")?)
            }
            Command::Restore(index) => b.restore(n, index, at)?,
            Command::Approve => b.approve(n)?,
            Command::Dismiss(pid) => b.dismiss(n, pid)?,
            Command::Resubmit(pid) => b.resubmit(n, pid, at)?,
            Command::Accept(pid) => b.accept(n, pid, at, |hash| s.text(id, hash))?,
            Command::Propose { agent, body } => {
                proposal =
                    Some(b.propose(n, agent_name(agent)?, body, at, |text| s.put(id, text))?);
            }
            Command::Reviews { target, reports } => {
                ensure!(!reports.is_empty(), "缺少校验报告");
                for (agent, review) in reports {
                    b.review(
                        n,
                        target,
                        Record {
                            agent: agent_name(&agent)?,
                            date: at,
                            review,
                        },
                    )?;
                }
            }
            Command::Review {
                agent,
                target,
                report,
            } => b.review(
                n,
                target,
                Record {
                    agent: agent_name(agent)?,
                    date: at,
                    review: report,
                },
            )?,
            Command::Settings { name, lore, plan } => {
                let name = label(name)?;
                let lore = s.put(id, lore)?;
                let plan = match plan {
                    None => b.documents.plan.clone(),
                    Some("") => None,
                    Some(text) => Some(s.put(id, text)?),
                };
                if b.lore == lore && b.documents.plan == plan && b.name != name {
                    b.changed(1);
                }
                b.save_references(lore, plan, at);
                b.name = name;
            }
            Command::SaveDocuments(edits) => {
                ensure!(
                    (1..=1000).contains(&edits.len()),
                    "一次可导入 1–1000 份资料"
                );
                for edit in edits {
                    stage_document(s, id, &mut b, edit)?;
                }
            }
        }
        if !saving || b.epoch != epoch {
            s.commit(id, &mut b)?;
        }
        Ok((
            Change {
                chapter: n,
                epoch: b.epoch,
                proposal,
            },
            b,
        ))
    }
}

/// Also used by cloud pulls, which commit the new revision and link together.
pub fn stage_document(
    s: &dyn Repository,
    book: u64,
    b: &mut Book,
    edit: DocumentEdit<'_>,
) -> Result<usize> {
    let docs = &mut b.documents.materials;
    let (id, old) = match edit.existing {
        Some((id, version)) => {
            let m = docs.get(id.wrapping_sub(1)).context("资料不存在")?;
            ensure!(
                m.revision() == version,
                "资料已变化，请另存为新文档或重新打开"
            );
            (id, Some(m.head()))
        }
        None => (docs.len() + 1, None),
    };
    let text = edit.body;
    ensure!(text.len() <= 2_000_000, "单份资料不能超过 2 MB");
    ensure!(KINDS.contains(&edit.kind), "资料索引无效");
    let mut rev = Revision {
        kind: edit.kind.into(),
        title: label(edit.title)?,
        shared: edit.shared,
        archived: edit.archived,
        hash: s.digest(text),
        count: text.chars().filter(|c| !c.is_whitespace()).count(),
        at: old.map_or(0, |r| r.at),
    };
    if old == Some(&rev) {
        return Ok(id);
    }
    let affects_agent = old.is_some_and(Revision::visible) || rev.visible();
    rev.at = s.now();
    let version = docs.get(id - 1).map_or(1, |m| m.revision() + 1);
    s.put_material(book, id, version, &rev, text)?;
    if old.is_none() {
        docs.push(Material::default());
    }
    docs[id - 1].versions.push(rev);
    if affects_agent {
        b.changed(1);
    }
    Ok(id)
}

/// Planning writes have their own narrow authorization. They never accept a manuscript
/// body, sharing flags or a book name from the caller.
pub enum OutlineTarget {
    Plan,
    Lore,
    Chapter(usize),
}
impl NovelEngine<'_> {
    fn planning_book(&self, id: u64, epoch: u64) -> Result<Book> {
        ensure!(
            self.actor
                == Actor::Agent {
                    role: Role::Planner,
                    scope: Some(id)
                },
            "策划写入需要绑定本书"
        );
        let b = self.readable(id)?;
        b.expect(epoch)?;
        Ok(b)
    }
    pub fn save_outline(
        &self,
        id: u64,
        epoch: u64,
        target: OutlineTarget,
        text: &str,
    ) -> Result<u64> {
        let mut b = self.planning_book(id, epoch)?;
        ensure!(!text.trim().is_empty(), "内容不能为空");
        let at = self.repo.now();
        match target {
            OutlineTarget::Chapter(n) => {
                let mut v = b.chapter(n)?.head().clone();
                v.outline = self.repo.put(id, text)?;
                v.date = at;
                v.reason = "MCP 策划 · 修改细纲".into();
                b.revise(n, v)?;
            }
            OutlineTarget::Plan => {
                b.save_references(b.lore.clone(), Some(self.repo.put(id, text)?), at)
            }
            OutlineTarget::Lore => {
                b.save_references(self.repo.put(id, text)?, b.documents.plan.clone(), at)
            }
        }
        if b.epoch != epoch {
            self.repo.commit(id, &mut b)?;
        }
        Ok(b.epoch)
    }
    pub fn save_material(
        &self,
        id: u64,
        epoch: u64,
        existing: Option<(usize, usize)>,
        kind: &str,
        title: &str,
        body: &str,
    ) -> Result<(u64, usize, usize)> {
        let mut b = self.planning_book(id, epoch)?;
        ensure!(!body.trim().is_empty(), "内容不能为空");
        if let Some((doc, _)) = existing {
            ensure!(
                b.material(doc).is_ok_and(|m| m.head().visible()),
                "资料不可用"
            );
        }
        let doc = stage_document(
            self.repo,
            id,
            &mut b,
            DocumentEdit {
                existing,
                kind,
                title,
                body,
                shared: true,
                archived: false,
            },
        )?;
        if b.epoch != epoch {
            self.repo.commit(id, &mut b)?;
        }
        Ok((b.epoch, doc, b.material(doc)?.revision()))
    }
}
