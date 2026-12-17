use crate::{Actor, NovelEngine, Repository, Role};
use anyhow::{Context, Result, ensure};
use novel_domain::{Book, Proposal, Record, Version};
use serde::Serialize;

#[derive(Serialize)]
#[serde(untagged)]
pub enum Outline {
    Book {
        epoch: u64,
        plan: String,
        lore: String,
        toc: Vec<ChapterSummary>,
    },
    Chapter {
        epoch: u64,
        chapter: usize,
        title: String,
        outline: String,
    },
}
#[derive(Serialize)]
pub struct BookSummary {
    pub book: u64,
    pub name: String,
    pub chapters: usize,
    pub epoch: u64,
}
#[derive(Serialize)]
pub struct ChapterSummary {
    pub chapter: usize,
    pub title: String,
    pub count: usize,
    pub signed: bool,
    pub pending: usize,
    pub issues: bool,
}
#[derive(Serialize)]
pub struct Draft {
    pub title: String,
    pub outline: String,
    pub body: String,
}
#[derive(Serialize)]
pub struct Neighbor {
    pub chapter: usize,
    pub outline: String,
    pub excerpt: String,
}
#[derive(Serialize)]
pub struct Related {
    pub chapter: usize,
    pub excerpt: String,
}
#[derive(Serialize)]
pub struct Excerpt {
    pub id: usize,
    pub kind: String,
    pub title: String,
    pub offset: usize,
    pub excerpt: String,
}
#[derive(Serialize)]
pub struct WritingContext {
    pub book: u64,
    pub name: String,
    pub chapter: usize,
    pub epoch: u64,
    pub lore: String,
    pub plan: String,
    pub toc: Vec<ChapterSummary>,
    pub current: Draft,
    pub materials: Vec<Excerpt>,
    pub related: Vec<Related>,
    pub neighbors: Vec<Neighbor>,
    pub pre: Vec<Record>,
    pub post: Vec<Record>,
    pub proposals: Vec<Proposal>,
    pub candidate: Option<String>,
}
#[derive(Serialize)]
pub struct DocumentSummary {
    pub id: usize,
    pub title: String,
    pub kind: String,
    pub at: u64,
    pub count: usize,
    pub shared: bool,
    pub archived: bool,
    pub revision: usize,
}
#[derive(Serialize)]
#[serde(untagged)]
pub enum Materials {
    Catalog {
        epoch: u64,
        materials: Vec<DocumentSummary>,
    },
    Document {
        epoch: u64,
        revision: usize,
        id: usize,
        kind: String,
        title: String,
        body: String,
    },
}
#[derive(Serialize)]
#[serde(untagged)]
pub enum Hit {
    Chapter {
        chapter: usize,
        section: &'static str,
        snippet: String,
    },
    Document {
        material: usize,
        section: String,
        title: String,
        snippet: String,
    },
}
#[derive(Serialize)]
pub struct SearchResults {
    pub epoch: u64,
    pub matches: Vec<Hit>,
}

pub fn catalog(b: &Book, shared_only: bool) -> Vec<DocumentSummary> {
    b.documents
        .materials
        .iter()
        .enumerate()
        .filter(|(_, m)| !shared_only || m.head().visible())
        .map(|(i, m)| {
            let r = m.head();
            DocumentSummary {
                id: i + 1,
                title: r.title.clone(),
                kind: r.kind.clone(),
                at: r.at,
                count: r.count,
                shared: r.shared,
                archived: r.archived,
                revision: m.revision(),
            }
        })
        .collect()
}
pub fn plan(s: &dyn Repository, id: u64, b: &Book) -> Result<String> {
    b.documents
        .plan
        .as_ref()
        .map(|hash| s.text(id, hash))
        .transpose()
        .map(Option::unwrap_or_default)
}
pub fn draft(s: &dyn Repository, id: u64, v: &Version) -> Result<Draft> {
    Ok(Draft {
        title: v.title.clone(),
        outline: s.text(id, &v.outline)?,
        body: s.text(id, &v.body)?,
    })
}
pub fn toc(b: &Book) -> Vec<ChapterSummary> {
    b.chapters
        .iter()
        .enumerate()
        .map(|(i, c)| ChapterSummary {
            chapter: i + 1,
            title: c.head().title.clone(),
            count: c.head().count,
            signed: c.signed,
            pending: c.candidates.len(),
            issues: c.has_conflict(),
        })
        .collect()
}

