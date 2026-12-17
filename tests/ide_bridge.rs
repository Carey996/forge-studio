#![cfg(unix)]
mod support;
use anyhow::Result;
use forge_studio::desktop::handle;
use serde_json::{Value, json};
use std::path::Path;
#[path = "support/task_client.rs"]
mod task_client;
use task_client::Client;
impl Client {
    fn start(home: &Path, role: &str) -> Result<Self> {
        Self::spawn(
            home,
            Path::new(env!("CARGO_BIN_EXE_forge-mcp")),
            &["--ide-task", role],
        )
    }
}
#[test]
fn task_helper_cannot_read_the_library_without_consent() -> Result<()> {
    let home = tempfile::tempdir()?;
    for role in ["writer", "reviewer"] {
        let mut client = Client::start(home.path(), role)?;
        assert_eq!(
            client.rpc("initialize", json!({}))?["capabilities"]["tools"],
            json!({})
        );
        let tools = client.rpc("tools/list", json!({}))?["tools"].clone();
        assert_eq!(tools.as_array().unwrap().len(), 2);
        for name in [
            "books",
            "context",
            "review",
            "propose",
            "apply",
            "read_file",
            "task_draft",
            "task_review",
        ] {
            assert!(client.call(name, json!({"task":"not-a-grant"})).is_err());
        }
    }
    assert_eq!(std::fs::read_dir(home.path())?.count(), 0);
    Ok(())
}

use forge_studio::bridge::{Preview, Selection, Task};
use std::time::Duration;

fn review(task: &str, ctx: &Value, block: bool) -> Value {
    let mut v = ctx["header"].clone();
    v["task"] = json!(task);
    v["report"] = json!({"summary":"核对完成","issues":if block{json!([{"level":"block","reason":"时间","evidence":"前文","suggestion":"修改","quote":"时间"}])}else{json!([])}});
    v
}
fn setup() -> Result<(tempfile::TempDir, Value)> {
    let d = tempfile::tempdir()?;
    let root = d.path().join("library");
    support::seed(&root)?;
    for (title, shared, archived) in [
        ("PRIVATE", false, false),
        ("VISIBLE", true, false),
        ("ARCHIVED", true, true),
    ] {
        let s = handle(&root, &json!({"op":"load"}))?;
        handle(
            &root,
            &json!({"op":"save_material","epoch":s["epoch"],"title":title,"body":format!("{title} contents"),"kind":"参考资料","shared":shared,"archived":archived}),
        )?;
    }
    let s = handle(&root, &json!({"op":"load"}))?;
    let s = handle(
        &root,
        &json!({"op":"add","title":"测试","outline":"测试细纲","epoch":s["epoch"]}),
    )?;
    Ok((d, s))
}
fn start(home: &Path, state: &Value, secs: u64) -> Result<Task> {
    let p = Preview::prepare(
        &home.join("library"),
        state,
        Selection {
            materials: true,
            ..Default::default()
        },
    )?;
    assert!(p.text().contains("VISIBLE contents"));
    for secret in ["PRIVATE", "ARCHIVED", "book-1", "/library", "workspace"] {
        assert!(!p.text().contains(secret))
    }
    p.authorize(home, Duration::from_secs(secs))
}
#[test]
fn isolated_ide_protocol_requires_human_acceptance() -> Result<()> {
    let (dir, s) = setup()?;
    let home = dir.path();
    let root = home.join("library");
    let t = start(home, &s, 60)?;
    let id = t.code();
    let mut w = Client::start(home, "writer")?;
    let mut r = Client::start(home, "reviewer")?;
    let auth = json!({"task":id});
    assert!(w.call("task_writer_read", auth.clone()).is_err());
    assert!(r.call("task_writer_read", auth.clone()).is_err());
    let pre = r.call("task_reviewer_read", auth.clone())?;
    for (field, value) in [
        ("book", json!(2)),
        ("epoch", json!(0)),
        ("chapter", json!(5)),
        ("proposal", json!(9)),
        ("stage", json!("post")),
        ("op", json!("apply")),
    ] {
        let mut bad = review(id, &pre, false);
        bad[field] = value;
        assert!(r.call("task_reviewer_submit", bad).is_err());
    }
    let accepted = review(id, &pre, false);
    r.call("task_reviewer_submit", accepted.clone())?;
    assert!(r.call("task_reviewer_submit", accepted).is_err());
    let mut draft = w.call("task_writer_read", auth.clone())?["header"].clone();
    draft["task"] = json!(id);
    draft["body"] = json!("隔离候选稿");
    w.call("task_writer_submit", draft)?;
    let post = r.call("task_reviewer_read", auth)?;
    let pid = post["header"]["proposal"].clone();
    assert_eq!(post["context"]["candidate"], "隔离候选稿");
    let mut wrong = review(id, &post, false);
    wrong["proposal"] = json!(99999);
    assert!(r.call("task_reviewer_submit", wrong).is_err());
    let apply = json!({"op":"apply","book":1,"chapter":6,"proposal":pid,"epoch":s["epoch"]});
    assert!(handle(&root, &apply).is_err());
    r.call("task_reviewer_submit", review(id, &post, false))?;
    assert!(t.status().done);
    assert_eq!(handle(&root, &json!({"op":"load"}))?["draft"]["body"], "");
    assert_eq!(handle(&root, &apply)?["draft"]["body"], "隔离候选稿");
    Ok(())
}

