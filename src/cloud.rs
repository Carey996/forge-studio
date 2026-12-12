// Only the desktop can invoke Cloud. No credentials or remote operations in the agent tools.
use crate::store::{Store, now};
use anyhow::{Context, Result, bail, ensure};
use novel_domain::{Book, Documents, Folder, Link};
use serde_json::{Value, json};
use std::{
    env,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Stdio},
};

fn check_binding(documents: &Documents, a: &Value) -> Result<()> {
    ensure!(
        a["binding"] == json!(documents.folder.as_ref().map(|f| &f.binding)),
        "本书云端文件夹已变化，请重新打开云文档"
    );
    Ok(())
}

fn material_id(key: &str) -> Option<usize> {
    key.strip_prefix("material:")?
        .parse::<usize>()
        .ok()
        .filter(|i| format!("material:{i}") == key)
}
fn material_current(b: &Book, key: &str, revision: &Value) -> Result<bool> {
    if let Some(id) = material_id(key) {
        let m = b.material(id)?;
        return Ok(!m.head().archived && revision == m.revision());
    }
    Ok(true)
}
struct Adapter {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Adapter {
    fn start(config: &Path) -> Result<Self> {
        let mut dirs = vec![
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ];
        if let Some(paths) = env::var_os("PATH") {
            dirs.splice(..0, env::split_paths(&paths));
        }
        let node = dirs
            .iter()
            .filter(|p| p.is_absolute())
            .map(|p| p.join(format!("node{}", env::consts::EXE_SUFFIX)))
            .find(|p| p.is_file())
            .context("云文档需要 Node.js 22 或更高版本")?;
        let exe = env::current_exe()?;
        let bundled = exe
            .parent()
            .context("无法定位应用资源")?
            .join(if cfg!(windows) {
                "cloud/bridge.mjs"
            } else {
                "../Resources/cloud/bridge.mjs"
            });
        let script = if bundled.is_file() {
            bundled
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("cloud/bridge.mjs")
        };
        let mut child = crate::system::background(node)
            .arg(script)
            .arg(config)
            .env_remove("NODE_OPTIONS")
            .env_remove("FORGE_WRITER_KEY")
            .env_remove("FORGE_REVIEWER_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("无法启动云文档适配器")?;
        Ok(Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
        })
    }
    fn rpc(&mut self, a: &Value) -> Result<Value> {
        writeln!(self.input, "{a}")?;
        let mut line = String::new();
        ensure!(
            self.output.read_line(&mut line)? > 0,
            "云文档连接中断，请检查 Node.js 版本与服务配置。若曾推送，请先核对云端"
        );
        Ok(serde_json::from_str(&line)?)
    }
}

pub struct Cloud {
    root: PathBuf,
    config: PathBuf,
    adapter: Option<Adapter>,
}
impl Cloud {
    pub fn new(root: PathBuf, config: PathBuf) -> Self {
        Self {
            root,
            config,
            adapter: None,
        }
    }
    fn call(&mut self, a: &Value) -> Result<Value> {
        if self.adapter.is_none() {
            self.adapter = Some(Adapter::start(&self.config)?);
        }
        let adapter = self.adapter.as_mut().unwrap();
        let result = adapter.rpc(a).and_then(|response| {
            if response["recheck"] != true {
                return Ok(response);
            }
            let snapshot = &a["snapshot"];
            let current = || -> Result<bool> {
                let store = Store::open(&self.root)?;
                let b = store.read(snapshot["book"].as_u64().context("作品无效")?)?;
                let key = snapshot["target"].as_str().context("目标无效")?;
                Ok(material_current(&b, key, &snapshot["revision"])?
                    && snapshot["epoch"] == b.epoch
                    && snapshot["folder"] == json!(b.documents.folder)
                    && snapshot["link"] == json!(b.documents.link(key)))
            };
            adapter.rpc(&json!({"current":current().unwrap_or(false)}))
        });
        if result.is_err() {
            self.adapter = None;
        }
        let mut response = result?;
        if let Some(error) = response["error"].as_str() {
            bail!("{error}");
        }
        Ok(response["data"].take())
    }

