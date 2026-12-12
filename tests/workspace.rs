#![cfg(all(unix, feature = "pipeline"))]
mod support;

use anyhow::Result;
use forge_studio::{desktop::handle, local::CLIENTS, store::Store};
use serde_json::{Value, json};
use std::{
    env, fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
};

// Exercise the desktop and the real worker in separate processes with isolated
// local settings. Only the external client executables are stand-ins.
#[test]
fn workspace_routing() -> Result<()> {
    if env::var_os("FORGE_WS_FIXTURE").is_none() {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().canonicalize()?;
        fs::write(home.join("workspace-test"), "")?;
        let output = Command::new(env::current_exe()?)
            .current_dir(&home)
            .env_clear()
            .env("FORGE_WS_FIXTURE", "1")
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "en_US.UTF-8")
            .arg("--nocapture")
            .output()?;
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return Ok(());
    }
    let home = env::current_dir()?;
    assert!(home.join("workspace-test").is_file());
    assert_eq!(env::var_os("HOME").unwrap(), home);
    let root = home.join("书库");
    support::seed(&root)?;
    let wd = home.join("测试 工作区");
    let sub = wd.join("子目录");
    let bin = home.join("clients");
    let log = home.join("calls");
    fs::create_dir_all(&sub)?;
    fs::create_dir(&bin)?;
    fs::create_dir(wd.join(".gemini"))?;
    fs::write(wd.join(".gemini/settings.json"), "{}")?;
    fs::write(wd.join("已有文档.md"), "保留原文")?;
    let gui = |a: Value| handle(&root, &a);
    let original = gui(json!({"op":"load","book":1}))?;
    let default = root.join("工作区/作品-1");
    assert_eq!(original["workspace"]["path"], json!(default));
    assert!(default.is_dir());
    let bind = |book: u64, previous: &Path, dest: &Path| {
        gui(
            json!({"op":"bind_workspace","book":book,"epoch":1,"previous":previous,"workspacePath":dest}),
        )
    };
    assert!(bind(1, &default, &home).is_err());
    assert!(bind(1, &default, &root.join("book-1")).is_err());
    assert!(bind(1, &default, &home.join("missing")).is_err());
    let bound = bind(1, &default, &wd)?;
    assert_eq!(bound["epoch"], original["epoch"]);
    assert_eq!(bound["post"], original["post"]);
    assert_eq!(bound["workspace"]["path"], json!(wd));
    assert_eq!(gui(json!({"op":"load"}))?["workspace"], bound["workspace"]);
    assert!(bind(1, &default, &sub).is_err());
    assert!(!fs::read_to_string(root.join("book-1/book.json"))?.contains("测试 工作区"));
    assert!(gui(json!({"op":"create","name":"重复绑定","lore":"","workspacePath":sub})).is_err());
    let other = home.join("另一本书");
    fs::create_dir(&other)?;
    let other_state = gui(json!({"op":"create","name":"另一部","lore":"","workspacePath":other}))?;
    assert_eq!(other_state["book"], 2);
    assert_eq!(other_state["workspace"]["path"], json!(other));
    assert!(bind(2, &other, &wd).is_err());
    assert_eq!(
        gui(json!({"op":"load","book":1}))?["workspace"],
        bound["workspace"]
    );

    let shim = r#"#!/bin/sh
set -eu
[ -z "${FORGE_HOME-}" ] && [ -z "${FORGE_EXPECT_WORKSPACE-}" ] || exit 2
here=$(pwd -P)
[ "$here" = "$(cd "$PWD" && pwd -P)" ] || exit 3
printf '%s|%s\n' "${0##*/}" "$here" >> "$LOG"
input=$(cat)
case "$input" in
  *小说主笔*) echo '新写的候选正文' ;;
  *) case "${0##*/}" in
      gemini) echo '{"response":"{\"summary\":\"核对完成\",\"issues\":[]}"}' ;;
      codebuddy) echo '{"type":"result","subtype":"success","is_error":false,"result":"{\"summary\":\"核对完成\",\"issues\":[]}"}' ;;
      *) echo '{"summary":"核对完成","issues":[]}' ;;
    esac ;;
