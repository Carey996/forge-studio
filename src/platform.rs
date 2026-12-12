// A handoff contains only the selected signed version. Nothing here contacts a platform.
use crate::store::{Store, atomic, now};
use anyhow::{Result, bail, ensure};
use novel_domain::Book;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

pub fn portal(platform: &str) -> Result<&'static str> {
    match platform {
        "qidian" => Ok("https://write.qq.com/"),
        "fanqie" => Ok("https://fanqienovel.com/main/writer/book-manage"),
        _ => bail!("未知投稿平台"),
    }
}
fn filename(text: &str) -> String {
    let clean: String = text
        .chars()
        .take(45)
        .map(|c| {
            if c.is_control() || "\\/:*?\"<>|.".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = clean.trim();
    if name.is_empty() || name.chars().all(|c| c == '_' || c.is_whitespace()) {
        return "未命名".into();
    }
    let upper = name.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            matches!(
                upper.strip_prefix(prefix),
                Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            )
        })
    {
        return format!("_{name}");
    }
    name.to_owned()
}
pub fn packet(submission: novel_engine::Submission, platform: &str) -> Result<Value> {
    let mut packet = serde_json::to_value(submission)?;
    packet["schema"] = json!("forge.draft.v1");
    packet["platform"] = json!(platform);
    packet["portal"] = json!(portal(platform)?);
    Ok(packet)
}
impl Store {
    pub fn pack(&self, id: u64, b: &Book, platform: &str) -> Result<PathBuf> {
        portal(platform)?;
        let base = self.root.join("导出");
        ensure!(!base.is_symlink(), "目录异常");
        fs::create_dir_all(&base)?;
        let dir = base.join(format!("{platform}-{id}-{}", now()));
        let name = filename(&b.name);
        let mut chapters = Vec::new();
        let mut skipped = Vec::new();
        for (index, c) in b.chapters.iter().enumerate() {
            let n = index + 1;
            if !c.signed || c.check().is_err() {
                skipped.push(n);
                continue;
            }
            let mut packet = packet(novel_engine::submission(self, id, b, n)?, platform)?;
            let title = filename(&c.head().title);
            let heading = format!("第{n:03}章 {title}");
            packet["file"] = json!(format!("chapters/{name}/{heading}.txt"));
            packet["heading"] = json!(heading);
            chapters.push(packet);
        }
        ensure!(!chapters.is_empty(), "没有可导出的定稿");
        fs::create_dir(&dir)?;
        fs::create_dir_all(dir.join("chapters").join(name))?;
        for c in &mut chapters {
            atomic(
                &dir.join(c["file"].as_str().unwrap()),
                format!(
                    "{}\n\n{}",
                    c["heading"].as_str().unwrap(),
                    c["body"].as_str().unwrap()
                )
                .as_bytes(),
            )?;
            c.as_object_mut().unwrap().remove("body");
        }
        atomic(
            &dir.join("manifest.json"),
            &serde_json::to_vec_pretty(
                &json!({"platform":platform,"chapters":chapters,"skipped":skipped}),
            )?,
        )?;
        Ok(dir)
    }
}
