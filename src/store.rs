use crate::sample;
use anyhow::{Context, Result, ensure};
use fs2::FileExt;
use novel_domain::*;
use novel_engine::{self as engine, Repository, label};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub fn default_root() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("FORGE_HOME") {
        return Ok(PathBuf::from(path));
    }
    Ok(crate::system::home()
        .context("请设置 FORGE_HOME")?
        .join("Documents/叙炉书库"))
}
pub(crate) fn secure(path: &Path) -> Result<()> {
    ensure!(!path.is_symlink(), "不支持符号链接");
    Ok(())
}
pub(crate) fn directory(path: &Path) -> Result<()> {
    secure(path)?;
    fs::create_dir_all(path)?;
    Ok(())
}
pub(crate) fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    secure(&tmp)?;
    if tmp.exists() {
        fs::remove_file(&tmp)?;
    }
    let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(())
}
pub(crate) fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
// A single OS file lock spans read, validation and manifest replacement, including across MCP processes.
pub struct Store {
    pub root: PathBuf,
    _lock: File,
}
impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        directory(root)?;
        let path = root.join(".lock");
        secure(&path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        lock.lock_exclusive()?;
        let s = Self {
            root: root.canonicalize()?,
            _lock: lock,
        };
        if s.ids()?.is_empty() {
            s.seed()?;
        }
        Ok(s)
    }
    pub fn ids(&self) -> Result<Vec<u64>> {
        let mut ids = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            if let Some(id) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.strip_prefix("book-"))
                .and_then(|s| s.parse::<u64>().ok())
            {
                secure(&entry.path())?;
                if entry.path().join("book.json").is_file() {
                    ids.push(id);
                }
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }
    pub(crate) fn dir(&self, id: u64) -> Result<PathBuf> {
        let path = self.root.join(format!("book-{id}"));
        secure(&path)?;
        Ok(path)
    }
    pub fn read(&self, id: u64) -> Result<Book> {
        let path = self.dir(id)?.join("book.json");
        secure(&path)?;
        let book: Book = serde_json::from_slice(&fs::read(path).context("无法读取作品")?)?;
        ensure!(
            !book.chapters.is_empty() && book.chapters.iter().all(|c| !c.versions.is_empty()),
            "章节索引损坏"
        );
        book.validate_materials()?;
        Ok(book)
    }
    pub fn commit(&self, id: u64, b: &mut Book) -> Result<()> {
        b.serial += 1;
        atomic(
            &self.dir(id)?.join("book.json"),
            &serde_json::to_vec_pretty(b)?,
        )
    }
    // Only typed IDs and verified content hashes are allowed in paths.
    fn blob_path(&self, id: u64, hash: &str) -> Result<PathBuf> {
        ensure!(
            hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()),
            "无效文件标识"
        );
        let p = self.dir(id)?.join("稿件");
        directory(&p)?;
        let path = p.join(format!("{hash}.md"));
        secure(&path)?;
        Ok(path)
    }
    pub fn text(&self, id: u64, hash: &str) -> Result<String> {
        let data = fs::read_to_string(self.blob_path(id, hash)?)?;
        ensure!(
            digest(&data) == hash,
            "稿件校验失败，请从备份恢复。请勿直接修改版本文件"
        );
        Ok(data)
    }
    pub fn put(&self, id: u64, text: &str) -> Result<String> {
        ensure!(text.len() <= 2_000_000, "单个文件不能超过 2 MB");
        let hash = digest(text);
        let path = self.blob_path(id, &hash)?;
        if !path.exists() {
            atomic(&path, text.as_bytes())?;
        } else {
            self.text(id, &hash)?;
        }
        Ok(hash)
    }
    fn seed(&self) -> Result<()> {
        let mut chapters = Vec::new();
        for (i, (t, o, x)) in sample::chapters().into_iter().enumerate() {
            chapters.push(Chapter {
                versions: vec![engine::version(self, 1, t, o, x, "示例原稿")?],
                signed: i < 4,
                ..Default::default()
            });
        }
        let mut b = Book {
            name: "雾港来信".into(),
            documents: Default::default(),
            lore: self.put(1, sample::LORE)?,
            epoch: 1,
            serial: 0,
            chapters,
        };
        b.review(
            5,
            ReviewTarget::Outline,
            Record {
                agent: "提纲校验 · 示例".into(),
                date: now(),
                review: Review {
                    summary: "细纲与已知设定相符。".into(),
                    issues: vec![],
                },
            },
        )?;
        b.review(
            5,
            ReviewTarget::Manuscript,
            Record {
                agent: "连续性校验 · 示例".into(),
                date: now(),
                review: Review {
                    summary: "发现一处时间冲突。".into(),
                    issues: vec![sample::conflict()],
                },
            },
        )?;
        self.commit(1, &mut b)
    }
    pub fn create(
        &self,
        name: &str,
        lore: &str,
        files: Option<&[Value]>,
        workspace: Option<&Path>,
    ) -> Result<u64> {
        let name = label(name)?;
        let id = self
            .ids()?
            .last()
            .copied()
            .unwrap_or_default()
            .checked_add(1)
            .context("编号已满")?;
        let mut chapters = vec![];
        if let Some(parts) = files {
            ensure!(
                !parts.is_empty() && parts.len() <= 1000,
                "一次可导入 1–1000 章"
            );
            for part in parts {
                let title = part["title"].as_str().context("缺少章名")?;
                let body = part["body"].as_str().context("缺少正文")?;
                let v = engine::version(
                    self,
                    id,
                    title,
                    part["outline"].as_str().unwrap_or(""),
                    body,
                    "导入原稿",
                )?;
                chapters.push(Chapter {
                    versions: vec![v],
                    ..Default::default()
                });
            }
        } else {
            chapters.push(Chapter {
                versions: vec![engine::version(self, id, "未命名章节", "", "", "新建章节")?],
                ..Default::default()
            });
        }
        let lore = self.put(id, lore)?;
        self.bind_workspace(id, workspace)?;
        self.commit(
            id,
            &mut Book {
                name,
                documents: Default::default(),
                lore,
                epoch: 1,
                serial: 0,
                chapters,
            },
        )?;
        Ok(id)
    }
    pub fn export(&self, id: u64, b: &Book) -> Result<PathBuf> {
        let base = self.root.join("导出");
        directory(&base)?;
        self.export_into(id, b, &base, false)
    }
    pub fn export_into(
        &self,
        id: u64,
        b: &Book,
        base: &Path,
        shared_only: bool,
    ) -> Result<PathBuf> {
        let dir = base.join(format!("作品{id}-{}", now()));
        fs::create_dir(&dir)?;
        let mut doc = format!("# {}\n", b.name);
        let mut outline = String::new();
        for (i, c) in b.chapters.iter().enumerate() {
            let h = c.head();
            let title = format!("第{:03}章 {}", i + 1, h.title);
            let body = self.text(id, &h.body)?;
            let chapter = format!("## {title}\n\n{body}\n");
            doc.push_str(&format!("\n{chapter}"));
            outline.push_str(&format!("## {title}\n\n{}\n\n", self.text(id, &h.outline)?));
            atomic(
                &dir.join(format!("第{:03}章.md", i + 1)),
                chapter.as_bytes(),
            )?;
        }
        atomic(&dir.join("全书.md"), doc.as_bytes())?;
        atomic(&dir.join("细纲.md"), outline.as_bytes())?;
        atomic(
            &dir.join("全书大纲.md"),
            engine::plan(self, id, b)?.as_bytes(),
        )?;
        atomic(&dir.join("故事设定.md"), self.text(id, &b.lore)?.as_bytes())?;
        self.export_materials(id, b, &dir, shared_only)?;
        Ok(dir)
    }
}

impl Repository for Store {
    fn ids(&self) -> Result<Vec<u64>> {
        self.ids()
    }
    fn read(&self, id: u64) -> Result<Book> {
        self.read(id)
    }
    fn commit(&self, id: u64, b: &mut Book) -> Result<()> {
        self.commit(id, b)
    }
    fn text(&self, id: u64, hash: &str) -> Result<String> {
        self.text(id, hash)
    }
    fn put(&self, id: u64, text: &str) -> Result<String> {
        self.put(id, text)
    }
    fn material_text(&self, id: u64, b: &Book, doc: usize, version: usize) -> Result<String> {
        self.material_text(id, b, doc, version)
    }
    fn put_material(
        &self,
        id: u64,
        doc: usize,
        version: usize,
        rev: &Revision,
        text: &str,
    ) -> Result<()> {
        let path = self.material_path(id, doc, version, rev)?;
        if path.try_exists()? {
            ensure!(fs::read_to_string(path)? == text, "资料文件冲突");
        } else {
            atomic(&path, text.as_bytes())?;
        }
        Ok(())
    }
    fn digest(&self, text: &str) -> String {
        digest(text)
    }
    fn now(&self) -> u64 {
        now()
    }
}
