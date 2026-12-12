#![cfg(feature = "pipeline")]
#[path = "../src/jobs.rs"]
mod jobs;
mod support;
use forge_studio::{
    api::{Profile, Registry},
    desktop,
};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::mpsc,
    time::Duration,
};

#[test]
fn desktop_to_builtin_worker() -> anyhow::Result<()> {
    run_worker(false)
}

#[test]
fn edits_during_inference_do_not_block_or_accept_a_stale_report() -> anyhow::Result<()> {
    run_worker(true)
}

fn run_worker(edit_during_request: bool) -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("library");
    support::seed(&root)?;
    let state = desktop::handle(&root, &json!({"op":"load"}))?;
    desktop::handle(
        &root,
        &json!({"op":"save_material","epoch":state["epoch"],"title":"私人笔记","kind":"参考资料","body":"不发送这一段"}),
    )?;
    let state = desktop::handle(
        &root,
        &json!({"op":"save_material","epoch":state["epoch"],"title":"沈砚","kind":"人物设定","body":"沈砚随身带着铜怀表","shared":true}),
    )?;
    let server = TcpListener::bind("127.0.0.1:0")?;
    let mut draft = Profile::default();
    draft.name = "本地接口".into();
    draft.model = "default".into();
    draft.base = format!("http://{}/v1", server.local_addr()?);
    let registry = Registry {
        path: dir.path().join("profiles.json"),
    };
    let mut profiles = vec![];
    let id = registry.save(&mut profiles, draft, "", false)?;
    let request = json!({"book":state["book"],"chapter":state["chapter"],"epoch":state["epoch"],"task":"check",
        "reviewer":{"cli":id,"model":"override"},"writer":{"cli":"uninstalled","model":""}});
    let mut duplicate = request.clone();
    duplicate["secondary"] = request["reviewer"].clone();
    assert!(jobs::settings(&duplicate, &profiles).is_err());
    let (ready, waiting) = mpsc::channel();
    let (resume, edited) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = server.accept().unwrap();
        let mut input = BufReader::new(&stream);
        let mut bytes = 0;
        for line in input.by_ref().lines() {
            let line = line.unwrap().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(length) = line.strip_prefix("content-length:") {
                bytes = length.trim().parse().unwrap();
            }
            assert!(!line.starts_with("authorization:"));
        }
        let mut body = vec![0; bytes];
        input.read_exact(&mut body).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["model"], "override");
        let policy = value["messages"][0]["content"].as_str().unwrap();
        assert!(policy.contains("创作策划") && policy.contains("调研资料"));
        let prompt = value["messages"][1]["content"].as_str().unwrap();
        assert!(prompt.contains("沈砚随身带着铜怀表"));
        assert!(!prompt.contains("不发送这一段"));
        if edit_during_request {
            ready.send(()).unwrap();
            edited
                .recv_timeout(Duration::from_secs(5))
                .expect("模型推理时书库应保持可写");
        }
        let report = json!({"summary":"已检查时间线","issues":[]});
        let response = json!({"choices":[{"message":{"content":report.to_string()}}]}).to_string();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            response.len(),
            response
        )
        .unwrap();
    });
    let (tx, rx) = mpsc::channel();
    let _cancel = jobs::launch(&root, &request, &profiles, move |v| {
        let _ = tx.send(v);
    })?;
    if edit_during_request {
        waiting.recv_timeout(Duration::from_secs(10))?;
        desktop::handle(
            &root,
            &json!({"op":"save","epoch":state["epoch"],"title":"作者的新版本","body":"现场修改","outline":"细纲"}),
        )?;
        resume.send(())?;
    }
    loop {
        let v = rx.recv_timeout(Duration::from_secs(10))?;
        if v["done"] == true {
            assert_eq!(v["success"], !edit_during_request, "{v}");
            break;
        }
    }
    worker.join().unwrap();
    let result = desktop::handle(&root, &json!({"op":"load"}))?;
    if edit_during_request {
        assert_eq!(result["draft"]["body"], "现场修改");
        assert_eq!(result["post"], json!([]));
        return Ok(());
    }
    assert_eq!(
        result["post"].as_array().unwrap().last().unwrap()["agent"],
        "本地接口 · override"
    );
    let saved = std::fs::read_to_string(root.join(".agents.json"))?;
    assert!(!saved.contains("127.0.0.1"));
    Ok(())
}

