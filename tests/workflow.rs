mod support;
use forge_studio::{desktop::handle, mcp::Server, store::Store};
use novel_engine::Role;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::tempdir;

fn server(root: &Path, role: Role) -> Server {
    Server {
        root: root.into(),
        role,
        scope: Some(1),
    }
}
fn submit() -> Value {
    json!({"book":1,"chapter":5,"epoch":1,"agent":"writer","body":"信上写着三点十七分。"})
}
fn report() -> Value {
    json!({"book":1,"chapter":5,"agent":"critic","epoch":1,"phase":"post","report":{"summary":"复核完毕","issues":[]}})
}

#[test]
fn proposal_is_reviewed_adopted_and_restorable() {
    let dir = tempdir().unwrap();
    support::seed(dir.path()).unwrap();
    let d = dir.path();
    let writer = server(d, Role::Writer);
    let reviewer = server(d, Role::Reviewer);
    let run = |v: Value| handle(d, &v);
    let old = run(json!({"op":"load"})).unwrap();
    assert!(run(json!({"op":"approve","epoch":1})).is_err());
    let pid = writer.call("propose", &submit()).unwrap()["proposal"].clone();
    let apply = json!({"op":"apply","proposal":pid,"epoch":1});
    assert!(run(apply.clone()).is_err());
    let mut review = report();
    review["proposal"] = pid;
    reviewer.call("review", &review).unwrap();
    assert_eq!(old["draft"], run(json!({"op":"load"})).unwrap()["draft"]);
    let adopted = run(apply).unwrap();
    assert_eq!(adopted["draft"]["body"], submit()["body"]);
    assert_eq!(adopted["signed"], false);
    assert_eq!(adopted["pre"], old["pre"]);
    assert_eq!(adopted["post"][0]["agent"], "critic");
    assert_eq!(
        run(json!({"op":"approve","epoch":2})).unwrap()["signed"],
        true
    );
    let restored = run(json!({"op":"restore","index":0,"epoch":2})).unwrap();
    assert_eq!(old["draft"], restored["draft"]);
    assert_eq!(restored["versions"].as_array().unwrap().len(), 3);
    assert_eq!(restored["signed"], false);
}

#[test]
fn stale_proposal_and_cross_chapter_edits() {
    let dir = tempdir().unwrap();
    support::seed(dir.path()).unwrap();
    let d = dir.path();
    let writer = server(d, Role::Writer);
    let pid = writer.call("propose", &submit()).unwrap()["proposal"].clone();
    let save = json!({"op":"save","book":1,"chapter":1,"epoch":1,"body":"改了时间","title":"新故事","outline":"换一条时间线"});
    let data = handle(d, &save).unwrap();
    assert!(
        data["toc"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["signed"] == false)
    );
    assert!(handle(d, &save).is_err());
    assert!(writer.call("propose", &submit()).is_err());
    assert!(
        handle(
            d,
            &json!({"book":1,"chapter":5,"op":"apply","proposal":pid,"epoch":2})
        )
        .is_err()
    );
    let mut r = report();
    r["proposal"] = pid;
    r["epoch"] = json!(2);
    assert!(server(d, Role::Reviewer).call("review", &r).is_err());
}

