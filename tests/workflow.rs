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
