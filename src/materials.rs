// Project documents have stable book-local IDs. A revision points at an immutable
// Markdown file, so updating the manifest is the only visible commit.
use crate::store::{Store, atomic, digest, directory, secure};
use anyhow::{Context, Result, ensure};
use novel_domain::{Book, KINDS, Revision};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

fn filename(title: &str) -> String {
    title
        .chars()
        .take(48)
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect()
}
impl Store {
    pub(crate) fn material_path(
        &self,
        book: u64,
        id: usize,
        version: usize,
        r: &Revision,
    ) -> Result<PathBuf> {
        ensure!(
            KINDS.contains(&r.kind.as_str())
                && r.hash.len() == 64
                && r.hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "资料索引无效"
        );
        let mut path = self.dir(book)?.join("资料");
        directory(&path)?;
        path.push(&r.kind);
        directory(&path)?;
        path.push(format!(
            "{id:04}-{}-v{version}-{}.md",
            filename(&r.title),
            &r.hash[..12]
        ));
        secure(&path)?;
        Ok(path)
    }
    pub fn material_text(&self, book: u64, b: &Book, id: usize, version: usize) -> Result<String> {
        let r = b
            .material(id)?
            .versions
            .get(version.wrapping_sub(1))
            .context("资料版本不存在")?;
        let text = fs::read_to_string(self.material_path(book, id, version, r)?)?;
        ensure!(digest(&text) == r.hash, "资料文件已被改动，请从备份恢复");
        Ok(text)
    }
    pub fn material_view(
        &self,
        book: u64,
        b: &Book,
        id: usize,
        version: Option<usize>,
    ) -> Result<Value> {
        let m = b.material(id)?;
        let v = version.unwrap_or(m.revision());
        let body = self.material_text(book, b, id, v)?;
        let r = &m.versions[v - 1];
        Ok(
            json!({"id":id,"revision":m.revision(),"kind":r.kind,"currentKind":m.head().kind,"title":r.title,"body":body,"shared":m.head().shared,"archived":m.head().archived,"dates":m.versions.iter().map(|v|v.at).collect::<Vec<_>>() }),
        )
    }
    pub(crate) fn export_materials(
        &self,
        book: u64,
        b: &Book,
        dir: &std::path::Path,
        shared_only: bool,
    ) -> Result<()> {
        for (i, m) in b.documents.materials.iter().enumerate() {
            let r = m.head();
            if r.archived || (shared_only && !r.shared) {
                continue;
            }
            let body = self.material_text(book, b, i + 1, m.revision())?;
            let out = dir.join("资料").join(&r.kind);
            fs::create_dir_all(&out)?;
            atomic(
                &out.join(format!("{:04}-{}.md", i + 1, filename(&r.title))),
                body.as_bytes(),
            )?;
        }
        Ok(())
    }
}