#[test]
fn scopes_and_schema_fail_closed() {
    let dir = tempdir().unwrap();
    support::seed(dir.path()).unwrap();
    let d = dir.path();
    let r = server(d, Role::Reader);
    let w = server(d, Role::Writer);
    let j = server(d, Role::Reviewer);
    assert!(r.call("propose", &submit()).is_err());
    assert!(j.call("propose", &submit()).is_err());
    assert!(w.call("review", &report()).is_err());
    assert!(w.call("approve", &submit()).is_err());
    let mut q = submit();
    q["chapter"] = json!(2);
    assert!(w.call("propose", &q).is_err());
    handle(
        d,
        &json!({"op":"create","name":"另一本","lore":"不应被返回"}),
    )
    .unwrap();
    assert_eq!(
        r.call("books", &json!({}))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(r.call("context", &json!({"book":2,"chapter":1})).is_err());
    assert!(r.call("context", &json!({"book":1,"chapter":0})).is_err());
    assert!(
        r.call("context", &json!({"book":1,"chapter":1,"path":"../test"}))
            .is_err()
    );
    let mut invalid = report();
    invalid["report"] = json!({"summary":"OK"});
    assert!(j.call("review", &invalid).is_err());
    let c = r.call("context", &json!({"book":1,"chapter":3})).unwrap();
    assert_eq!(c["neighbors"].as_array().unwrap().len(), 4);
    let hits = r
        .call("search", &json!({"book":1,"query":"三点十七分"}))
        .unwrap();
    assert_eq!(hits["matches"][0]["chapter"], 2);
}

#[test]
fn authors_can_write_and_export_without_agents() {
    let dir = tempdir().unwrap();
    support::seed(dir.path()).unwrap();
    let d = dir.path();
    let run = |v: Value| handle(d, &v).unwrap();
    run(json!({"op":"create","name":"../作品","lore":"设定"}));
    run(json!({"op":"save","epoch":1,"title":"雨/夜","outline":"在雨中","body":"雨落下来。"}));
    let pubcli = Server {
        root: d.into(),
        role: Role::Publisher,
        scope: Some(2),
    };
    let args = json!({"platform":"fanqie","book":2,"chapter":1});
    assert!(pubcli.call("context", &args).is_err());
    assert!(pubcli.call("submission", &args).is_err());
    run(json!({"op":"approve","epoch":2}));
    let packet = pubcli.call("submission", &args).unwrap();
    assert_eq!(packet["body"], "雨落下来。");
    assert!(packet.get("lore").is_none());
    run(json!({"op":"add","epoch":2,"title":"晴天","outline":"清晨"}));
    for platform in ["qidian", "fanqie"] {
        let out = run(json!({"op":"pack","epoch":3,"platform":platform}));
        let path = Path::new(out["exported"].as_str().unwrap());
        let manifest: Value =
            serde_json::from_slice(&fs::read(path.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["skipped"], json!([2]));
        let txt = path.join(manifest["chapters"][0]["file"].as_str().unwrap());
        assert!(txt.canonicalize().unwrap().starts_with(path));
        assert_eq!(
            fs::read_to_string(txt).unwrap(),
            "第001章 雨_夜\n\n雨落下来。"
        );
    }
    let md = run(json!({"op":"export"}));
    assert!(
        Path::new(md["exported"].as_str().unwrap())
            .join("全书.md")
            .is_file()
    );
}

#[test]
fn concurrent_clients_preserve_all_proposals() {
    let dir = tempdir().unwrap();
    support::seed(dir.path()).unwrap();
    let mut jobs = vec![];
    for i in 0..8 {
        let mut child = Command::new(env!("CARGO_BIN_EXE_forge-mcp"))
            .args(["--role", "writer"])
            .env("FORGE_HOME", dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut a = submit();
        a["body"] = json!(format!("稿件 {i}"));
        writeln!(child.stdin.take().unwrap(),"{}",json!({"jsonrpc":"2.0","id":i,"method":"tools/call","params":{"name":"propose","arguments":a}})).unwrap();
        jobs.push(child);
    }
    for child in jobs {
        let out = child.wait_with_output().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["result"]["isError"],
            false
        );
    }
    let b = Store::open(dir.path()).unwrap().read(1).unwrap();
    assert_eq!(b.chapter(5).unwrap().candidates.len(), 8);
}

#[test]
fn immutable_blobs_reject_corruption() {
    let dir = tempdir().unwrap();
    support::seed(dir.path()).unwrap();
    let s = Store::open(dir.path()).unwrap();
    let b = s.read(1).unwrap();
    let hash = &b.chapter(1).unwrap().head().body;
    fs::write(dir.path().join(format!("book-1/稿件/{hash}.md")), "corrupt").unwrap();
    assert!(s.text(1, hash).is_err());
    assert!(s.text(1, "../secret").is_err());
}
#[test]
fn retrieves_distant_evidence_and_blocks_late_conflicts() {
    let dir = tempdir().unwrap();
    support::seed(dir.path()).unwrap();
    let reviewer = server(dir.path(), Role::Reviewer);
    let ctx = reviewer
        .call("context", &json!({"book":1,"chapter":5}))
        .unwrap();
    assert!(
        ctx["related"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["chapter"] == 2 && v["excerpt"].as_str().unwrap().contains("三点十七分"))
    );
    let mut r = report();
    r["chapter"] = json!(1);
    r["report"]["issues"] = json!([{"level":"block","reason":"时间","evidence":"第一章","suggestion":"修正","quote":"六下"}]);
    reviewer.call("review", &r).unwrap();
    let c = handle(dir.path(), &json!({"op":"load","book":1,"chapter":1})).unwrap();
    assert_eq!(c["signed"], false);
    assert!(
        handle(
            dir.path(),
            &json!({"op":"packet","chapter":1,"epoch":1,"platform":"qidian"})
        )
        .is_err()
    );
}
#[test]
fn expired_conflicts_survive_unrelated_changes_until_rechecked() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    support::seed(root)?;
    let reviewer = server(root, Role::Reviewer);
    let mut r = report();
    r["chapter"] = json!(1);
    r["report"]["issues"] = json!([{"level":"block","reason":"时间","evidence":"第一章","suggestion":"修正","quote":"六下"}]);
    reviewer.call("review", &r)?;
    for epoch in 1..=2 {
        handle(
            root,
            &json!({"op":"save","book":1,"chapter":5,"epoch":epoch,"body":format!("修改{epoch}"),"title":"尾声","outline":"尾声"}),
        )?;
    }
    let state = handle(root, &json!({"op":"load","book":1,"chapter":1}))?;
    assert_eq!(state["canApprove"], false);
    assert_eq!(state["expiredPost"][0]["issues"][0]["level"], "block");
    let approve = json!({"op":"approve","book":1,"chapter":1,"epoch":3});
    assert!(handle(root, &approve).is_err());
    r["epoch"] = json!(3);
    r["report"]["issues"] = json!([]);
    reviewer.call("review", &r)?;
    assert_eq!(handle(root, &approve)?["signed"], true);
    Ok(())
}
#[test]
fn import_is_separate_and_keeps_the_originals() {
    let dir = tempdir().unwrap();
    support::seed(dir.path()).unwrap();
    let d = dir.path();
    let imported=handle(d,&json!({"op":"create","name":"导入","lore":"","files":[{"title":"之一","body":"一"},{"title":"之二","body":"二"}]})).unwrap();
    assert_eq!(imported["toc"].as_array().unwrap().len(), 2);
    assert_eq!(imported["chapter"], 1);
    assert_eq!(
        handle(d, &json!({"op":"load","book":2,"chapter":2})).unwrap()["draft"]["body"],
        "二"
    );
    assert_eq!(
        handle(d, &json!({"op":"load","book":1,"chapter":5})).unwrap()["name"],
        "雾港来信"
    );
}

#[test]
fn mcp_chapters_six_through_ten_require_author_and_both_roles() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let d = dir.path();
    support::seed(d)?;
    let writer = server(d, Role::Writer);
    let reviewer = server(d, Role::Reviewer);
    let original = Store::open(d)?.read(1)?;
    let mut epoch = original.epoch;
    for n in 6..=10 {
        let mut args = json!({"book":1,"chapter":n});
        assert!(writer.call("context", &args).is_err());
        assert!(writer.call("add", &args).is_err());
        let state = handle(
            d,
            &json!({"op":"add","book":1,"epoch":epoch,"title":format!("第{n}章"),"outline":"延续上一章"}),
        )?;
        assert_eq!(state["chapter"], n);
        let ctx = reviewer.call("context", &args)?;
        epoch = ctx["epoch"].as_u64().unwrap();
        let body = format!("第{n}章的候选正文");
        let proposal = json!({"book":1,"chapter":n,"epoch":epoch,"agent":"writer","body":body});
        let mut review = json!({"book":1,"chapter":n,"epoch":epoch,"agent":"reviewer","phase":"pre","report":{"summary":"已核对","issues":[]}});
        assert!(writer.call("review", &review).is_err());
        assert!(reviewer.call("propose", &proposal).is_err());
        assert!(writer.call("propose", &proposal).is_err());
        reviewer.call("review", &review)?;
        let pid = writer.call("propose", &proposal)?["proposal"].clone();
        args["proposal"] = pid.clone();
        let apply = json!({"op":"apply","chapter":n,"book":1,"proposal":pid,"epoch":epoch});
        assert!(handle(d, &apply).is_err());
        let preview = reviewer.call("context", &args)?;
        assert_eq!(preview["candidate"], body);
        assert_eq!(preview["current"]["body"], "");
        review["phase"] = json!("post");
        review["proposal"] = pid;
        reviewer.call("review", &review)?;
        assert!(writer.call("apply", &apply).is_err());
        assert!(reviewer.call("apply", &apply).is_err());
        let adopted = handle(d, &apply)?;
        assert_eq!(adopted["draft"]["body"], body);
        assert_eq!(adopted["signed"], false);
        assert!(writer.call("propose", &proposal).is_err());
        epoch = adopted["epoch"].as_u64().unwrap();
    }
    let finished = Store::open(d)?.read(1)?;
    assert_eq!(finished.chapters.len(), 10);
    for (before, after) in original.chapters.iter().zip(&finished.chapters) {
        assert_eq!(before.head().body, after.head().body);
        assert_eq!(before.versions.len(), after.versions.len());
    }
    Ok(())
}

