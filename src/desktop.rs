use crate::store::Store;
use anyhow::{Context, Result, bail, ensure};
use novel_engine::{self as engine, Actor, Command, DocumentEdit, NovelEngine};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn field<'a>(a: &'a Value, k: &str) -> Result<&'a str> {
    a[k].as_str().with_context(|| format!("缺少 {k}"))
}

fn version_index(a: &Value) -> Result<usize> {
    Ok(a["index"].as_u64().context("缺少版本编号")? as usize)
}
fn proposal(a: &Value) -> Result<u64> {
    a["proposal"].as_u64().context("未选择提案")
}

fn edit_command<'a>(op: &str, a: &'a Value) -> Result<Option<Command<'a>>> {
    Ok(Some(match op {
        "save" => Command::Save {
            title: field(a, "title")?,
            outline: field(a, "outline")?,
            body: field(a, "body")?,
        },
        "add" => Command::Append {
            title: field(a, "title")?,
            outline: field(a, "outline")?,
        },
        "restore" => Command::Restore(version_index(a)?),
        "approve" => Command::Approve,
        "dismiss" => Command::Dismiss(proposal(a)?),
        "resubmit" => Command::Resubmit(proposal(a)?),
        "apply" => Command::Accept(proposal(a)?),
        "settings" => Command::Settings {
            name: field(a, "name")?,
            lore: field(a, "lore")?,
            plan: a["plan"].as_str(),
        },
        "save_material" => Command::SaveDocuments(vec![DocumentEdit {
            existing: if let Some(id) = a.get("id") {
                Some((
                    id.as_u64().context("无效资料编号")? as usize,
                    a["revision"].as_u64().context("资料已变化，请重新打开")? as usize,
                ))
            } else {
                None
            },
            kind: field(a, "kind")?,
            title: field(a, "title")?,
            body: field(a, "body")?,
            shared: a["shared"].as_bool().unwrap_or(false),
            archived: a["archived"].as_bool().unwrap_or(false),
        }]),
        "import_materials" => {
            let files = a["files"].as_array().context("未选择文件")?;
            let kind = field(a, "kind")?;
            Command::SaveDocuments(
                files
                    .iter()
                    .map(|f| {
                        Ok(DocumentEdit {
                            existing: None,
                            kind,
                            title: field(f, "title")?,
                            body: field(f, "body")?,
                            shared: false,
                            archived: false,
                        })
                    })
                    .collect::<Result<_>>()?,
            )
        }
        _ => return Ok(None),
    }))
}