    fn folder_action(&mut self, id: u64, mut a: Value) -> Result<Value> {
        let action = a["action"].as_str().unwrap().to_owned();
        let (before, serial) = {
            let s = Store::open(&self.root)?;
            let mut b = s.read(id)?;
            check_binding(&b.documents, &a)?;
            let folder = &b.documents.folder;
            match action.as_str() {
                "unbind-folder" => {
                    let f = folder.as_ref().context("本书未绑定云端文件夹")?;
                    ensure!(
                        a["confirmed"] == true && a["binding"] == f.binding,
                        "请确认解除当前文件夹绑定"
                    );
                    b.documents.folder = None;
                    s.commit(id, &mut b)?;
                    return Ok(json!({"message":"已解除文件夹绑定。原关联失效，两端文档均保留。"}));
                }
                "search" => {
                    let f = folder.as_ref().context("请先绑定本书的云端文件夹")?;
                    ensure!(a["server"] == f.server, "请选择本书绑定的服务");
                }
                _ => {
                    ensure!(folder.is_none(), "请先解除原文件夹绑定");
                    ensure!(
                        action != "bind-folder" || a["confirmed"] == true,
                        "请确认绑定本书的云端文件夹"
                    );
                }
            }
            (b.documents.folder, b.serial)
        };
        // Release the book lock before contacting the service.
        a["snapshot"] = json!({"folder":before});
        let result = self.call(&a)?;
        let s = Store::open(&self.root)?;
        let mut b = s.read(id)?;
        ensure!(
            before == b.documents.folder,
            "文件夹已变化，请重新打开云文档"
        );
        if action != "bind-folder" {
            return Ok(result);
        }
        ensure!(serial == b.serial, "作品已变化，请重新绑定");
        let f: Folder = serde_json::from_value(result["folder"].clone())?;
        ensure!(
            a["server"] == f.server && !f.binding.is_empty() && !f.id.is_empty(),
            "未核实云端文件夹"
        );
        let message = format!(
            "已绑定「{}」，目录内有 {} 份可用文档。",
            f.title, result["count"]
        );
        b.documents.folder = Some(f);
        s.commit(id, &mut b)?;
        Ok(json!({"message":message}))
    }

