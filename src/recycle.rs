// Local author actions only. All mutations run under Store's exclusive lock.
use crate::store::{Store, atomic, secure};
use anyhow::{Context, Result, ensure};
use novel_domain::{Book, Chapter, RecycledChapter};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

fn check(b: &Book, a: &Value) -> Result<()> {
    ensure!(
        a["epoch"] == b.epoch && a["serial"] == b.serial,
        "内容已变化，请刷新并重新确认"
    );
    Ok(())
}

impl Store {
    fn deleted_dir(&self, id: u64) -> Result<PathBuf> {
        let path = self.root.join(format!("book-{id}.deleted"));
        secure(&path)?;
        Ok(path)
    }

    // Reserve deleted ids too: workspace bindings and scoped MCP services use book ids.
    pub(crate) fn next_book_id(&self) -> Result<u64> {
        let mut max = 0;
        for item in fs::read_dir(&self.root)? {
            let item = item?;
            let name = item.file_name();
            if let Some(raw) = name.to_str().and_then(|n| n.strip_prefix("book-"))
                && let Ok(id) = raw.strip_suffix(".deleted").unwrap_or(raw).parse::<u64>()
            {
                secure(&item.path())?;
                if item.path().join("book.json").is_file() {
                    max = max.max(id);
                }
            }
        }
        max.checked_add(1).context("编号已满")
    }

    pub(crate) fn trash_list(&self, active: Option<u64>) -> Result<Value> {
        let mut books = Vec::new();
        for item in fs::read_dir(&self.root)? {
            let name = item?.file_name();
            let Some(id) = name.to_str().and_then(|n| {
                n.strip_prefix("book-")?
                    .strip_suffix(".deleted")?
                    .parse::<u64>()
                    .ok()
            }) else {
                continue;
            };
            let b = Self::read_manifest(&self.deleted_dir(id)?.join("book.json"))?;
            books.push(json!({"book":id,"name":b.name,"count":b.chapters.len(),"epoch":b.epoch,"serial":b.serial}));
        }
        books.sort_by_key(|v| v["book"].as_u64());
        let mut chapters = Vec::new();
        if let Some(id) = active {
            let b = self.read(id)?;
            for entry in b.recycled.iter().rev() {
                let v = entry.chapter.versions.last().context("回收站章节损坏")?;
                chapters.push(json!({"book":id,"token":entry.token,"chapter":entry.position,"title":v.title,"count":v.count,"epoch":b.epoch,"serial":b.serial}));
            }
        }
        Ok(json!({"books":books,"chapters":chapters}))
    }

    pub(crate) fn recycle_book(&self, id: u64, a: &Value, restore: bool) -> Result<()> {
        let active = self.dir(id)?;
        let deleted = self.deleted_dir(id)?;
        if restore {
            ensure!(!active.try_exists()?, "该作品编号已被占用，未覆盖");
            let manifest = deleted.join("book.json");
            let mut b = Self::read_manifest(&manifest)?;
            check(&b, a)?;
            // Invalidate tasks from before deletion before making the book visible.
            b.epoch += 1;
            b.serial += 1;
            atomic(&manifest, &serde_json::to_vec_pretty(&b)?)?;
            fs::rename(deleted, active).context("恢复失败，请刷新回收站重试")?;
        } else {
            check(&self.read(id)?, a)?;
            ensure!(!deleted.try_exists()?, "回收站中已有同编号作品，未覆盖");
            fs::rename(active, deleted).context("无法移入回收站，请检查文件是否被占用")?;
        }
        Ok(())
    }

    pub(crate) fn recycle_chapter(&self, id: u64, a: &Value, restore: bool) -> Result<usize> {
        let mut b = self.read(id)?;
        check(&b, a)?;
        let n = if restore {
            let token = a["token"].as_u64().context("请选择要恢复的章节")?;
            let index = b
                .recycled
                .iter()
                .position(|r| r.token == token)
                .context("章节已恢复或不存在")?;
            let entry = b.recycled.remove(index);
            ensure!(!entry.chapter.versions.is_empty(), "原章节没有可恢复的版本");
            if b.chapters.len() == 1
                && b.chapters[0].versions.len() == 1
                && b.chapters[0].candidates.is_empty()
                && b.chapters[0].pre.is_empty()
                && !b.documents.links.contains_key("body:1")
                && !b.documents.links.contains_key("outline:1")
                && b.chapters[0].head().reason == "删除末章后占位"
            {
                b.chapters.clear();
            }
            let missing = b
                .recycled
                .iter()
                .filter(|r| r.position < entry.position)
                .count();
            let n = entry
                .position
                .saturating_sub(missing)
                .clamp(1, b.chapters.len() + 1);
            for i in (n..=b.chapters.len()).rev() {
                move_links(&mut b, i, i + 1);
            }
            for (target, link) in [("body", entry.body_link), ("outline", entry.outline_link)] {
                if let Some(link) = link {
                    ensure!(
                        !b.documents
                            .links
                            .values()
                            .any(|other| other.provider == link.provider
                                && other.document == link.document
                                && other.name == link.name),
                        "原云文档已关联其他内容，请先解除该关联再恢复"
                    );
                    b.documents.links.insert(format!("{target}:{n}"), link);
                }
            }
            b.chapters.insert(n - 1, entry.chapter);
            n
        } else {
            let n = a["chapter"].as_u64().context("请选择章节")? as usize;
            b.chapter(n)?;
            // Count deleted slots too so restoring in any order preserves the original sequence.
            let mut slots: Vec<_> = b.recycled.iter().map(|r| r.position).collect();
            slots.sort_unstable();
            let mut position = n;
            for slot in slots {
                if slot > position {
                    break;
                }
                position += 1;
            }
            let chapter = b.chapters.remove(n - 1);
            b.recycled.push(RecycledChapter {
                token: b.serial + 1,
                position,
                chapter,
                body_link: b.documents.links.remove(&format!("body:{n}")),
                outline_link: b.documents.links.remove(&format!("outline:{n}")),
            });
            for i in n..=b.chapters.len() {
                move_links(&mut b, i + 1, i);
            }
            if b.chapters.is_empty() {
                let v = novel_engine::version(self, id, "未命名章节", "", "", "删除末章后占位")?;
                b.chapters.push(Chapter {
                    versions: vec![v],
                    ..Default::default()
                });
            }
            n
        };
        b.changed(n);
        self.commit(id, &mut b)?;
        Ok(n.min(b.chapters.len()))
    }
}

fn move_links(b: &mut Book, from: usize, to: usize) {
    for target in ["body", "outline"] {
        if let Some(link) = b.documents.links.remove(&format!("{target}:{from}")) {
            b.documents.links.insert(format!("{target}:{to}"), link);
        }
    }
}