#[test]
fn books_access_check_returns_no_manuscript_or_metadata() -> anyhow::Result<()> {
    let temp = tempdir()?;
    support::seed(temp.path())?;
    for role in [Role::Writer, Role::Reviewer] {
        let mut srv = server(temp.path(), role);
        assert_eq!(srv.tools().len(), 6);
        assert_eq!(
            srv.call("books", &json!({"checkOnly":true}))?,
            json!({"book":1,"indexReadable":true})
        );
        assert!(srv.call("books", &json!({"checkOnly":"true"})).is_err());
        assert!(srv.call("books", &json!({"checkOnly":null})).is_err());
        srv.scope = None;
        assert!(srv.call("books", &json!({"checkOnly":true})).is_err());
    }
    Ok(())
}

#[test]
#[cfg(unix)]
fn mcp_list_succeeds_even_when_library_open_is_denied() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempdir()?;
    let root = temp.path().join("Documents/fixture");
    support::seed(&root)?;
    let before = fs::read(root.join("book-1/book.json"))?;
    // Read-only test lock reproduces EACCES without any TCC changes.
    let lock = root.join(".lock");
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o400))?;
    if fs::OpenOptions::new().write(true).open(&lock).is_ok() {
        return Ok(());
    }
    for role in [Role::Writer, Role::Reviewer] {
        let srv = server(&root, role);
        assert_eq!(srv.tools().len(), 6);
        for (name, args) in [
            ("books", json!({})),
            ("books", json!({"checkOnly":true})),
            ("context", json!({"book":1,"chapter":5})),
        ] {
            let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
            let mut out = Vec::new();
            srv.serve(request.to_string().as_bytes(), &mut out)?;
            let result = serde_json::from_slice::<Value>(&out)?["result"].clone();
            assert_eq!(result["isError"], true);
            let msg = result["content"][0]["text"].as_str().unwrap();
            assert!(
                msg.contains("XULU_ACCESS_DENIED") && msg.contains("手动传递"),
                "{msg}"
            );
            assert!(!msg.contains("fixture"));
        }
    }
    assert_eq!(before, fs::read(root.join("book-1/book.json"))?);
    Ok(())
}