#[test]
fn a2a_card_async_review_and_workspace_privacy() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    support::seed(dir.path())?;
    let root = dir.path();
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", server.local_addr()?);
    let registry = Registry {
        path: root.join("agents.json"),
    };
    let mut profiles = vec![];
    let draft: Profile = serde_json::from_value(
        json!({"id":"","name":"审校服务","a2a":true,"model":"","base":url}),
    )?;
    let id = registry.save(&mut profiles, draft, "", false)?;
    let listener = std::thread::spawn(move || {
        for step in 0..3 {
            let (mut stream, _) = server.accept().unwrap();
            let mut reader = BufReader::new(&stream);
            let mut header = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                header.push_str(&line.to_lowercase());
            }
            let len = header
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .map(|v| v.parse().unwrap())
                .unwrap_or(0);
            let mut bytes = vec![0; len];
            reader.read_exact(&mut bytes).unwrap();
            let reply=if step==0{
                assert!(header.starts_with("get /.well-known/agent-card.json "));
                json!({"name":"校验员","skills":[{"name":"复核"}],"supportedInterfaces":[{"url":format!("{url}/rpc"),"protocolBinding":"JSONRPC","protocolVersion":"1.0"}]})
            }else{
                assert!(header.starts_with("post /rpc "));
                assert!(header.contains("a2a-version: 1.0"));
                let req:serde_json::Value=serde_json::from_slice(&bytes).unwrap();
                let result=if step==1{
                    assert_eq!(req["method"],"SendMessage");
                    assert_eq!(req["params"]["message"]["role"],"ROLE_USER");
                    assert!(req["params"]["message"]["parts"][0]["text"].as_str().unwrap().contains("沈砚"));
                    assert!(!req.to_string().contains("workspacePath"));
                    json!({"task":{"id":"review1","status":{"state":"TASK_STATE_WORKING"}}})
                }else{
                    assert_eq!(req["method"],"GetTask");
                    assert_eq!(req["params"]["id"],"review1");
                    json!({"id":"review1","status":{"state":"TASK_STATE_COMPLETED"},"artifacts":[{"parts":[{"data":{"summary":"远程复核通过","issues":[]}}]}]})
                };
                json!({"jsonrpc":"2.0","id":req["id"],"result":result})
            }.to_string();
            write!(stream,"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",reply.len(),reply).unwrap();
        }
    });
    let (tx, rx) = mpsc::channel();
    let a = json!({"book":1,"chapter":5,"epoch":1,"task":"check","reviewer":{"cli":id,"model":""},"writer":{"cli":"","model":""}});
    let _cancel = jobs::launch(root, &a, &profiles, move |v| {
        if v["done"] == true {
            tx.send(v).unwrap();
        }
    })?;
    let msg = rx.recv_timeout(Duration::from_secs(12))?;
    assert_eq!(msg["success"], true, "{msg}");
    listener.join().unwrap();
    assert!(
        desktop::handle(root, &json!({"op":"load","book":1,"chapter":5}))?["post"]
            .to_string()
            .contains("远程复核通过")
    );
    Ok(())
}

fn run_flow(
    root: &std::path::Path,
    a: &serde_json::Value,
    profiles: &[Profile],
) -> anyhow::Result<serde_json::Value> {
    let (tx, rx) = mpsc::channel();
    let _cancel = jobs::launch(root, a, profiles, move |v| {
        if v["done"] == true {
            tx.send(v).unwrap();
        }
    })?;
    Ok(rx.recv_timeout(Duration::from_secs(12))?)
}

