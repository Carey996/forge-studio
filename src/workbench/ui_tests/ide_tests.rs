use super::*;
#[path = "../../../tests/support/task_client.rs"]
mod task_client;

#[test]
fn codebuddy_ide_guided_setup() -> Result<()> {
    use std::{env, fs, process::Command};
    if env::var_os("XULU_UI_SANDBOX").is_none() {
        let dir = tempfile::tempdir()?;
        let home = dir.path().canonicalize()?;
        let exe = home.join("workbench-test");
        fs::copy(env::current_exe()?, &exe)?;
        let worker = env::var_os("FORGE_UI_TEST_MCP").map(PathBuf::from);
        fs::copy(
            worker.clone().unwrap_or(env::current_exe()?),
            home.join("forge-mcp"),
        )?;
        let result = Command::new(exe)
            .args([
                "--exact",
                "workbench::ui_tests::ide_tests::codebuddy_ide_guided_setup",
                "--nocapture",
            ])
            .current_dir(&home)
            .env_clear()
            .env("HOME", &home)
            .env("FORGE_CLI_DIR", &home)
            .env("PATH", "/usr/bin:/bin")
            .env(
                "XULU_UI_SANDBOX",
                if worker.is_some() { "probe" } else { "setup" },
            )
            .output()?;
        assert!(
            result.status.success(),
            "{} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return Ok(());
    }
    let home = env::current_dir()?;
    assert_eq!(home, forge_studio::system::home().unwrap());
    assert_eq!(env::current_exe()?, home.join("workbench-test"));
    assert!(!home.join(".codebuddy").exists() && !home.join("Applications").exists());
    let path = home.join(".codebuddy/mcp.json");
    let ide = home.join("Applications/CodeBuddy CN.app/Contents/MacOS/Electron");
    let (dir, mut ui) = editor()?;
    let state = ui
        .app
        .request(json!({"op":"add","title":"第六章","outline":"去港口"}))?;
    ui.app.receive(state)?;
    let manifest = dir.path().join("book-1/book.json");
    let before = fs::read(&manifest)?;
    fn click(ui: &mut Harness<Studio>, label: &str) {
        ui.click(Role::Button, label);
        if label == "外部协作" && ui.app.form.client != "codebuddy-ide" {
            assert!(ui.app.form.agent.clients.iter().any(|(id, _)| id == "codebuddy-ide"));
            ui.app.form.client = "codebuddy-ide".into();
            ui.app.request_mcp_roles("status", vec!["writer".into(), "reviewer".into()], false);
        }
        let start = Instant::now();
        while (ui.app.busy || ui.app.form.mcp_seq != 0) && start.elapsed() < Duration::from_secs(8) {
            ui.frame();
            std::thread::sleep(Duration::from_millis(5));
        }
        ui.frame();
        assert!(!ui.app.busy);
    }
    click(&mut ui, "外部协作");
    assert!(ui.find(Role::Button, "接入主笔和校验员").is_none());
    assert!(!path.exists());
    fs::create_dir_all(ide.parent().unwrap())?;
    fs::write(&ide, "fixture")?;
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, "{")?;
    click(&mut ui, "重新检测");
    assert!(ui.app.error.contains("mcp.json"));
    assert_eq!(fs::read_to_string(&path)?, "{");
    let other = json!({"mcpServers":{"user":{"command":"keep"}},"other":true});
    fs::write(&path, other.to_string())?;
    click(&mut ui, "重新检测");
    // A bad external edit after detection must not be replaced by a stale connect.
    fs::write(&path, "{")?;
    click(&mut ui, "接入主笔和校验员");
    assert!(ui.app.error.contains("mcp.json"));
    assert_eq!(fs::read_to_string(&path)?, "{");
    fs::write(&path, other.to_string())?;
    click(&mut ui, "重新检测");
    click(&mut ui, "接入主笔和校验员");
    let configured = fs::read(&path)?;
    let mut doc: Value = serde_json::from_slice(&configured)?;
    assert_eq!(doc["other"], true);
    assert_eq!(doc["mcpServers"]["user"], other["mcpServers"]["user"]);
    let servers = doc["mcpServers"].as_object().unwrap();
    assert_eq!(servers.len(), 3);
    let writer = servers
        .keys()
        .find(|k| k.ends_with("-writer"))
        .unwrap()
        .clone();
    let reviewer = servers
        .keys()
        .find(|k| k.ends_with("-reviewer"))
        .unwrap()
        .clone();
    assert!(ui.find(Role::Button, "接入主笔和校验员").is_none());
    if env::var("XULU_UI_SANDBOX")? == "probe" {
        fs::rename(home.join("forge-mcp"), home.join("worker-away"))?;
        click(&mut ui, "验证本地工具");
        assert!(ui.app.error.contains("forge-mcp"));
        assert_eq!(fs::read(&path)?, configured);
        fs::rename(home.join("worker-away"), home.join("forge-mcp"))?;
        click(&mut ui, "重新检测");
        click(&mut ui, "验证本地工具");
        assert!(ui.app.error.is_empty(), "{}", ui.app.error);
        assert!(ui.find(Role::Button, "再次验证本地工具").is_some());
    }
    let prompt = ui
        .click(Role::Button, "复制本章创作指令")
        .clipboard
        .unwrap();
    assert!(
        prompt.contains("book=1")
            && prompt.contains("第 6 章")
            && prompt.contains("phase=pre")
            && prompt.contains("phase=post")
            && prompt.contains("人工采纳")
            && !prompt.contains("去港口")
    );
    click(&mut ui, "关闭面板");
    assert_eq!(fs::read(&manifest)?, before);
    // Use only the copied, trusted test binary with the arguments produced by the UI.
    if env::var("XULU_UI_SANDBOX")? == "probe" {
        use std::{io::Write, process::Stdio};
        let call = |role: &str, tool: &str, args: Value| -> Result<Value> {
            let spec = &doc["mcpServers"][role];
            let exe = home.join("forge-mcp");
            assert_eq!(spec["command"], json!(exe));
            let mut child = Command::new(exe)
                .args(list(&spec["args"]).iter().map(s))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            writeln!(
                child.stdin.take().unwrap(),
                "{}",
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":tool,"arguments":args}})
            )?;
            let output = child.wait_with_output()?;
            assert!(output.status.success());
            let reply: Value = serde_json::from_slice(&output.stdout)?;
            Ok(reply["result"].clone())
        };
        let text = |v: Value| -> Result<Value> {
            assert_eq!(v["isError"], false);
            Ok(serde_json::from_str(s(&v["content"][0]["text"]))?)
        };
        for role in [&writer, &reviewer] {
            assert_eq!(
                text(call(role, "books", json!({"checkOnly":true}))?)?,
                json!({"book":1,"indexReadable":true})
            );
        }
        let mut args = json!({"book":1,"chapter":6});
        let epoch = text(call(&writer, "context", args.clone())?)?["epoch"].clone();
        let proposal = json!({"book":1,"chapter":6,"epoch":epoch,"agent":"writer","body":"临时书库的第六章候选稿"});
        assert_eq!(call(&writer, "propose", proposal.clone())?["isError"], true);
        let mut review = json!({"book":1,"chapter":6,"epoch":epoch,"agent":"reviewer","phase":"pre","report":{"summary":"与前文一致","issues":[]}});
        text(call(&reviewer, "review", review.clone())?)?;
        let pid = text(call(&writer, "propose", proposal)?)?["proposal"].clone();
        ui.app.last_poll = Instant::now() - Duration::from_secs(4);
        ui.frame();
        assert!(ui.find(Role::Button, "采纳").unwrap().node.is_disabled());
        args["proposal"] = pid.clone();
        assert_eq!(
            text(call(&reviewer, "context", args)?)?["candidate"],
            "临时书库的第六章候选稿"
        );
        review["phase"] = json!("post");
        review["proposal"] = pid;
        text(call(&reviewer, "review", review)?)?;
        ui.app.last_poll = Instant::now() - Duration::from_secs(4);
        ui.frame();
        assert_eq!(ui.app.session.body, "");
        click(&mut ui, "预览");
        assert_eq!(ui.app.form.preview["body"], "临时书库的第六章候选稿");
        click(&mut ui, "关闭面板");
        click(&mut ui, "采纳");
        assert_eq!(ui.app.session.body, "临时书库的第六章候选稿");
        assert_eq!(ui.app.state["signed"], false);
    }
    let before = fs::read(&manifest)?;
    click(&mut ui, "外部协作");
    assert_eq!(fs::read(&path)?, configured);
    doc["mcpServers"].as_object_mut().unwrap().remove(&writer);
    doc["mcpServers"][&reviewer]["disabled"] = json!(true);
    fs::write(&path, doc.to_string())?;
    click(&mut ui, "重新检测");
    assert!(ui.find(Role::Button, "补齐主笔").is_none());
    assert_eq!(fs::read_to_string(&path)?, doc.to_string());
    doc["mcpServers"][&reviewer]
        .as_object_mut()
        .unwrap()
        .remove("disabled");
    fs::write(&path, doc.to_string())?;
    click(&mut ui, "重新检测");
    click(&mut ui, "补齐主笔");
    assert_eq!(fs::read(&path)?, configured);
    click(&mut ui, "移除双角色配置");
    click(&mut ui, "取消");
    assert_eq!(fs::read(&path)?, configured);
    click(&mut ui, "移除双角色配置");
    click(&mut ui, "确认移除");
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&path)?)?, other);
    assert_eq!(fs::read(&manifest)?, before);
    click(&mut ui, "关闭面板");
    let next = ui
        .app
        .request(json!({"op":"add","title":"新章","outline":"禁止自动复制的细纲"}))?;
    ui.app.receive(next)?;
    let before_bridge = fs::read(&manifest)?;
    assert!(ui.find(Role::Button, "CodeBuddy CN IDE").is_none());
    click(&mut ui, "外部协作");
    click(&mut ui, "单章临时授权");
    assert!(!ui.app.error.is_empty() || ui.find(Role::Button, "启用单章任务服务").is_some());
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&path)?)?, other);
    click(&mut ui, "启用单章任务服务");
    let settings: Value = serde_json::from_slice(&fs::read(&path)?)?;
    for role in ["writer", "reviewer"] {
        assert_eq!(
            settings["mcpServers"][format!("xulu-task-{role}")]["args"],
            json!(["--ide-task", role])
        );
    }
    assert!(
        ui.find(Role::Button, "授权 20 分钟并复制启动指令")
            .is_none()
    );
    click(&mut ui, "预览本次分享");
    let start = ui
        .click(Role::Button, "授权 20 分钟并复制启动指令")
        .clipboard
        .unwrap();
    ui.frame();
    assert!(
        ui.find(Role::Label, "未自动发送 · 等待 MCP 工具领取")
            .is_some()
    );
    assert!(start.contains("task_reviewer_read") && !start.contains("禁止自动复制"));
    ui.frame();
    click(&mut ui, "撤销本次授权");
    click(&mut ui, "返回任务设置");
    click(&mut ui, "移除任务服务");
    click(&mut ui, "确认移除");
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&path)?)?, other);
    assert_eq!(fs::read(&manifest)?, before_bridge);
    click(&mut ui, "关闭面板");
    let mut reply = json!({"book":1,"chapter":7,"epoch":ui.app.state["epoch"],"stage":"pre","report":{"summary":"逐项核对","issues":[]}});
    let after_add = fs::read(&manifest)?;
    click(&mut ui, "外部协作");
    click(&mut ui, "书库访问与权限");
    let check = ui
        .click(Role::Button, "复制 IDE 访问检查指令")
        .clipboard
        .unwrap();
    assert!(check.contains("checkOnly") && !check.contains("禁止自动复制"));
    click(&mut ui, "手动传递");
    let prompt = ui.click(Role::Button, "复制本步指令").clipboard.unwrap();
    assert!(prompt.contains("pre") && !prompt.contains("禁止自动复制"));
    fn paste(ui: &mut Harness<Studio>, v: &Value) {
        ui.click(Role::MultilineTextInput, "粘贴本步返回的 JSON");
        ui.type_text(&v.to_string());
        ui.frame();
    }
    let mut invalid = reply.clone();
    invalid["chapter"] = json!(6);
    paste(&mut ui, &invalid);
    click(&mut ui, "提交预检报告");
    assert!(!ui.app.error.is_empty());
    assert_eq!(fs::read(&manifest)?, after_add);
    click(&mut ui, "清空输入");
    paste(&mut ui, &reply);
    click(&mut ui, "提交预检报告");
    let draft = json!({"book":1,"chapter":7,"epoch":reply["epoch"],"stage":"draft","body":"手动传递的候选"});
    paste(&mut ui, &draft);
    click(&mut ui, "提交候选稿");
    assert_eq!(ui.app.session.body, "");
    let pid = ui.app.state["candidates"][0]["id"].clone();
    assert!(!pid.is_null());
    reply["stage"] = json!("post");
    reply["proposal"] = json!(999999);
    paste(&mut ui, &reply);
    click(&mut ui, "提交复核报告");
    assert!(!ui.app.error.is_empty());
    click(&mut ui, "清空输入");
    reply["proposal"] = pid;
    paste(&mut ui, &reply);
    click(&mut ui, "提交复核报告");
    assert_eq!(ui.app.session.body, "");
    click(&mut ui, "查看候选稿");
    click(&mut ui, "采纳");
    assert_eq!(ui.app.session.body, "手动传递的候选");
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&path)?)?, other);
    if env::var("XULU_UI_SANDBOX")? == "probe" {
        let next = ui
            .app
            .request(json!({"op":"add","title":"接续","outline":"隔离任务细纲"}))?;
        ui.app.receive(next)?;
        assert!(ui.find(Role::Button, "CodeBuddy CN IDE").is_none());
        click(&mut ui, "外部协作");
        click(&mut ui, "单章临时授权");
        click(&mut ui, "启用单章任务服务");
        let config: Value = serde_json::from_slice(&fs::read(&path)?)?;
        let client = |role: &str| -> Result<task_client::Client> {
            let spec = &config["mcpServers"][format!("xulu-task-{role}")];
            let exe = home.join("forge-mcp");
            assert_eq!(spec["command"], json!(exe));
            assert_eq!(spec["args"], json!(["--ide-task", role]));
            task_client::Client::spawn(
                &home,
                &exe,
                &list(&spec["args"]).iter().map(s).collect::<Vec<_>>(),
            )
        };
        let mut reviewer = client("reviewer")?;
        let mut writer = client("writer")?;
        click(&mut ui, "预览本次分享");
        let prompt = ui
            .click(Role::Button, "授权 20 分钟并复制启动指令")
            .clipboard
            .unwrap();
        assert!(!prompt.contains("隔离任务细纲"));
        let code = prompt
            .split_once("task=")
            .unwrap()
            .1
            .split('。')
            .next()
            .unwrap();
        let auth = json!({"task":code});
        for stage in ["pre", "draft", "post"] {
            let (peer, role) = if stage == "draft" {
                (&mut writer, "writer")
            } else {
                (&mut reviewer, "reviewer")
            };
            let ctx = peer.call(&format!("task_{role}_read"), auth.clone())?;
            assert_eq!(ctx["context"]["outline"], "隔离任务细纲");
            assert!(ctx["context"].get("previous").is_none());
            let mut reply = ctx["header"].clone();
            assert_eq!(reply["stage"], stage);
            assert_eq!(reply["chapter"], 8);
            reply["task"] = json!(code);
            if stage == "draft" {
                reply["body"] = json!("仅经手动采纳入稿");
            } else {
                reply["report"] = json!({"summary":"核对完毕","issues":[]});
            }
            peer.call(&format!("task_{role}_submit"), reply)?;
            ui.frame();
            assert_eq!(ui.app.request(json!({"op":"load"}))?["draft"]["body"], "");
        }
        click(&mut ui, "查看候选稿与报告");
        click(&mut ui, "预览");
        assert_eq!(ui.app.form.preview["body"], "仅经手动采纳入稿");
        click(&mut ui, "关闭面板");
        click(&mut ui, "采纳");
        assert_eq!(ui.app.session.body, "仅经手动采纳入稿");
        assert_eq!(ui.app.state["signed"], false);
    }
    // Explicitly pin the simulated CLI. No installed agent, clipboard or IDE
    // participates in this branch, even on developer machines with a login.
    use std::os::unix::fs::PermissionsExt;
    let before_cli = fs::read(&path)?;
    click(&mut ui, "外部协作");
    click(&mut ui, "单章临时授权");
    click(&mut ui, "改用 CodeBuddy CLI · 由叙炉调度");
    assert_eq!(ui.app.panel, Some(Panel::ChapterTask));
    assert!(ui.app.form.chapter_task.task.is_none());
    assert_eq!(fs::read(&path)?, before_cli);
    click(&mut ui, "关闭面板");
    let exe = home.join("codebuddy");
    fs::write(&exe, include_bytes!("../../../tests/support/mock_cli.py"))?;
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
    assert_eq!(local::executable("codebuddy"), Some(exe));
    let next = ui
        .app
        .request(json!({"op":"add","title":"无头测试","outline":"临时细纲"}))?;
    ui.app.receive(next)?;
    for (button, mode) in [("自动创作", "long"), ("按报告修订", "ok")] {
        fs::write(home.join("mode"), mode)?;
        ui.frame();
        click(&mut ui, button);
        click(&mut ui, "预览本次分享");
        if mode == "long" {
            assert!(!home.join("calls").exists());
        }
        let reply = ui.click(Role::Button, "授权 20 分钟并运行 CLI");
        assert!(reply.clipboard.is_none());
        let start = Instant::now();
        let mut saw_live = false;
        loop {
            ui.frame();
            let status = ui.app.form.chapter_task.task.as_ref().unwrap().status();
            if mode == "long"
                && ui
                    .find(Role::Label, "流式正文预览 · 未提交 · 已接收 4 字")
                    .is_some()
            {
                assert!(ui.find(Role::Label, "纸鲸预览").is_some());
                assert!(ui.find(Role::Button, "停止并撤销").is_some());
                assert!(ui.app.session.body.is_empty());
                saw_live = true;
                fs::write(home.join("resume"), "")?;
            }
            if status.done {
                assert_eq!(status.results.len(), 3, "{}", status.message);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(12));
            std::thread::sleep(Duration::from_millis(25));
        }
        if mode == "long" {
            assert!(saw_live);
        }
        ui.frame();
        assert!(ui.find(Role::Label, "纸鲸预览").is_none());
        click(&mut ui, "查看候选稿与报告");
        assert_eq!(ui.app.session.body, "");
        if mode == "long" {
            assert!(ui.find(Role::Button, "采纳").unwrap().node.is_disabled());
        }
    }
    let candidates = list(&ui.app.state["candidates"]);
    assert_eq!(candidates.len(), 2);
    let old = num(&candidates[0]["id"]);
    let new = num(&candidates[1]["id"]);
    assert!(
        ui.find(Role::Button, &format!("采纳 #{old}"))
            .unwrap()
            .node
            .is_disabled()
    );
    click(&mut ui, &format!("预览 #{new}"));
    assert_eq!(ui.app.form.preview["body"], "修订后新稿");
    click(&mut ui, "关闭面板");
    click(&mut ui, &format!("采纳 #{new}"));
    assert_eq!(ui.app.session.body, "修订后新稿");
    assert_eq!(ui.app.state["signed"], false);
    let next = ui
        .app
        .request(json!({"op":"add","title":"自动修订测试","outline":"测试细纲"}))?;
    ui.app.receive(next)?;
    fs::write(home.join("mode"), "once")?;
    ui.frame();
    click(&mut ui, "自动创作");
    ui.click(Role::CheckBox, "复核有硬冲突时自动修订一次");
    ui.frame();
    click(&mut ui, "预览本次分享");
    assert!(
        ui.click(Role::Button, "授权 20 分钟并运行 CLI")
            .clipboard
            .is_none()
    );
    let start = Instant::now();
    loop {
        ui.frame();
        let status = ui.app.form.chapter_task.task.as_ref().unwrap().status();
        if status.done {
            assert_eq!(status.results.len(), 7, "{}", status.message);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(16));
        std::thread::sleep(Duration::from_millis(30));
    }
    ui.frame();
    click(&mut ui, "查看候选稿与报告");
    assert_eq!(ui.app.session.body, "");
    let cs = list(&ui.app.state["candidates"]);
    assert_eq!(cs.len(), 2);
    assert!(blocked(&cs[0]["reviews"]));
    assert!(!blocked(&cs[1]["reviews"]));
    assert_eq!(list(&cs[1]["reviews"]).len(), 1);
    assert_eq!(fs::read(&path)?, before_cli);
    Ok(())
}