#[test]
fn access_check_does_not_create_a_missing_library() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let missing = dir.path().join("missing");
    let srv = server(&missing, Role::Writer);
    assert!(srv.call("books", &json!({"checkOnly":true})).is_err());
    assert!(!missing.exists());
    Ok(())
}

#[test]
fn planner_tools_preserve_body_scope_and_material_privacy() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    support::seed(root)?;
    let planner = server(root, Role::Planner);
    let reader = server(root, Role::Reader);
    let book = json!({"book":1});
    let plan = json!({"book":1,"epoch":1,"target":"plan","text":"新大纲"});
    for role in [Role::Reader, Role::Writer, Role::Reviewer, Role::Publisher] {
        assert!(server(root, role).call("save_outline", &plan).is_err());
        assert!(server(root, role).call("save_material", &book).is_err());
    }
    assert!(
        Server {
            root: root.into(),
            role: Role::Planner,
            scope: None
        }
        .call("save_outline", &plan)
        .is_err()
    );
    assert!(planner.call("outline", &json!({"book":2})).is_err());
    let old = reader.call("outline", &book)?;
    assert_eq!(planner.call("save_outline", &plan)?["epoch"], 2);
    assert!(planner.call("save_outline", &plan).is_err());
    let new = reader.call("outline", &book)?;
    assert_eq!(new["plan"], "新大纲");
    assert_eq!(new["lore"], old["lore"]);
    let load = json!({"op":"load","book":1,"chapter":1});
    let before = handle(root, &load)?;
    let chapter = json!({"book":1,"chapter":1,"epoch":2,"target":"chapter","text":"章细纲"});
    planner.call("save_outline", &chapter)?;
    let after = handle(root, &load)?;
    assert_eq!(after["draft"]["body"], before["draft"]["body"]);
    assert_eq!(
        reader.call("outline", &json!({"book":1,"chapter":1}))?["outline"],
        "章细纲"
    );
    assert_eq!(after["epoch"], 3);
    handle(
        root,
        &json!({"op":"save_material","book":1,"chapter":1,"epoch":3,"kind":"参考资料","title":"私人","body":"不可见"}),
    )?;
    let mut a = json!({"book":1,"epoch":3,"kind":"参考资料","title":"潮汐","body":"海港"});
    let created = planner.call("save_material", &a)?;
    assert_eq!(created["id"], 2);
    a["epoch"] = created["epoch"].clone();
    a["id"] = json!(1);
    a["revision"] = json!(1);
    assert!(planner.call("save_material", &a).is_err());
    a["id"] = json!(2);
    a["body"] = json!("修订");
    a["revision"] = json!(2);
    assert!(planner.call("save_material", &a).is_err());
    a["revision"] = json!(1);
    assert_eq!(planner.call("save_material", &a)?["revision"], 2);
    let catalog = reader.call("materials", &json!({"book":1,"kind":"参考资料"}))?;
    assert_eq!(catalog["materials"].as_array().unwrap().len(), 1);
    let doc = reader.call("materials", &json!({"book":1,"id":2}))?;
    assert_eq!(doc["body"], "修订");
    assert_eq!(doc["revision"], 2);
    assert!(
        reader
            .call("materials", &json!({"book":1,"kind":"未知"}))
            .is_err()
    );
    Ok(())
}