#[test]
fn flow_pauses_retries_only_the_failed_step_and_never_replaces_manuscript() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    support::seed(root)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let mut profiles = vec![];
    let mut draft = Profile::default();
    draft.name = "写作".into();
    draft.model = "test".into();
    draft.base = format!("http://{}", listener.local_addr()?);
    let id = Registry {
        path: root.join("agents.json"),
    }
    .save(&mut profiles, draft, "", false)?;
    let mut a = json!({"task":"flow","book":1,"chapter":5,"epoch":1,
        "flow":{"research":true,"planning":true,"write":true,"pause":true,"goal":"修钟细节"}});
    for role in ["researcher", "planner", "writer", "reviewer"] {
        a[role] = json!({"cli":id,"model":""});
    }
    let server = std::thread::spawn(move || {
        let review = r#"{"summary":"通过","issues":[]}"#;
        for (idx, text) in ["调研成果", "策划成果", review, "", "候选正文", review]
            .into_iter()
            .enumerate()
        {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&stream);
            let mut len = 0;
            for line in reader.by_ref().lines() {
                let line = line.unwrap().to_lowercase();
                if line.is_empty() {
                    break;
                }
                if let Some(v) = line.strip_prefix("content-length: ") {
                    len = v.parse().unwrap();
                }
            }
            let mut bytes = vec![0; len];
            reader.read_exact(&mut bytes).unwrap();
            let req: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let data = req["messages"][1]["content"].as_str().unwrap();
            assert!(data.contains("修钟细节"));
            if idx > 0 {
                assert!(data.contains("调研成果"));
            }
            if idx > 1 {
                assert!(data.contains("策划成果"));
            }
            if idx == 5 {
                assert!(data.contains("候选正文"));
            }
            let body = json!({"choices":[{"message":{"content":text}}]}).to_string();
            write!(stream,"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",body.len(),body).unwrap();
        }
    });
    let paused = run_flow(root, &a, &profiles)?;
    assert_eq!(paused["success"], true, "{paused}");
    assert_eq!(paused["status"], "paused");
    a["resume"] = paused["run"].clone();
    // An unavailable upstream agent must not block a downstream retry.
    a["planner"]["cli"] = json!("api:removed");
    let failed = run_flow(root, &a, &profiles)?;
    assert_eq!(failed["success"], false);
    a["resume"] = failed["run"].clone();
    let done = run_flow(root, &a, &profiles)?;
    assert_eq!(done["success"], true, "{done}");
    server.join().unwrap();
    let loaded = desktop::handle(root, &json!({"op":"load","chapter":5}))?;
    assert_ne!(loaded["draft"]["body"], "候选正文");
    assert_eq!(loaded["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(loaded["materials"], json!([]));
    desktop::handle(
        root,
        &json!({"op":"save","chapter":5,"epoch":1,"title":"改稿","outline":"另一版","body":"新版"}),
    )?;
    a["epoch"] = json!(2);
    assert!(jobs::launch(root, &a, &profiles, |_| {}).is_err());
    Ok(())
}

fn exchange(server: &TcpListener, reply: serde_json::Value) -> (String, serde_json::Value) {
    let (mut stream, _) = server.accept().unwrap();
    let mut input = BufReader::new(&stream);
    let mut line = String::new();
    input.read_line(&mut line).unwrap();
    let mut size = 0;
    for header in input.by_ref().lines() {
        let h = header.unwrap().to_ascii_lowercase();
        if h.is_empty() {
            break;
        }
        if let Some(n) = h.strip_prefix("content-length: ") {
            size = n.parse().unwrap();
        }
    }
    let mut data = vec![0; size];
    input.read_exact(&mut data).unwrap();
    let body = reply.to_string();
    write!(stream,"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",body.len(),body).unwrap();
    (line, serde_json::from_slice(&data).unwrap_or_default())
}

#[test]
fn remote_stop_sends_cancel_to_same_origin_and_does_not_write_a_review() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    support::seed(root)?;
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", server.local_addr()?);
    let mut profiles = vec![];
    let draft: Profile = serde_json::from_value(
        json!({"id":"","name":"异步校验","a2a":true,"model":"","base":url}),
    )?;
    let id = Registry {
        path: root.join("agents.json"),
    }
    .save(&mut profiles, draft, "", false)?;
    let (tx, rx) = mpsc::channel();
    let a = json!({"task":"check","book":1,"chapter":5,"epoch":1,"reviewer":{"cli":id,"model":""},"writer":{"cli":"","model":""}});
    let cancel = jobs::launch(root, &a, &profiles, move |v| {
        tx.send(v).unwrap();
    })?;
    let remote = std::thread::spawn(move || {
        exchange(
            &server,
            json!({"name":"远端","supportedInterfaces":[{"url":format!("{url}/agent"),"protocolBinding":"HTTP+JSON","protocolVersion":"1.0"}]}),
        );
        let (line, _) = exchange(
            &server,
            json!({"task":{"id":"r9","status":{"state":"TASK_STATE_WORKING"}}}),
        );
        assert!(line.starts_with("POST /agent/message:send "));
        let (line, _) = exchange(
            &server,
            json!({"id":"r9","status":{"state":"TASK_STATE_CANCELED"}}),
        );
        assert!(line.starts_with("POST /agent/tasks/r9:cancel "));
    });
    loop {
        let m = rx.recv_timeout(Duration::from_secs(8))?;
        if m["line"].as_str().unwrap().contains("执行中") {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if m["done"] == true {
            assert_eq!(m["success"], false);
            assert!(m["line"].as_str().unwrap().contains("取消"), "{m}");
            break;
        }
    }
    remote.join().unwrap();
    assert!(
        !desktop::handle(root, &json!({"op":"load","chapter":5}))?["post"]
            .to_string()
            .contains("异步校验")
    );
    Ok(())
}

#[test]
fn director_cannot_inject_a_new_remote_and_revisions_are_reviewed() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    support::seed(root)?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", listener.local_addr()?);
    let mut profiles = vec![];
    let draft: Profile =
        serde_json::from_value(json!({"id":"","name":"内置","model":"fast","base":url}))?;
    let id = Registry {
        path: root.join("agents.json"),
    }
    .save(&mut profiles, draft, "", false)?;
    let role = json!({"cli":id,"model":""});
    let mut a = json!({"task":"flow","book":1,"chapter":5,"epoch":1,"flow":{"advise":true},"director":role,"writer":role,"reviewer":role});
    let server = std::thread::spawn(move || {
        let ok = r#"{"summary":"通过","issues":[]}"#;
        let bad = r#"{"summary":"冲突","issues":[{"reason":"地点","level":"block","evidence":"第五章","suggestion":"改回港口","quote":"山上"}]}"#;
        let plan = r#"{"research":true,"planning":false,"reverse":false,"revise":true,"reason":"缺少细节","assign":{"researcher":"https://untrusted.invalid"}}"#;
        for answer in [plan, ok, "山上初稿", bad, "港口修订稿", ok] {
            let (_, data) = exchange(
                &listener,
                json!({"choices":[{"message":{"content":answer}}]}),
            );
            if answer == "港口修订稿" {
                assert!(data.to_string().contains("改回港口"));
            }
        }
    });
    assert_eq!(run_flow(root, &a, &profiles)?["success"], false);
    a["flow"] = json!({"write":true,"revise":true});
    let result = run_flow(root, &a, &profiles)?;
    assert_eq!(result["status"], "done", "{result}");
    server.join().unwrap();
    let loaded = desktop::handle(root, &json!({"op":"load","chapter":5}))?;
    assert_eq!(loaded["candidates"].as_array().unwrap().len(), 2);
    assert_ne!(loaded["draft"]["body"], "港口修订稿");
    Ok(())
}