pub fn handle(root: &Path, a: &Value) -> Result<Value> {
    let s = Store::open(root)?;
    let engine = NovelEngine::new(&s, Actor::Author);
    let op = field(a, "op")?;
    let session = s.root.join(".session");
    let last = if session.is_symlink() {
        None
    } else {
        fs::read_to_string(&session)
            .ok()
            .and_then(|t| serde_json::from_str::<(u64, usize)>(&t).ok())
    };
    let mut id = a["book"].as_u64().or(last.map(|v| v.0)).unwrap_or(1);
    if op == "trash_list" {
        return s.trash_list(a["book"].as_u64());
    }
    if op == "book_info" {
        let b = s.read(a["book"].as_u64().context("请选择作品")?)?;
        return Ok(
            json!({"book":id,"name":b.name,"chapters":b.chapters.len(),"serial":b.serial,"epoch":b.epoch}),
        );
    }
    if matches!(
        op,
        "delete_book" | "restore_book" | "delete_chapter" | "restore_chapter"
    ) {
        let id = a["book"].as_u64().context("请选择作品")?;
        let (book, chapter) = match op {
            "delete_book" => {
                s.recycle_book(id, a, false)?;
                (None, None)
            }
            "restore_book" => {
                s.recycle_book(id, a, true)?;
                (Some(id), Some(1))
            }
            _ => (
                Some(id),
                Some(s.recycle_chapter(id, a, op == "restore_chapter")?),
            ),
        };
        drop(s);
        return handle(root, &json!({"op":"load","book":book,"chapter":chapter}));
    }
    if op == "poll" && !s.dir(id)?.join("book.json").is_file() {
        return Ok(json!({"deleted":true}));
    }
    if op == "create" {
        id = s.create(
            field(a, "name")?,
            field(a, "lore")?,
            a["files"].as_array().map(Vec::as_slice),
            a["workspacePath"].as_str().map(Path::new),
        )?;
    }
    if op == "load" {
        let ids = s.ids()?;
        let Some(&first) = ids.first() else {
            return Ok(json!({"library": [], "book": null, "home":s.root}));
        };
        if !ids.contains(&id) {
            id = first;
        }
    }
    let requested = a["chapter"]
        .as_u64()
        .map(|v| v as usize)
        .filter(|v| *v > 0)
        .or(last.filter(|v| v.0 == id).map(|v| v.1));
    let mut exported = None;
    let (n, b) = if let Some(command) = edit_command(op, a)? {
        engine.edit(
            id,
            requested,
            a["epoch"].as_u64().context("缺少版本")?,
            command,
        )?
    } else {
        let b = s.read(id)?;
        if op == "poll" {
            return Ok(json!({"serial":b.serial,"workspace":s.workspace_view(id)}));
        }
        let mut n = requested.unwrap_or(b.chapters.len());
        if op == "create" {
            n = 1;
        }
        if op == "load" {
            n = n.clamp(1, b.chapters.len());
        }
        let c = b.chapter(n)?;
        match op {
            "bind_workspace" | "workspace_export" | "workspace_open" => {
                b.expect(a["epoch"].as_u64().context("请刷新作品")?)?;
                let current = s.workspace_view(id);
                ensure!(
                    current["path"].is_string() && current["path"] == a["previous"],
                    "工作区已变化，请重新打开面板"
                );
                if op == "bind_workspace" {
                    let chosen = if a["reset"] == true {
                        None
                    } else {
                        Some(Path::new(field(a, "workspacePath")?))
                    };
                    s.bind_workspace(id, chosen)?;
                } else {
                    let dir = s.agent_workspace(id)?;
                    let out = if op == "workspace_export" {
                        s.export_into(id, &b, &dir, true)?
                    } else {
                        dir
                    };
                    return Ok(json!({"exported":out}));
                }
            }
            "load" | "create" => {}
            "material" => {
                b.expect(a["epoch"].as_u64().context("缺少版本")?)?;
                return s.material_view(
                    id,
                    &b,
                    a["id"].as_u64().context("缺少资料编号")? as usize,
                    a["version"].as_u64().map(|i| i as usize),
                );
            }
            "reference" => {
                b.expect(a["epoch"].as_u64().context("缺少版本")?)?;
                let item = b
                    .documents
                    .history
                    .get(version_index(a)?)
                    .context("历史设定不存在")?;
                return Ok(
                    json!({"lore":s.text(id,&item.lore)?,"plan":item.plan.as_ref().map(|v|s.text(id,v)).transpose()?.unwrap_or_default()}),
                );
            }
            "preview" => {
                b.expect(a["epoch"].as_u64().context("缺少版本")?)?;
                if let Ok(p) = proposal(a) {
                    let item = c
                        .candidates
                        .iter()
                        .find(|item| item.id == p)
                        .context("提案不存在")?;
                    return Ok(json!({"body":s.text(id,&item.body)?}));
                }
                return Ok(json!(engine::draft(
                    &s,
                    id,
                    c.versions.get(version_index(a)?).context("版本不存在")?
                )?));
            }
            "portal" => return Ok(json!({"url":crate::platform::portal(field(a,"platform")?)?})),
            "packet" | "pack" => {
                b.expect(a["epoch"].as_u64().context("请刷新")?)?;
                let p = field(a, "platform")?;
                if op == "packet" {
                    return crate::platform::packet(engine::submission(&s, id, &b, n)?, p);
                }
                return Ok(json!({"exported":s.pack(id,&b,p)?}));
            }
            "export" => exported = Some(s.export(id, &b)?),
            _ => bail!("未知操作"),
        }
        (n, b)
    };
    if !session.is_symlink() && last != Some((id, n)) {
        crate::store::atomic(&session, &serde_json::to_vec(&(id, n))?)?;
    }
    let c = b.chapter(n)?;
    let exe = crate::system::sibling("forge-mcp")?;
    Ok(json!({
        "library":engine.editor_library(id,&b)?,"workspace":s.workspace_view(id),
        "home":s.root,"exe":exe,"exported":exported,"book":id,"name":b.name,
        "lore":s.text(id,&b.lore)?,"plan":engine::plan(&s,id,&b)?,
        "materials":engine::catalog(&b,false),"links":b.documents.active_links(),
        "cloudFolder":b.documents.folder,
        "referenceDates":b.documents.history.iter().map(|h|h.at).collect::<Vec<_>>(),
        "chapter":n,"epoch":b.epoch,"serial":b.serial,"toc":engine::toc(&b),
        "canApprove":!c.signed && c.check().is_ok(),
        "acceptable":c.candidates.iter().filter(|p|c.can_accept(p,b.epoch)).map(|p|p.id).collect::<Vec<_>>(),
        "expiredPre":c.expired_pre,"expiredPost":c.expired_post,
        "versions":c.versions,"signed":c.signed,"pre":c.pre,"post":c.post,
        "candidates":c.candidates,"draft":engine::draft(&s,id,c.head())?
    }))
}

/// Local author search includes private notes. Never expose it to an agent.
pub fn search_materials(
    root: &Path,
    book: u64,
    kind: &str,
    archived: bool,
    query: &str,
) -> Result<std::collections::BTreeMap<u64, String>> {
    let query = query.trim();
    ensure!(!query.is_empty(), "请输入关键词");
    let store = Store::open(root)?;
    let b = store.read(book)?;
    let mut hits = std::collections::BTreeMap::new();
    for (i, doc) in b.documents.materials.iter().enumerate() {
        let head = doc.head();
        if head.archived != archived || (!kind.is_empty() && head.kind != kind) {
            continue;
        }
        let text = store.material_text(book, &b, i + 1, doc.revision())?;
        if let Some(pos) = text.find(query) {
            let start = text[..pos]
                .char_indices()
                .rev()
                .nth(15)
                .map_or(0, |(i, _)| i);
            let snippet = text[start..].chars().take(90).collect::<String>();
            hits.insert(i as u64 + 1, snippet.replace(['\n', '\r'], " "));
        }
    }
    Ok(hits)
}