#[test]
fn planner_stdio_lists_and_executes_planning_tools() -> anyhow::Result<()> {
    let dir = tempdir()?;
    support::seed(dir.path())?;
    let exe = env!("CARGO_BIN_EXE_forge-mcp");
    assert!(
        !Command::new(exe)
            .arg("--home")
            .arg(dir.path())
            .args(["--role", "planner"])
            .stdin(Stdio::null())
            .output()?
            .status
            .success()
    );
    let mut child = Command::new(exe)
        .arg("--home")
        .arg(dir.path())
        .args(["--role", "planner", "--book", "1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    for (i,(method,params)) in [
        ("initialize",json!({})),
        ("tools/list",json!({})),
        ("tools/call",json!({"name":"outline","arguments":{"book":1}})),
        ("tools/call",json!({"name":"save_outline","arguments":{"book":1,"epoch":1,"target":"lore","text":"故事设定新版"}})),
        ("tools/call",json!({"name":"save_material","arguments":{"book":1,"epoch":2,"kind":"分卷大纲","title":"卷一","body":"开篇"}})),
        ("tools/call",json!({"name":"materials","arguments":{"book":1,"id":1}})),
    ].into_iter().enumerate(){
        writeln!(input,"{}",json!({"jsonrpc":"2.0","id":i,"method":method,"params":params}))?;
    }
    drop(input);
    let out = child.wait_with_output()?;
    assert!(out.status.success());
    let replies = String::from_utf8(out.stdout)?
        .lines()
        .map(serde_json::from_str::<Value>)
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(replies.len(), 6);
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 7);
    for name in ["outline", "materials", "save_outline", "save_material"] {
        assert!(tools.iter().any(|t| t["name"] == name));
    }
    for result in &replies[2..] {
        assert_eq!(result["result"]["isError"], false, "{result}");
    }
    let doc: Value =
        serde_json::from_str(replies[5]["result"]["content"][0]["text"].as_str().unwrap())?;
    assert_eq!(doc["body"], "开篇");
    assert_eq!(doc["epoch"], 3);
    Ok(())
}
