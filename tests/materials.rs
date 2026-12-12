mod support;
use forge_studio::{desktop::handle, mcp::Server};
use novel_engine::Role;
use serde_json::{Value, json};
use std::{fs, path::Path};

#[test]
fn long_markdown_is_versioned_isolated_and_exported() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    support::seed(dir.path())?;
    let root = dir.path();
    let call = |v: Value| handle(root, &v);
    let loaded = call(json!({"op":"load"}))?;
    let file = root.join("book-1/book.json");
    let text = "# 调查手记\n\n阵雨将至。🌊\n".repeat(13000);
    let state = call(
        json!({"op":"import_materials","epoch":1,"kind":"参考资料","files":[{"title":"航海/日志","body":text},{"title":"航海/日志","body":"第二份"}]}),
    )?;
    assert_eq!(state["materials"].as_array().unwrap().len(), 2);
    assert_eq!(state["post"], loaded["post"]);
    assert_eq!(state["epoch"], 1);
    assert!(!fs::read_to_string(&file)?.contains("阵雨将至"));
    assert_eq!(fs::read_dir(root.join("book-1/资料/参考资料"))?.count(), 2);
    let packet = call(json!({"op":"packet","chapter":1,"platform":"qidian","epoch":1}))?;
    assert!(!packet.to_string().contains("阵雨将至"));
    let update = json!({"op":"save_material","epoch":1,"id":1,"revision":1,"kind":"参考资料","title":"新标题","body":"一段新文字"});
    call(update.clone())?;
    assert!(call(update).is_err());
    assert_eq!(
        call(json!({"op":"material","epoch":1,"id":1,"version":1}))?["body"],
        text
    );
    let out = call(json!({"op":"export"}))?;
    let folder = Path::new(out["exported"].as_str().unwrap()).join("资料/参考资料");
    assert_eq!(
        fs::read_to_string(folder.join("0001-新标题.md"))?,
        "一段新文字"
    );
    assert_eq!(
        fs::read_to_string(folder.join("0002-航海_日志.md"))?,
        "第二份"
    );
    assert!(
        call(json!({"op":"save_material","epoch":1,"kind":"../","title":"x","body":"z"})).is_err()
    );
    let other = call(json!({"op":"create","name":"另一部书","lore":""}))?;
    assert_eq!(other["materials"], json!([]));
    Ok(())
}
#[test]
fn only_active_opted_in_materials_reach_agents() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    support::seed(dir.path())?;
    let call = |v: Value| handle(dir.path(), &v);
    let mut server = Server {
        role: Role::Reader,
        scope: Some(1),
        root: dir.path().into(),
    };
    call(
        json!({"op":"save_material","epoch":1,"kind":"参考资料","title":"私人","body":"月亮的秘密"}),
    )?;
    let full = "无关文字".repeat(8000) + "沈砚的铜怀表，暗号是潮汐";
    let state = call(
        json!({"op":"save_material","epoch":1,"kind":"人物设定","title":"沈砚","body":full,"shared":true}),
    )?;
    assert_eq!(state["epoch"], 2);
    assert_eq!(state["post"], json!([]));
    assert_eq!(state["toc"][0]["signed"], false);
    assert!(server.call("materials", &json!({"book":1,"id":1})).is_err());
    assert!(server.call("materials", &json!({"book":2})).is_err());
    let catalog = server.call("materials", &json!({"book":1}))?;
    assert_eq!(catalog["materials"].as_array().unwrap().len(), 1);
    assert_eq!(
        server.call("materials", &json!({"book":1,"id":2}))?["body"],
        full
    );
    let ctx = server.call("context", &json!({"book":1,"chapter":5}))?;
    assert!(ctx["materials"].to_string().contains("暗号是潮汐"));
    assert!(!ctx.to_string().contains("月亮的秘密"));
    assert!(ctx["materials"].to_string().len() < 10000);
    assert_eq!(
        server.call("search", &json!({"book":1,"query":"暗号是潮汐"}))?["matches"][0]["material"],
        2
    );
    assert_eq!(
        server.call("search", &json!({"book":1,"query":"月亮的秘密"}))?["matches"],
        json!([])
    );
    call(
        json!({"op":"save_material","id":2,"revision":1,"epoch":2,"kind":"人物设定","title":"沈砚","body":full,"shared":true,"archived":true}),
    )?;
    assert_eq!(
        server.call("materials", &json!({"book":1}))?["materials"],
        json!([])
    );
    assert!(server.call("materials", &json!({"book":1,"id":2})).is_err());
    server.role = Role::Publisher;
    assert!(server.call("materials", &json!({"book":1})).is_err());
    Ok(())
}

#[test]
fn incomplete_manifest_cannot_be_silently_rewritten() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    support::seed(dir.path())?;
    let root = dir.path();
    handle(root, &json!({"op":"load"}))?;
    let file = root.join("book-1/book.json");
    let book: Value = serde_json::from_slice(&fs::read(&file)?)?;
    for (parent, field) in [("", "documents"), ("/documents", "materials")] {
        let mut damaged = book.clone();
        damaged
            .pointer_mut(parent)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove(field);
        let bytes = serde_json::to_vec(&damaged)?;
        fs::write(&file, &bytes)?;
        let err = handle(root, &json!({"op":"load"})).unwrap_err();
        assert!(err.to_string().contains(field), "{err}");
        assert_eq!(fs::read(&file)?, bytes);
    }
    Ok(())
}

#[test]
fn planning_and_research_are_distinct_and_share_only_by_consent() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    support::seed(dir.path())?;
    let call = |v: Value| handle(dir.path(), &v);
    let private = "## 出处\n港务年鉴，第 17 页";
    call(json!({"op":"import_materials","epoch":1,"kind":"调研资料",
        "files":[{"title":"潮汐表","body":private}]}))?;
    let state = call(json!({"op":"save_material","epoch":1,"kind":"创作策划",
        "title":"开篇悬念","body":"涨潮前找到怀表","shared":true}))?;
    assert_eq!(state["materials"][0]["shared"], false);
    let search =
        |kind| forge_studio::desktop::search_materials(dir.path(), 1, kind, false, "港务年鉴");
    assert!(search("调研资料")?[&1].contains("港务年鉴"));
    assert!(search("创作策划")?.is_empty());
    assert_eq!(state["epoch"], 2);
    let reader = Server {
        role: Role::Reader,
        scope: Some(1),
        root: dir.path().into(),
    };
    let context = reader.call("context", &json!({"book":1,"chapter":1}))?;
    assert_eq!(context["materials"][0]["kind"], "创作策划");
    assert!(!context.to_string().contains("港务年鉴"));
    assert!(reader.call("materials", &json!({"book":1,"id":1})).is_err());
    let out = call(json!({"op":"export"}))?;
    let folder = Path::new(out["exported"].as_str().unwrap()).join("资料");
    assert_eq!(
        fs::read_to_string(folder.join("调研资料/0001-潮汐表.md"))?,
        private
    );
    assert_eq!(
        fs::read_to_string(folder.join("创作策划/0002-开篇悬念.md"))?,
        "涨潮前找到怀表"
    );
    call(
        json!({"op":"save_material","epoch":2,"id":1,"revision":1,"kind":"调研资料",
        "title":"潮汐表","body":"已查证的潮汐数据","shared":true}),
    )?;
    assert_eq!(
        reader.call("materials", &json!({"book":1,"id":1}))?["kind"],
        "调研资料"
    );
    assert_eq!(
        call(json!({"op":"material","epoch":3,"id":1,"version":1}))?["body"],
        private
    );
    Ok(())
}