impl NovelEngine<'_> {
    pub fn books(&self) -> Result<Vec<BookSummary>> {
        self.library(None)
    }

    pub fn editor_library(&self, id: u64, current: &Book) -> Result<Vec<BookSummary>> {
        ensure!(self.actor == Actor::Author, "角色无此工具");
        self.library(Some((id, current)))
    }

    fn library(&self, current: Option<(u64, &Book)>) -> Result<Vec<BookSummary>> {
        self.require_read()?;
        self.repo
            .ids()?
            .into_iter()
            .filter(|id| self.scope().is_none_or(|s| s == *id))
            .map(|book| {
                let loaded;
                let b = match current {
                    Some((id, b)) if id == book => b,
                    _ => {
                        loaded = self.repo.read(book)?;
                        &loaded
                    }
                };
                Ok(BookSummary {
                    book,
                    name: b.name.clone(),
                    chapters: b.chapters.len(),
                    epoch: b.epoch,
                })
            })
            .collect()
    }

    pub fn outline(&self, id: u64, chapter: Option<usize>) -> Result<Outline> {
        let b = self.readable(id)?;
        if let Some(n) = chapter {
            let v = b.chapter(n)?.head();
            return Ok(Outline::Chapter {
                epoch: b.epoch,
                chapter: n,
                title: v.title.clone(),
                outline: self.repo.text(id, &v.outline)?,
            });
        }
        Ok(Outline::Book {
            epoch: b.epoch,
            plan: plan(self.repo, id, &b)?,
            lore: self.repo.text(id, &b.lore)?,
            toc: toc(&b),
        })
    }

    pub fn materials(&self, id: u64, doc: Option<usize>) -> Result<Materials> {
        let b = self.readable(id)?;
        let epoch = b.epoch;
        let author = self.actor == Actor::Author;
        if let Some(i) = doc {
            let m = b
                .material(i)
                .ok()
                .filter(|m| author || m.head().visible())
                .context("资料不可用")?;
            let r = m.head();
            Ok(Materials::Document {
                epoch,
                revision: m.revision(),
                id: i,
                kind: r.kind.clone(),
                title: r.title.clone(),
                body: self.repo.material_text(id, &b, i, m.revision())?,
            })
        } else {
            Ok(Materials::Catalog {
                epoch,
                materials: catalog(&b, !author),
            })
        }
    }

    pub fn search(&self, id: u64, q: &str) -> Result<SearchResults> {
        let b = self.readable(id)?;
        ensure!(!q.trim().is_empty(), "请输入关键词");
        let s = self.repo;
        let mut hits = vec![];
        for (i, c) in b.chapters.iter().enumerate() {
            if c.head().title.contains(q) {
                hits.push(Hit::Chapter {
                    chapter: i + 1,
                    section: "标题",
                    snippet: c.head().title.clone(),
                });
                if hits.len() >= 50 {
                    break;
                }
            }
            for (section, key) in [("正文", &c.head().body), ("细纲", &c.head().outline)] {
                let text = s.text(id, key)?;
                if let Some(pos) = text.find(q) {
                    let before: String = text[..pos]
                        .chars()
                        .rev()
                        .take(70)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect();
                    let after: String = text[pos..].chars().take(140).collect();
                    hits.push(Hit::Chapter {
                        chapter: i + 1,
                        section,
                        snippet: format!("{before}{after}"),
                    });
                    if hits.len() >= 50 {
                        break;
                    }
                }
            }
            if hits.len() >= 50 {
                break;
            }
        }
        for (i, m) in b.documents.materials.iter().enumerate() {
            let r = m.head();
            if self.actor != Actor::Author && !r.visible() {
                continue;
            }
            if hits.len() >= 50 {
                break;
            }
            let text = s.material_text(id, &b, i + 1, m.revision())?;
            if r.title.contains(q) || text.contains(q) {
                let pos = text.find(q).unwrap_or(0);
                let snippet: String = text[pos..].chars().take(210).collect();
                hits.push(Hit::Document {
                    material: i + 1,
                    section: r.kind.clone(),
                    title: r.title.clone(),
                    snippet,
                });
            }
        }

        Ok(SearchResults {
            epoch: b.epoch,
            matches: hits,
        })
    }

    /// Recheck after model inference. Concurrent reviews do not change the content epoch.
    pub fn preflight(&self, id: u64, n: usize, epoch: u64) -> Result<Vec<Record>> {
        let b = self.readable(id)?;
        b.expect(epoch)?;
        let c = b.chapter(n)?;
        c.check_preflight()?;
        Ok(c.pre.clone())
    }

    pub fn context(&self, id: u64, n: usize, pid: Option<u64>) -> Result<WritingContext> {
        let b = self.readable(id)?;
        let s = self.repo;
        let c = b.chapter(n)?;
        let mut neighbors = vec![];
        for j in n.saturating_sub(2).max(1)..=(n + 2).min(b.chapters.len()) {
            if j == n {
                continue;
            }
            let v = b.chapter(j)?.head();
            let body = s.text(id, &v.body)?;
            let excerpt: String = if j < n {
                body.chars()
                    .rev()
                    .take(2500)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect()
            } else {
                body.chars().take(2500).collect()
            };
            neighbors.push(Neighbor {
                chapter: j,
                outline: s.text(id, &v.outline)?,
                excerpt,
            });
        }
        let candidate = if let Some(p) = pid {
            let p = c
                .candidates
                .iter()
                .find(|item| item.id == p && item.epoch == b.epoch)
                .context("提案已过期或不存在")?;
            Some(s.text(id, &p.body)?)
        } else {
            None
        };

        Ok(WritingContext {
            book: id,
            name: b.name.clone(),
            chapter: n,
            epoch: b.epoch,
            lore: s.text(id, &b.lore)?,
            plan: plan(s, id, &b)?,
            toc: toc(&b),
            current: draft(s, id, c.head())?,
            materials: self.material_context(id, &b, n)?,
            related: self.recall(id, &b, n)?,
            neighbors,
            pre: c.pre.clone(),
            post: c.post.clone(),
            proposals: c.candidates.clone(),
            candidate,
        })
    }

    pub fn submission(&self, id: u64, n: usize) -> Result<Submission> {
        self.check_scope(id)?;
        ensure!(
            matches!(
                self.actor,
                Actor::Author
                    | Actor::Agent {
                        role: Role::Publisher,
                        ..
                    }
            ),
            "角色无此工具"
        );
        let b = self.repo.read(id)?;
        submission(self.repo, id, &b, n)
    }
}

#[derive(Serialize)]
pub struct Submission {
    pub book: u64,
    pub name: String,
    pub epoch: u64,
    pub chapter: usize,
    pub title: String,
    pub body: String,
    pub sha256: String,
    pub version: usize,
    pub count: usize,
}

pub fn submission(s: &dyn Repository, id: u64, b: &Book, n: usize) -> Result<Submission> {
    let c = b.chapter(n)?;
    ensure!(c.signed, "请先在写作台确认定稿");
    c.check()?;
    let v = c.head();
    Ok(Submission {
        book: id,
        name: b.name.clone(),
        epoch: b.epoch,
        chapter: n,
        title: v.title.clone(),
        body: s.text(id, &v.body)?,
        sha256: v.body.clone(),
        version: c.versions.len(),
        count: v.count,
    })
}