    pub fn run(&mut self, mut a: Value) -> Result<Value> {
        let action = a["action"].as_str().context("缺少操作")?.to_string();
        if matches!(action.as_str(), "config" | "services") {
            let mut result = self.call(&a)?;
            if let Some(auth) = result.get_mut("authorization") {
                let url = auth["url"].as_str().context("未生成授权网址")?;
                ensure!(
                    [
                        "https://docs.qq.com/scenario/open-claw.html?",
                        "https://mcp.notion.com/authorize?",
                        "https://accounts.google.com/o/oauth2/v2/auth?"
                    ]
                    .iter()
                    .any(|prefix| url.starts_with(prefix)),
                    "授权网址无效"
                );
                crate::system::open(url)?;
                auth.as_object_mut().unwrap().remove("url");
            }
            return Ok(result);
        }
        let id = a["book"].as_u64().context("缺少书号")?;
        if matches!(
            action.as_str(),
            "list-folders" | "bind-folder" | "unbind-folder" | "search"
        ) {
            return self.folder_action(id, a);
        }
        let n = a["chapter"].as_u64().context("缺少章节")? as usize;
        let epoch = a["epoch"].as_u64().context("缺少版本")?;
        let target = a["target"].as_str().context("未选择同步内容")?.to_owned();
        let key = match target.as_str() {
            "body" | "outline" => format!("{target}:{n}"),
            "lore" | "plan" => target.clone(),
            _ if material_id(&target).is_some() => target.clone(),
            _ => bail!("同步目标无效"),
        };
        let snapshot = {
            let s = Store::open(&self.root)?;
            let mut b = s.read(id)?;
            b.expect(epoch)?;
            ensure!(
                material_current(&b, &key, &a["revision"])?,
                "资料已变化，请重新打开云文档"
            );
            check_binding(&b.documents, &a)?;
            let head = b.chapter(n)?.head();
            if action == "unlink" {
                let link = b.documents.link(&key).context("未关联文档")?;
                ensure!(a["at"] == link.at, "关联已变化，请刷新");
                b.documents.links.remove(&key);
                s.commit(id, &mut b)?;
                return Ok(json!({"message":"已解除关联，两端内容均保留"}));
            }
            let (title, text) = match target.as_str() {
                _ if material_id(&key).is_some() => {
                    let i = material_id(&key).unwrap();
                    let m = b.material(i)?;
                    (
                        format!("{} · {}", m.head().kind, m.head().title),
                        s.material_text(id, &b, i, m.revision())?,
                    )
                }
                "plan" => ("全书大纲".to_owned(), novel_engine::plan(&s, id, &b)?),
                "lore" => ("故事设定".to_owned(), s.text(id, &b.lore)?),
                "outline" => (format!("第{n}章细纲"), s.text(id, &head.outline)?),
                _ => (format!("第{n}章 {}", head.title), s.text(id, &head.body)?),
            };
            json!({"book":id,"epoch":epoch,"target":key,"revision":a["revision"],"text":text,"title":format!("{} · {title}",b.name),"folder":b.documents.folder,"link":b.documents.link(&key)})
        };
        ensure!(
            matches!(
                action.as_str(),
                "preview" | "link" | "push" | "copy" | "update" | "pull"
            ),
            "不支持的云文档操作"
        );
        a["snapshot"] = snapshot;
        let result = self.call(&a)?;
        if action == "preview" {
            let b = Store::open(&self.root)?.read(id)?;
            ensure!(
                json!(b.documents.folder) == a["snapshot"]["folder"],
                "文件夹已变化，请重新对照"
            );
            return Ok(result);
        }
        let link: Link = serde_json::from_value(result["link"].clone())?;
        let save = || -> Result<Value> {
            let s = Store::open(&self.root)?;
            let mut b = s.read(id)?;
            b.expect(epoch)?;
            ensure!(
                material_current(&b, &key, &a["revision"])?
                    && b.documents.active(&link)
                    && json!(b.documents.folder) == a["snapshot"]["folder"]
                    && json!(b.documents.link(&key)) == a["snapshot"]["link"],
                "文档关联已变，请重新对照"
            );
            if action == "pull" {
                let text = result["text"].as_str().context("无云端正文")?;
                ensure!(!text.trim().is_empty(), "拒绝以空文档覆盖本地");
                if let Some(i) = material_id(&key) {
                    let m = b.material(i)?;
                    let revision = m.revision();
                    let r = m.head().clone();
                    // Verify the previous immutable file again after the remote request.
                    s.material_text(id, &b, i, revision)?;
                    novel_engine::stage_document(
                        &s,
                        id,
                        &mut b,
                        novel_engine::DocumentEdit {
                            existing: Some((i, revision)),
                            kind: &r.kind,
                            title: &r.title,
                            body: text,
                            shared: r.shared,
                            archived: r.archived,
                        },
                    )?;
                } else {
                    let hash = s.put(id, text)?;
                    match target.as_str() {
                        "plan" => b.save_references(b.lore.clone(), Some(hash), now()),
                        "lore" => b.save_references(hash, b.documents.plan.clone(), now()),
                        _ => {
                            let mut v = b.chapter(n)?.head().clone();
                            if target == "body" {
                                v.body = hash;
                                v.count = text.chars().filter(|c| !c.is_whitespace()).count();
                            } else {
                                v.outline = hash;
                            }
                            v.date = now();
                            v.reason = "云文档拉取".into();
                            b.push_version(n, v)?;
                        }
                    }
                }
            }
            b.documents.links.insert(key, link.clone());
            s.commit(id, &mut b)?;
            let message = match action.as_str() {
                "pull" => "已拉取云端内容，旧版已保留",
                "link" => "两端一致，已关联",
                "copy" => "已新建并关联腾讯文档副本，回读一致",
                _ => "已推送，云端回读一致",
            };
            Ok(json!({"message":message,"document":link.document}))
        };
        if matches!(action.as_str(), "push" | "copy" | "update") {
            save().with_context(|| {
                format!(
                    "云端已写入 {}，本地关联未更新，请先核对，勿直接重试",
                    link.document
                )
            })
        } else {
            save()
        }
    }
}
