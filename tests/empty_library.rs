use anyhow::Result;
use forge_studio::{desktop::handle, mcp::Server, store::Store};
use novel_engine::Role;
use serde_json::json;

#[test]
fn browsing_empty_library_never_creates_a_book() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let server = Server {
        root: root.into(),
        role: Role::Reader,
        scope: None,
    };
    assert_eq!(server.call("books", &json!({}))?, json!([]));
    assert!(
        server
            .call("context", &json!({"book":1,"chapter":1}))
            .is_err()
    );
    let state = handle(root, &json!({"op":"load"}))?;
    assert!(state["book"].is_null());
    assert_eq!(state["library"], json!([]));
    assert!(Store::open(root)?.ids()?.is_empty());
    for name in [".session", "book-1", "工作区"] {
        assert!(!root.join(name).exists(), "{name}");
    }
    Ok(())
}

#[test]
fn first_import_is_book_one_and_survives_reopening() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let saved = handle(
        root,
        &json!({"op":"create","name":"第一本","lore":"","files":[{"title":"开篇","body":"我的正文"}]}),
    )?;
    assert_eq!(saved["book"], 1);
    let state = handle(root, &json!({"op":"load","book":99}))?;
    assert_eq!(state["draft"]["body"], "我的正文");
    assert_eq!(state["library"].as_array().unwrap().len(), 1);
    assert_eq!(Store::open(root)?.ids()?, [1]);
    Ok(())
}
