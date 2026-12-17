use anyhow::Result;
use forge_studio::{desktop::handle, mcp::Server, store::Store};
use novel_engine::Role;
use serde_json::{Value, json};
use std::fs;

fn book() -> Value {
    json!({"op":"create","name":"云岛","lore":"设定","files":[{"title":"春","body":"春天"},{"title":"夏","body":"夏天","outline":"蝉鸣"},{"title":"秋","body":"秋天"}]})
}
fn op(state: &Value, action: &str) -> Value {
    json!({"book":state["book"],"epoch":state["epoch"],"serial":state["serial"],"chapter":state["chapter"],"token":state["token"],"op":action})
}
#[test]
fn chapters_keep_versions_and_cloud_ids_follow_content() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let run = |v: Value| handle(dir.path(), &v);
    let first = run(book())?;
    let saved = run(
        json!({"op":"save","book":1,"chapter":2,"epoch":first["epoch"],"title":"夏","outline":"蝉鸣","body":"仲夏"}),
    )?;
    {
        let s = Store::open(dir.path())?;
        let mut b = s.read(1)?;
        for n in 1..=3 {
            for kind in ["body", "outline"] {
                let key = format!("{kind}:{n}");
                b.documents.links.insert(key.clone(),serde_json::from_value(json!({"name":"测试","provider":"mcp","document":key,"endpoint":"local","base":"","at":1}))?);
            }
        }
        s.commit(1, &mut b)?;
    }
    assert!(run(op(&saved, "delete_chapter")).is_err());
    let current = run(json!({"op":"load","chapter":2}))?;
    let after = run(op(&current, "delete_chapter"))?;
    assert_eq!(after["draft"]["body"], "秋天");
    assert_eq!(after["links"]["body:2"]["document"], "body:3");
    assert_eq!(after["links"]["outline:2"]["document"], "outline:3");
    assert!(after["links"]["body:3"].is_null());
    assert!(run(op(&current, "delete_chapter")).is_err());
    let entry = run(json!({"op":"trash_list","book":1}))?["chapters"][0].clone();
    let restored = run(op(&entry, "restore_chapter"))?;
    assert_eq!(restored["draft"], saved["draft"]);
    assert_eq!(restored["versions"], saved["versions"]);
    assert_eq!(restored["links"], current["links"]);
    assert!(run(op(&entry, "restore_chapter")).is_err());
    Ok(())
}
#[test]
fn whole_book_reserved_id_and_stale_requests_rejected() -> Result<()> {
    let d = tempfile::tempdir()?;
    let run = |v: Value| handle(d.path(), &v);
    let b = run(book())?;
    let file = d.path().join("工作区/作品-1/保留.txt");
    fs::write(&file, "作者文件")?;
    let server = Server {
        root: d.path().into(),
        role: Role::Writer,
        scope: Some(1),
    };
    assert!(server.call("delete_book", &op(&b, "delete_book")).is_err());
    assert!(run(op(&b, "delete_book"))?["book"].is_null());
    assert_eq!(server.call("books", &json!({}))?, json!([]));
    assert!(
        server
            .call("context", &json!({"book":1,"chapter":1}))
            .is_err()
    );
    let b2 = run(book())?;
    assert_eq!(b2["book"], 2);
    let manifest = fs::read(d.path().join("book-2/book.json"))?;
    let old = run(json!({"op":"trash_list"}))?["books"][0].clone();
    let restored = run(op(&old, "restore_book"))?;
    assert_eq!(restored["book"], 1);
    assert_eq!(restored["draft"], b["draft"]);
    assert!(run(op(&b, "delete_book")).is_err());
    assert!(run(op(&old, "restore_book")).is_err());
    assert_eq!(fs::read_to_string(file)?, "作者文件");
    assert_eq!(
        run(json!({"op":"load","book":2,"chapter":1}))?["draft"],
        b2["draft"]
    );
    assert_eq!(fs::read(d.path().join("book-2/book.json"))?, manifest);
    Ok(())
}
#[test]
fn restoring_last_chapter_never_overwrites_new_edits() -> Result<()> {
    let d = tempfile::tempdir()?;
    let run = |v: Value| handle(d.path(), &v);
    let b = run(
        json!({"op":"create","name":"云岛","lore":"","files":[{"title":"旧章","body":"旧稿"}]}),
    )?;
    let blank = run(op(&b, "delete_chapter"))?;
    run(
        json!({"op":"save","book":1,"chapter":1,"epoch":blank["epoch"],"title":"新章","outline":"","body":"新稿"}),
    )?;
    let trash = run(json!({"op":"trash_list","book":1}))?;
    assert_eq!(
        run(op(&trash["chapters"][0], "restore_chapter"))?["draft"]["body"],
        "旧稿"
    );
    assert_eq!(
        run(json!({"op":"load","chapter":2}))?["draft"]["body"],
        "新稿"
    );
    Ok(())
}

