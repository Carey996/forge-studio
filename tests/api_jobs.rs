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