#[test]
fn manual_handoff_skips_mcp_query_ignores_stale_results_and_restores_mcp() -> Result<()> {
    let (_dir, mut ui) = editor()?;
    let seq = ui.app.next_mcp_seq;
    // Simulate an in-flight query and cached state from another panel.
    ui.app.panel = Some(Panel::Mcp);
    ui.app.form.mcp_seq = seq + 7;
    ui.app.form.mcp_status = json!({"writer":{"status":"on"}});
    ui.app.form.mcp_results = json!({"op":"connect","results":[]});

    ui.app.manual_fallback()?;
    assert_eq!(ui.app.panel, Some(Panel::Mcp));
    assert_eq!(ui.app.form.ide.page, ide::Page::Manual);
    assert_eq!(
        ui.app.next_mcp_seq, seq,
        "manual handoff must not query MCP"
    );
    assert_eq!(ui.app.form.mcp_seq, 0);
    assert!(!ui.app.busy);
    assert!(ui.app.form.mcp_results.is_null());
    assert!(
        ui.app
            .form
            .mcp_status
            .as_object()
            .is_some_and(|v| v.is_empty())
    );

    assert!(
        ui.app
            .tx
            .send(Event::Mcp {
                seq: seq + 7,
                op: "status",
                reply: json!({"results":[
                    {"role":"writer","ok":true,"reply":{"status":"on"}}
                ]}),
            })
            .is_ok()
    );
    assert!(
        ui.app
            .tx
            .send(Event::Client(Ok(json!({
                "status":"on","path":"stale","name":"stale"
            }))))
            .is_ok()
    );
    ui.frame();
    assert_eq!(ui.app.panel, Some(Panel::Mcp));
    assert_eq!(ui.app.form.ide.page, ide::Page::Manual);
    assert!(
        ui.app
            .form
            .mcp_status
            .as_object()
            .is_some_and(|v| v.is_empty())
    );
    assert!(ui.app.form.status.is_empty());
    assert!(ui.app.error.is_empty());
    assert!(ui.app.notice.is_empty());
    assert!(!ui.app.busy);

    // Switching back to per-book MCP must initialize normally and query status.
    ui.app.show(Panel::Mcp)?;
    assert_eq!(ui.app.form.ide.page, ide::Page::Setup);
    assert_eq!(ui.app.form.mcp_seq, ui.app.next_mcp_seq);
    assert!(ui.app.next_mcp_seq > seq);
    assert_eq!(ui.app.form.mcp_roles, [false, true, true, false, false]);
    assert!(!ui.app.form.client.is_empty());
    assert!(!ui.app.form.ide.active);
    Ok(())
}

