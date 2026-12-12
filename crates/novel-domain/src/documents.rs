use crate::Book;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Folder {
    pub server: String,
    provider: String,
    endpoint: String,
    pub id: String,
    pub title: String,
    pub binding: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Link {
    binding: Option<String>,
    pub name: String,
    pub provider: String,
    pub document: String,
    endpoint: String,
    base: String,
    pub at: u64,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Documents {
    pub folder: Option<Folder>,
    pub materials: Vec<Material>,
    pub plan: Option<String>,
    pub links: BTreeMap<String, Link>,
    pub history: Vec<Reference>,
}

#[derive(Serialize, Deserialize)]
pub struct Reference {
    pub at: u64,
    pub lore: String,
    pub plan: Option<String>,
}
impl Documents {
    pub fn active(&self, link: &Link) -> bool {
        match &self.folder {
            Some(f) => {
                link.binding.as_ref() == Some(&f.binding)
                    && link.name == f.server
                    && link.provider == f.provider
                    && link.endpoint == f.endpoint
            }
            None => link.binding.is_none() && link.provider == "mcp",
        }
    }
    pub fn link(&self, key: &str) -> Option<&Link> {
        self.links.get(key).filter(|l| self.active(l))
    }
    pub fn active_links(&self) -> BTreeMap<&str, &Link> {
        self.links
            .iter()
            .filter(|(_, l)| self.active(l))
            .map(|(k, l)| (k.as_str(), l))
            .collect()
    }
}
pub const PLANNING: &str = "创作策划";
pub const RESEARCH: &str = "调研资料";
pub const KINDS: [&str; 10] = [
    "人物设定",
    "参考资料",
    "世界观",
    "时间线",
    "地点与势力",
    "伏笔",
    "分卷大纲",
    PLANNING,
    RESEARCH,
    "其他",
];
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Revision {
    pub kind: String,
    pub title: String,
    pub shared: bool,
    pub archived: bool,
    pub at: u64,
    pub count: usize,
    pub hash: String,
}
#[derive(Serialize, Deserialize, Default)]
pub struct Material {
    pub versions: Vec<Revision>,
}

impl Material {
    pub fn head(&self) -> &Revision {
        self.versions.last().expect("validated document")
    }
    pub fn revision(&self) -> usize {
        self.versions.len()
    }
}
impl Book {
    pub fn material(&self, id: usize) -> Result<&Material> {
        self.documents
            .materials
            .get(id.wrapping_sub(1))
            .context("资料不存在")
    }
    pub fn validate_materials(&self) -> Result<()> {
        for m in &self.documents.materials {
            ensure!(!m.versions.is_empty(), "资料索引损坏");
        }
        Ok(())
    }
}
impl Book {
    pub fn save_references(&mut self, lore: String, plan: Option<String>, at: u64) {
        if self.lore == lore && self.documents.plan == plan {
            return;
        }
        self.documents.history.push(Reference {
            at,
            lore: std::mem::replace(&mut self.lore, lore),
            plan: std::mem::replace(&mut self.documents.plan, plan),
        });
        self.changed(1);
    }
}

impl Revision {
    pub fn visible(&self) -> bool {
        self.shared && !self.archived
    }
}