#[test]
fn revoke_expire_disconnect_and_stale_edits_block_submissions() -> Result<()> {
    for reason in ["revoke", "expire", "disconnect", "edit", "block"] {
        let (d, s) = setup()?;
        let home = d.path();
        let root = home.join("library");
        let task = start(home, &s, if reason == "expire" { 1 } else { 60 })?;
        let id = task.code();
        let mut r = Client::start(home, "reviewer")?;
        let mut w = Client::start(home, "writer")?;
        let ctx = r.call("task_reviewer_read", json!({"task":id}))?;
        let submit = review(id, &ctx, reason == "block");
        match reason {
            "revoke" => task.revoke(),
            "expire" => std::thread::sleep(Duration::from_millis(1100)),
            "disconnect" => {
                r.0.kill()?;
                r.0.wait()?;
                for _ in 0..60 {
                    if task.status().done {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
            "edit" => {
                handle(
                    &root,
                    &json!({"op":"save","title":"用户修改","epoch":s["epoch"],"chapter":6,"outline":"已改变","body":"作者原文"}),
                )?;
            }
            _ => {
                assert_eq!(
                    r.call("task_reviewer_submit", submit.clone())?["blocked"],
                    true
                );
            }
        }
        if reason != "disconnect" {
            assert!(r.call("task_reviewer_submit", submit).is_err());
        }
        assert!(task.status().done, "{reason}");
        assert!(w.call("task_writer_read", json!({"task":id})).is_err());
        let state = handle(&root, &json!({"op":"load"}))?;
        assert_eq!(
            state["draft"]["body"],
            if reason == "edit" { "作者原文" } else { "" }
        );
        assert_eq!(state["candidates"], json!([]));
        assert_eq!(
            state["pre"].as_array().unwrap().len(),
            usize::from(reason == "block")
        );
    }
    Ok(())
}

#[test]
fn resume_only_reviews_the_authorized_candidate_and_blocks_conflict() -> Result<()> {
    let (d, s) = setup()?;
    let home = d.path();
    let root = home.join("library");
    let task = start(home, &s, 60)?;
    let mut r = Client::start(home, "reviewer")?;
    let mut w = Client::start(home, "writer")?;
    let a = json!({"task":task.code()});
    let pre = r.call("task_reviewer_read", a.clone())?;
    r.call("task_reviewer_submit", review(task.code(), &pre, false))?;
    let mut draft = w.call("task_writer_read", a)?["header"].clone();
    draft["task"] = json!(task.code());
    draft["body"] = json!("待复核稿");
    let pid = w.call("task_writer_submit", draft)?["proposal"].clone();
    task.revoke();
    let state = handle(&root, &json!({"op":"load"}))?;
    let preview = Preview::prepare(&root, &state, Selection::default())?;
    assert!(!preview.text().contains("VISIBLE"));
    assert_eq!(json!(preview.proposal()), pid);
    let next = preview.authorize(home, Duration::from_secs(60))?;
    let a = json!({"task":next.code()});
    assert!(w.call("task_writer_read", a.clone()).is_err());
    let post = r.call("task_reviewer_read", a)?;
    assert_eq!(post["header"]["proposal"], pid);
    assert_eq!(post["context"]["candidate"], "待复核稿");
    let result = r.call("task_reviewer_submit", review(next.code(), &post, true))?;
    assert_eq!(result["blocked"], true);
    assert!(
        handle(
            &root,
            &json!({"op":"apply","epoch":state["epoch"],"proposal":pid})
        )
        .is_err()
    );
    assert_eq!(handle(&root, &json!({"op":"load"}))?["draft"]["body"], "");
    Ok(())
}

#[test]
fn material_revocation_invalidates_pending_and_active_grants() -> Result<()> {
    let (dir, state) = setup()?;
    let home = dir.path();
    let root = home.join("library");
    let selection = Selection {
        materials: true,
        ..Default::default()
    };
    let pending = Preview::prepare(&root, &state, selection)?;
    let active = start(home, &state, 60)?;
    let mut r = Client::start(home, "reviewer")?;
    let auth = json!({"task":active.code()});
    let context = r.call("task_reviewer_read", auth.clone())?;
    assert_eq!(context["context"]["materials"].as_array().unwrap().len(), 1);
    assert_eq!(
        context["context"]["materials"][0]["excerpt"],
        "VISIBLE contents"
    );
    assert!(context["context"].get("lore").is_none());
    let updated = handle(
        &root,
        &json!({"op":"save_material","book":1,"chapter":6,"epoch":state["epoch"],"id":2,"revision":1,"kind":"参考资料","title":"VISIBLE","body":"VISIBLE contents","shared":false}),
    )?;
    assert!(pending.authorize(home, Duration::from_secs(60)).is_err());
    assert!(r.call("task_reviewer_read", auth).is_err());
    assert!(active.status().done);
    assert!(
        !Preview::prepare(&root, &updated, selection)?
            .text()
            .contains("VISIBLE")
    );
    assert!(
        handle(&root, &json!({"op":"load"}))?["pre"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    Ok(())
}

fn mock(home: &Path, mode: &str) -> Result<std::path::PathBuf> {
    use std::{fs, os::unix::fs::PermissionsExt};
    let exe = home.join("codebuddy");
    fs::write(&exe, include_bytes!("support/mock_cli.py"))?;
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
    fs::write(home.join("mode"), mode)?;
    Ok(exe)
}
fn wait(task: &Task) -> forge_studio::bridge::Status {
    let now = std::time::Instant::now();
    loop {
        let status = task.status();
        if status.done {
            return status;
        }
        assert!(
            now.elapsed() < Duration::from_secs(12),
            "{}",
            status.message
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}
#[test]
fn cli_report_revision_preserves_original_and_requires_fresh_acceptance() -> Result<()> {
    let (d, s) = setup()?;
    let home = d.path();
    let root = home.join("library");
    let load = || handle(&root, &json!({"op":"load"}));
    let apply = |pid: u64| {
        handle(
            &root,
            &json!({"op":"apply","epoch":s["epoch"],"proposal":pid}),
        )
    };
    let ttl = Duration::from_secs(15);
    let task =
        Preview::prepare(&root, &s, Selection::default())?.start_cli(mock(home, "post")?, ttl)?;
    let status = wait(&task);
    assert_eq!(status.results.len(), 3, "{}", status.message);
    let original = status.proposal.unwrap();
    assert!(apply(original).is_err());
    let state = load()?;
    assert!(Preview::selected(&root, &state, Selection::default(), Some(9999)).is_err());
    assert!(Preview::prepare(&root, &state, Selection::default()).is_err());
    let revision = Preview::selected(&root, &state, Selection::default(), Some(original))?;
    assert!(revision.text().contains("改成夜晚"));
    let revised = revision.start_cli(mock(home, "ok")?, ttl)?;
    let status = wait(&revised);
    assert_eq!(status.results.len(), 3, "{}", status.message);
    let pid = status.proposal.unwrap();
    assert_ne!(pid, original);
    let after = load()?;
    assert_eq!(after["draft"]["body"], "");
    assert_eq!(after["candidates"][0], state["candidates"][0]);
    assert_eq!(after["candidates"][1]["reviews"][0]["issues"], json!([]));
    assert!(apply(original).is_err());
    assert_eq!(
        std::fs::read_to_string(home.join("calls"))?,
        "pre\ndraft\npost\npre\ndraft\npost\n"
    );
    assert_eq!(apply(pid)?["draft"]["body"], "修订后新稿");
    Ok(())
}

#[test]
fn cli_errors_stop_without_leaks_or_implicit_acceptance() -> Result<()> {
    for mode in [
        "wrong", "wrong_id", "auth", "invalid", "pre", "revoke", "expire", "edit",
    ] {
        let (d, s) = setup()?;
        let home = d.path();
        let root = home.join("library");
        let pause = matches!(mode, "revoke" | "expire");
        let exe = mock(home, if pause { "wait" } else { mode })?;
        let task = Preview::prepare(&root, &s, Selection::default())?.start_cli(
            exe,
            Duration::from_secs(if mode == "expire" { 2 } else { 15 }),
        )?;
        if pause {
            for _ in 0..60 {
                if home.join("calls").is_file() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            assert!(home.join("calls").is_file());
            if mode == "revoke" {
                task.revoke();
            }
        }
        if mode == "edit" {
            handle(
                &root,
                &json!({"op":"save","title":"作者更新","outline":"更新","body":"保留","epoch":s["epoch"]}),
            )?;
        }
        let status = wait(&task);
        assert!(!status.message.contains("PRIVATE") && !status.message.contains("TOKEN"));
        if mode == "auth" {
            assert!(status.message.contains("登录"), "{}", status.message);
        }
        if mode == "pre" {
            assert!(status.message.contains("硬冲突"));
        }
        let state = handle(&root, &json!({"op":"load"}))?;
        assert_eq!(
            state["draft"]["body"],
            if mode == "edit" { "保留" } else { "" }
        );
        if mode == "wrong_id" {
            assert_eq!(state["candidates"][0]["reviews"], json!([]));
            assert!(
                handle(
                    &root,
                    &json!({"op":"apply","epoch":s["epoch"],"proposal":status.proposal.unwrap()})
                )
                .is_err()
            );
        } else {
            assert_eq!(state["candidates"], json!([]), "{mode}");
        }
    }
    Ok(())
}

#[test]
fn isolated_runners_auto_revise_once_and_never_apply() -> Result<()> {
    use forge_studio::bridge::Runner;
    for runner in Runner::ALL {
        let (dir, state) = setup()?;
        let home = dir.path();
        let root = home.join("library");
        let path = home.join(runner.id());
        let source = mock(home, "once")?;
        if source != path {
            std::fs::rename(source, &path)?;
        }
        let task = Preview::prepare(&root, &state, Selection::default())?.start_with(
            runner,
            path,
            Duration::from_secs(25),
            true,
        )?;
        let status = wait(&task);
        assert_eq!(status.results.len(), 7, "{runner:?}: {}", status.message);
        assert_eq!(
            std::fs::read_to_string(home.join("calls"))?,
            "pre\ndraft\npost\npre\ndraft\npost\n"
        );
        let after = handle(&root, &json!({"op":"load"}))?;
        let c = after["candidates"].as_array().unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(after["draft"]["body"], "");
        assert_eq!(c[0]["reviews"][0]["issues"][0]["level"], "block");
        assert_eq!(c[1]["reviews"][0]["issues"], json!([]));
        assert!(c[1]["agent"].as_str().unwrap().starts_with(runner.label()));
        assert_eq!(c[1]["id"], json!(status.proposal));
        let accept = |id: &Value| {
            handle(
                &root,
                &json!({"op":"apply","epoch":after["epoch"],"proposal":id}),
            )
        };
        assert!(accept(&c[0]["id"]).is_err());
        assert_eq!(accept(&c[1]["id"])?["draft"]["body"], "修订后新稿");
    }
    Ok(())
}

#[test]
fn automatic_revision_is_bounded_and_source_checked() -> Result<()> {
    use forge_studio::bridge::Runner;
    for (mode, count) in [("pre", 1), ("post", 6), ("bad_source", 4), ("wrong_id", 3)] {
        let (dir, state) = setup()?;
        let home = dir.path();
        let root = home.join("library");
        let task = Preview::prepare(&root, &state, Selection::default())?.start_with(
            Runner::CodeBuddy,
            mock(home, mode)?,
            Duration::from_secs(25),
            true,
        )?;
        let status = wait(&task);
        assert_eq!(
            std::fs::read_to_string(home.join("calls"))?.lines().count(),
            count,
            "{mode}: {}",
            status.message
        );
        let after = handle(&root, &json!({"op":"load"}))?;
        assert_eq!(after["draft"]["body"], "");
        for candidate in after["candidates"].as_array().unwrap() {
            assert!(
                handle(
                    &root,
                    &json!({"op":"apply","proposal":candidate["id"],"epoch":state["epoch"]})
                )
                .is_err()
            );
        }
    }
    Ok(())
}

#[test]
fn stream_preview_is_disposable_even_after_a_valid_looking_draft() -> Result<()> {
    use std::{fs, thread, time::Instant};
    for mode in [
        "hold",
        "expire",
        "missing",
        "truncated",
        "failed",
        "badexit",
        "duplicate",
        "unsupported",
        "huge",
        "legacy",
    ] {
        let (d, s) = setup()?;
        let home = d.path();
        let root = home.join("library");
        let load = || handle(&root, &json!({"op":"load"}));
        let exe = mock(home, if mode == "expire" { "hold" } else { mode })?;
        let task = Preview::prepare(&root, &s, Selection::default())?.start_output(
            forge_studio::bridge::Runner::CodeBuddy,
            exe,
            Duration::from_secs(if mode == "expire" { 3 } else { 15 }),
            false,
            mode != "legacy",
        )?;
        if matches!(mode, "hold" | "expire" | "huge") {
            let now = Instant::now();
            let expected = if mode == "huge" { 34000 } else { 4 };
            loop {
                let status = task.status();
                if let Some(live) = status.live
                    && live.chars == expected
                {
                    assert_eq!(
                        live.tail,
                        if mode == "huge" {
                            "鲸".repeat(480)
                        } else {
                            "纸鲸预览".to_owned()
                        }
                    );
                    assert_eq!(load()?["candidates"], json!([]));
                    assert_eq!(load()?["draft"]["body"], "");
                    break;
                }
                assert!(
                    !status.done && now.elapsed() < Duration::from_secs(6),
                    "{mode} {}",
                    status.message
                );
                thread::sleep(Duration::from_millis(10));
            }
            if mode == "hold" {
                task.revoke();
            }
            if mode == "huge" {
                fs::write(home.join("resume"), "")?;
            }
        }
        let status = wait(&task);
        assert!(status.live.is_none());
        assert!(!status.message.contains("HIDDEN_REASONING"));
        let after = load()?;
        assert!(!after.to_string().contains("HIDDEN_REASONING"));
        assert_eq!(after["draft"]["body"], "");
        if matches!(mode, "legacy" | "huge") {
            assert_eq!(status.results.len(), 3, "{mode} {}", status.message);
            assert_eq!(
                fs::read_to_string(home.join("calls"))?,
                "pre\ndraft\npost\n"
            );
            let accepted = handle(
                &root,
                &json!({"op":"apply","epoch":s["epoch"],"proposal":status.proposal.unwrap()}),
            )?;
            assert_eq!(
                accepted["draft"]["body"],
                if mode == "huge" {
                    "雨".repeat(34000)
                } else {
                    "待修候选".to_owned()
                }
            );
        } else {
            assert_eq!(after["candidates"], json!([]), "{mode}");
            assert_eq!(
                fs::read_to_string(home.join("calls"))?,
                if mode == "unsupported" {
                    "pre\n"
                } else {
                    "pre\ndraft\n"
                },
                "{mode}"
            );
            if mode == "unsupported" {
                assert!(status.message.contains("仅接收最终结果"));
            }
            if mode == "expire" {
                assert!(status.message.contains("过期"));
            }
        }
    }
    Ok(())
}

#[test]
fn revision_utf8_split_or_corrupt_never_overwrites_blocked_candidate() -> Result<()> {
    for mode in ["split_utf8", "bad_utf8", "cut_utf8"] {
        let (d, s) = setup()?;
        let root = d.path().join("library");
        let task = Preview::prepare(&root, &s, Selection::default())?.start_with(
            forge_studio::bridge::Runner::CodeBuddy,
            mock(d.path(), mode)?,
            Duration::from_secs(20),
            true,
        )?;
        let status = wait(&task);
        let state = handle(&root, &json!({"op":"load"}))?;
        let cs = state["candidates"].as_array().unwrap();
        assert_eq!(state["draft"]["body"], "");
        assert!(status.revising && status.live.is_none());
        assert_eq!(cs[0]["reviews"][0]["issues"][0]["level"], "block");
        assert!(
            handle(
                &root,
                &json!({"op":"apply","epoch":s["epoch"],"proposal":cs[0]["id"]})
            )
            .is_err()
        );
        if mode == "split_utf8" {
            assert_eq!(cs.len(), 2, "{}", status.message);
            assert_eq!(cs[1]["reviews"][0]["issues"], json!([]));
            assert_eq!(
                handle(
                    &root,
                    &json!({"op":"apply","epoch":s["epoch"],"proposal":cs[1]["id"]})
                )?["draft"]["body"],
                "修订后新稿"
            );
        } else {
            assert_eq!(cs.len(), 1);
            assert_eq!(status.stage, "draft");
            assert!(
                status.message.contains(if mode == "bad_utf8" {
                    "无效 UTF-8"
                } else {
                    "UTF-8 字符截断"
                }),
                "{}",
                status.message
            );
            assert!(!status.message.contains("修订后新稿"));
            assert_eq!(
                std::fs::read_to_string(d.path().join("calls"))?,
                "pre\ndraft\npost\npre\ndraft\n"
            );
        }
    }
    Ok(())
}