#[test]
fn signed_polish_and_stale_sibling() -> Result<()> {
    use forge_studio::mcp::Server;
    let (dir, mut ui) = editor()?;
    {
        let store = forge_studio::store::Store::open(dir.path())?;
        let mut book = store.read(1)?;
        let mut chapter = book.chapters[0].clone();
        chapter.signed = false;
        book.chapters.truncate(2);
        book.chapters.resize(10, chapter);
        store.commit(1, &mut book)?;
    }
    let server = |role| Server { root: dir.path().into(), scope: Some(1), role };
    let writer = server(novel_engine::Role::Writer);
    let reviewer = server(novel_engine::Role::Reviewer);
    let pre = |chapter, epoch| reviewer.call("review", &json!({"book":1,"chapter":chapter,"epoch":epoch,"phase":"pre","agent":"校验","report":{"summary":"通过","issues":[]}}));
    let post = |chapter, proposal| reviewer.call("review", &json!({"book":1,"chapter":chapter,"epoch":1,"phase":"post","proposal":proposal,"agent":"校验","report":{"summary":"通过","issues":[]}}));
    let mut ids = vec![];
    for chapter in 1..=10 {
        pre(chapter, 1)?;
        let result = writer.call("propose", &json!({"book":1,"chapter":chapter,"epoch":1,"agent":"精修","body":format!("精修第{chapter}章")}))?;
        ids.push(num(&result["proposal"]));
    }
    ui.app.select_chapter(1)?;
    let old = ui.app.session.body.clone();
    ui.app.session.proposals = true;
    ui.frame();
    assert_eq!(ui.app.state["signed"], true);
    assert!(ui.find(Role::Button, "采纳").unwrap().node.is_disabled());
    assert!(ui.app.request(json!({"op":"apply","proposal":ids[0]})).unwrap_err().to_string().contains("写后"));
    ui.click(Role::Button, "预览");
    ui.frame();
    assert_eq!(ui.app.form.preview["body"], "精修第1章");
    assert!(ui.find(Role::Button, "只看改动").is_some());
    ui.click(Role::Button, "全文对照");
    ui.frame();
    assert!(ui.find(Role::Label, "当前正文").is_some());
    ui.click(Role::Button, "只看改动");
    ui.frame();
    assert!(ui.find(Role::Label, "当前正文").is_none());
    assert_eq!(ui.app.session.body, old);
    ui.click(Role::Button, "关闭面板");
    post(1, ids[0])?;
    post(2, ids[1])?;
    ui.app.select_chapter(1)?;
    ui.app.session.proposals = true;
    ui.frame();
    ui.click(Role::Button, "采纳");
    assert_eq!(ui.app.session.body, "精修第1章");
    assert_eq!(ui.app.state["signed"], false);
    ui.app.select_chapter(2)?;
    assert_eq!(ui.app.state["signed"], false);
    assert!(ui.app.request(json!({"op":"apply","proposal":ids[1]})).is_err());
    assert!(ui.app.request(json!({"op":"resubmit","proposal":ids[1]})).is_err());
    pre(2, 2)?;
    ui.app.select_chapter(2)?;
    ui.app.session.proposals = true;
    ui.frame();
    ui.click(Role::Button, "重新提交");
    ui.frame();
    let new = num(&ui.app.state["candidates"][0]["id"]);
    assert_ne!(new, ids[1]);
    assert_eq!(ui.app.state["candidates"][0]["reviews"], json!([]));
    assert!(ui.find(Role::Button, "采纳").unwrap().node.is_disabled());
    assert!(!ui.find(Role::Button, "复核").unwrap().node.is_disabled());
    for chapter in 3..=10 {
        ui.app.select_chapter(chapter)?;
        let pid = ids[chapter as usize - 1];
        assert_eq!(ui.app.request(json!({"op":"preview","proposal":pid}))?["body"], format!("精修第{chapter}章"));
        pre(chapter, 2)?;
        ui.app.change(json!({"op":"resubmit","proposal":pid}))?;
        assert_eq!(ui.app.state["candidates"][0]["epoch"], 2);
    }
    ui.app.select_chapter(1)?;
    ui.app.change(json!({"op":"restore","index":0}))?;
    assert_eq!(ui.app.session.body, old);
    Ok(())
}