#[test]
fn restore_out_of_order_preserves_original_sequence() -> Result<()> {
    let d = tempfile::tempdir()?;
    let run = |v: Value| handle(d.path(), &v);
    let initial = run(book())?;
    let mut b = initial.clone();
    for _ in 0..3 {
        b = run(op(&b, "delete_chapter"))?;
    }
    for name in ["夏", "春", "秋"] {
        let trash = run(json!({"op":"trash_list","book":1}))?;
        let item = trash["chapters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["title"] == name)
            .unwrap();
        b = run(op(item, "restore_chapter"))?;
    }
    assert_eq!(b["toc"], initial["toc"]);
    Ok(())
}

#[test]
fn poll_succeeds_after_current_chapter_deleted_elsewhere() -> Result<()> {
    let d = tempfile::tempdir()?;
    let run = |v: Value| handle(d.path(), &v);
    let initial = run(book())?;
    let current = run(json!({"op":"load","book":1,"chapter":3}))?;
    let deleted = run(op(&current, "delete_chapter"))?;
    assert_eq!(deleted["chapter"], 2);
    let poll = run(op(&current, "poll"))?;
    assert_eq!(poll["serial"], deleted["serial"]);
    assert!(poll.get("deleted").is_none());
    assert_eq!(poll["workspace"], deleted["workspace"]);
    assert_ne!(poll["serial"], initial["serial"]);
    Ok(())
}

#[test]
fn poll_after_book_deleted_keeps_load_fallback() -> Result<()> {
    let d = tempfile::tempdir()?;
    let run = |v: Value| handle(d.path(), &v);
    let first = run(book())?;
    let second = run(book())?;
    let current = run(json!({"op":"load","book":1,"chapter":1}))?;
    let after = run(op(&current, "delete_book"))?;
    assert_eq!(after["book"], 2);
    let poll = run(op(&current, "poll"))?;
    assert_eq!(poll, json!({"deleted":true}));
    assert!(poll.get("serial").is_none());
    let fallback = run(op(&current, "load"))?;
    assert_eq!(fallback["book"], 2);
    assert_eq!(fallback["draft"], second["draft"]);
    assert_eq!(first["book"], 1);
    let deleted = run(op(&fallback, "delete_book"))?;
    assert!(deleted["book"].is_null());
    assert_eq!(deleted["library"], json!([]));
    let poll = run(op(&fallback, "poll"))?;
    assert_eq!(poll, json!({"deleted":true}));
    let empty = run(op(&fallback, "load"))?;
    assert_eq!(empty["book"], Value::Null);
    assert_eq!(empty["library"], json!([]));
    Ok(())
}

#[test]
fn poll_and_load_do_not_swallow_corrupted_book() -> Result<()> {
    let d = tempfile::tempdir()?;
    let run = |v: Value| handle(d.path(), &v);
    let current = run(book())?;
    fs::write(d.path().join("book-1/book.json"), "{")?;
    assert!(run(op(&current, "poll")).is_err());
    assert!(run(op(&current, "load")).is_err());
    Ok(())
}
