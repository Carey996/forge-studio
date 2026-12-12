// Bindings are local to this machine and library. Treat a book manifest as data,
// never as authorization to launch a CLI in a directory named by the manifest.
use crate::store::{Store, atomic, digest, directory, secure};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

type Bindings = BTreeMap<u64, PathBuf>;

impl Store {
    fn bindings_file(&self) -> Result<PathBuf> {
        let key = digest(self.root.to_str().context("书库路径编码异常")?);
        Ok(crate::system::config()?
            .join("workspaces")
            .join(format!("{key}.json")))
    }
    fn bindings(&self) -> Result<Bindings> {
        let path = self.bindings_file()?;
        secure(&path)?;
        if !path.try_exists()? {
            return Ok(Bindings::new());
        }
        serde_json::from_slice(&fs::read(path)?).context("本机工作区配置损坏，已暂停启动外部 Agent")
    }
    fn default_workspace(&self, id: u64) -> PathBuf {
        self.root.join("工作区").join(format!("作品-{id}"))
    }
    fn ready(&self, path: &Path, custom: bool) -> Result<()> {
        if !custom {
            directory(&self.root.join("工作区"))?;
            directory(path)?;
        }
        ensure!(
            path.is_absolute() && path.is_dir() && path.canonicalize()? == path,
            "工作区已移动或不可用，请在「工作区」重新绑定"
        );
        Ok(())
    }
    pub fn workspace_view(&self, id: u64) -> Value {
        let paths = match self.bindings() {
            Ok(paths) => paths,
            Err(e) => return json!({"error":e.to_string()}),
        };
        let custom = paths.contains_key(&id);
        let path = paths
            .get(&id)
            .cloned()
            .unwrap_or_else(|| self.default_workspace(id));
        let error = self.ready(&path, custom).err().map(|e| e.to_string());
        json!({"path":path,"custom":custom,"error":error})
    }
    pub fn agent_workspace(&self, id: u64) -> Result<PathBuf> {
        let paths = self.bindings()?;
        let path = paths
            .get(&id)
            .cloned()
            .unwrap_or_else(|| self.default_workspace(id));
        self.ready(&path, paths.contains_key(&id))?;
        Ok(path)
    }
    pub(crate) fn bind_workspace(&self, id: u64, selected: Option<&Path>) -> Result<()> {
        let mut bindings = self.bindings()?;
        if let Some(selected) = selected {
            ensure!(
                selected.is_absolute() && selected.is_dir(),
                "请选择已存在的本地文件夹"
            );
            let path = selected.canonicalize().context("无法访问所选文件夹")?;
            ensure!(path.to_str().is_some(), "工作区路径编码异常");
            ensure!(!self.root.starts_with(&path), "工作区不能包含整个书库");
            if let Ok(relative) = path.strip_prefix(&self.root) {
                let first = relative
                    .components()
                    .next()
                    .unwrap()
                    .as_os_str()
                    .to_string_lossy();
                ensure!(
                    !first.starts_with("book-") && first != "工作区" && first != "导出",
                    "请选择独立的文件夹，避开书库内部数据和导出目录"
                );
            }
            let config = crate::system::config()?;
            let config = config.canonicalize().unwrap_or(config);
            ensure!(
                !path.starts_with(&config) && !config.starts_with(&path),
                "不能用应用配置目录或其上级目录作为工作区"
            );
            for (other, existing) in &bindings {
                if *other != id {
                    ensure!(
                        !existing.starts_with(&path) && !path.starts_with(existing),
                        "所选目录与作品 {other} 的工作区重叠，请为每部作品选择独立文件夹"
                    );
                }
            }
            bindings.insert(id, path);
        } else {
            self.ready(&self.default_workspace(id), false)?;
            if bindings.remove(&id).is_none() {
                return Ok(());
            }
        }
        let file = self.bindings_file()?;
        directory(file.parent().unwrap())?;
        atomic(&file, &serde_json::to_vec_pretty(&bindings)?)
    }
}