esac
"#;
    for &(cli, _) in CLIENTS {
        let path = bin.join(cli);
        fs::write(&path, shim)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    }
    let run = |task: &str, reviewer: &str, second: &str| -> Result<_> {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_forge-pipeline"));
        cmd.args(["1", "5", task])
            .env("FORGE_HOME", &root)
            .env("LOG", &log)
            .env("FORGE_CLI_DIR", &bin)
            .env("FORGE_WRITER_CLI", "codex")
            .env("FORGE_REVIEWER_CLI", reviewer)
            .env("FORGE_REVIEWER_MODEL", "test");
        if !second.is_empty() {
            cmd.env("FORGE_PARALLEL", "1")
                .env("FORGE_SECONDARY_CLI", second);
        }
        Ok(cmd.output()?)
    };
    for (task, first, second) in [
        ("generate", "gemini", "claude"),
        ("check", "ollama", "dsh"),
        ("pre", "codebuddy", ""),
    ] {
        let result = run(task, first, second)?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let calls = fs::read_to_string(&log)?;
    assert_eq!(calls.lines().count(), 8);
    for &(cli, _) in CLIENTS {
        assert!(
            calls
                .lines()
                .any(|line| line == format!("{cli}|{}", wd.display())),
            "未验证 {cli} 的工作目录"
        );
    }
    assert!(
        calls
            .lines()
            .all(|l| l.split_once('|').unwrap().1 == wd.to_str().unwrap()),
        "{calls}"
    );
    assert_eq!(fs::read_to_string(wd.join(".gemini/settings.json"))?, "{}");
    assert_eq!(fs::read_dir(&wd)?.count(), 3);
    gui(
        json!({"op":"save_material","book":1,"epoch":1,"kind":"参考资料","title":"私人","body":"个人笔记"}),
    )?;
    gui(
        json!({"op":"save_material","book":1,"epoch":1,"kind":"人物设定","title":"沈砚","body":"修钟师","shared":true}),
    )?;
    let copy = gui(json!({"op":"workspace_export","book":1,"epoch":2,"previous":wd}))?;
    let copy = Path::new(copy["exported"].as_str().unwrap());
    assert_eq!(copy.parent(), Some(wd.as_path()));
    assert!(copy.join("全书.md").is_file());
    assert!(!copy.join("资料/参考资料").exists());
    assert_eq!(
        fs::read_to_string(copy.join("资料/人物设定/0002-沈砚.md"))?,
        "修钟师"
    );
    let moved = home.join("移动后");
    fs::rename(&wd, &moved)?;
    assert!(!run("check", "claude", "")?.status.success());
    assert_eq!(calls, fs::read_to_string(&log)?);
    assert!(gui(json!({"op":"load","book":1}))?["workspace"]["error"].is_string());
    assert!(run("probe", "gemini", "")?.status.success());
    assert!(
        !fs::read_to_string(&log)?
            .lines()
            .last()
            .unwrap()
            .contains("测试 工作区")
    );
    symlink(&other, &wd)?;
    assert!(!run("check", "claude", "")?.status.success());
    let reset = gui(json!({"op":"bind_workspace","book":1,"epoch":2,"previous":wd,"reset":true}))?;
    assert_eq!(reset["workspace"]["path"], json!(default));
    assert_eq!(fs::read_to_string(moved.join("已有文档.md"))?, "保留原文");
    assert!(run("check", "claude", "")?.status.success());
    assert!(
        fs::read_to_string(&log)?
            .lines()
            .last()
            .unwrap()
            .ends_with(default.to_str().unwrap())
    );
    assert_eq!(Store::open(&root)?.agent_workspace(2)?, other);
    Ok(())
}

#[test]
fn workbuddy_acp_restricts_tools_and_assembles_message_chunks() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().canonicalize()?;
    let root = home.join("library");
    support::seed(&root)?;
    let wd = Store::open(&root)?.agent_workspace(1)?;
    let cli = home.join("codebuddy");
    fs::write(
        &cli,
        r#"#!/bin/sh
set -eu
[ "$1" = "--acp" ] && [ "$PWD" = "$EXPECTED" ] || exit 1
read -r init
case "$init" in *initialize*) ;; *) exit 2;; esac
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
read -r new
case "$new" in *session/new*"$EXPECTED"*) ;; *) exit 3;; esac
echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}'
read -r req
case "$req" in *session/prompt*沈砚*) ;; *) exit 4;; esac
echo '{"jsonrpc":"2.0","id":"permission","method":"session/request_permission","params":{}}'
read -r permission
case "$permission" in *cancelled*) ;; *) exit 5;; esac
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"忽略"}}}}'
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"{\"summary\":\"ACP确认\","}}}}'
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"\"issues\":[]}"}}}}'
echo '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}'
"#,
    )?;
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700))?;
    let out = Command::new(env!("CARGO_BIN_EXE_forge-pipeline"))
        .args(["1", "5", "check"])
        .env("FORGE_HOME", &root)
        .env("FORGE_CLI_DIR", &home)
        .env("EXPECTED", wd)
        .env("FORGE_REVIEWER_CLI", "codebuddy-acp")
        .output()?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        handle(&root, &json!({"op":"load","chapter":5}))?["post"]
            .to_string()
            .contains("ACP确认")
    );
    Ok(())
}