#[test]
fn parallel_retry_reuses_completed_review_but_does_not_publish_half_a_verdict() -> anyhow::Result<()>
{
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    support::seed(root)?;
    let mut profiles = vec![];
    let registry = Registry {
        path: root.join("agents.json"),
    };
    let mut a =
        json!({"task":"flow","book":1,"chapter":5,"epoch":1,"flow":{"write":true,"parallel":true}});
    let mut workers = vec![];
    for (role, answers) in [
        ("reviewer", vec!["一审", "一审复核"]),
        ("secondary", vec!["", "二审", "二审复核"]),
        ("writer", vec!["正文草案"]),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let draft: Profile =
            serde_json::from_value(json!({"id":"","name":role,"model":"test","base":url}))?;
        let id = registry.save(&mut profiles, draft, "", false)?;
        a[role] = json!({"cli":id,"model":""});
        workers.push(std::thread::spawn(move || {
            for text in answers {
                let value = if role == "writer" || text.is_empty() {
                    text.to_string()
                } else {
                    json!({"summary":text,"issues":[]}).to_string()
                };
                exchange(
                    &listener,
                    json!({"choices":[{"message":{"content":value}}]}),
                );
            }
        }));
    }
    let fail = run_flow(root, &a, &profiles)?;
    assert_eq!(fail["success"], false);
    let load = || desktop::handle(root, &json!({"op":"load","chapter":5}));
    assert!(!load()?["pre"].to_string().contains("一审"));
    a["resume"] = fail["run"].clone();
    let done = run_flow(root, &a, &profiles)?;
    assert_eq!(done["status"], "done", "{done}");
    for worker in workers {
        worker.join().unwrap();
    }
    let state = load()?;
    assert!(state["pre"].to_string().contains("一审"));
    assert!(state["candidates"].to_string().contains("一审复核"));
    Ok(())
}

#[test]
fn discovery_rejects_an_agent_card_pointing_to_a_different_origin() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    support::seed(root)?;
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", server.local_addr()?);
    let mut profiles = vec![];
    let draft: Profile = serde_json::from_value(
        json!({"id":"","name":"跨域测试","a2a":true,"model":"","base":url}),
    )?;
    let id = Registry {
        path: root.join("agents.json"),
    }
    .save(&mut profiles, draft, "", false)?;
    let remote = std::thread::spawn(move || {
        exchange(
            &server,
            json!({"supportedInterfaces":[{"url":"http://127.0.0.1:1/rpc","protocolBinding":"JSONRPC","protocolVersion":"1.0"}]}),
        )
    });
    let a = json!({"task":"discover","book":1,"chapter":5,"epoch":1,"reviewer":{"cli":id,"model":""},"writer":{"cli":"","model":""}});
    let result = run_flow(root, &a, &profiles)?;
    assert_eq!(result["success"], false);
    assert!(
        result["line"].as_str().unwrap().contains("同源"),
        "{result}"
    );
    assert!(
        remote
            .join()
            .unwrap()
            .0
            .starts_with("GET /.well-known/agent-card.json ")
    );
    Ok(())
}
