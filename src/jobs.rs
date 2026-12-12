use anyhow::{Context, Result, ensure};
use forge_studio::{
    api::{Profile, Routes, valid_model},
    flow::{Plan, ROLES, Run, Team},
    local::{executable, validate},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
pub type Cancel = Arc<AtomicBool>;

fn roles(a: &Value) -> Vec<&'static str> {
    ["reviewer", "secondary", "writer"]
        .into_iter()
        .filter(|role| *role != "secondary" || !a["secondary"].is_null())
        .collect()
}
fn profile<'a>(profiles: &'a [Profile], id: &str) -> Result<&'a Profile> {
    profiles
        .iter()
        .find(|p| p.id == id)
        .context("所选 API 已移除，请重新选择")
}
pub fn settings(a: &Value, profiles: &[Profile]) -> Result<Value> {
    settings_for(a, profiles, &roles(a))
}
fn settings_for(a: &Value, profiles: &[Profile], roles: &[&str]) -> Result<Value> {
    let mut saved = json!({});
    let mut primary = None;
    for &role in roles {
        let cli = a[role]["cli"].as_str().context("缺少客户端")?;
        let model = a[role]["model"].as_str().context("缺少模型")?;
        saved[role] = json!({"cli":cli,"model":model});
        if role == "writer" && a["task"] != "flow" && a["task"] != "generate" && a["task"] != "save"
        {
            continue;
        }
        let effective = if cli.starts_with("api:") {
            let p = profile(profiles, cli)?;
            let id = p.effective_model(model);
            if !p.a2a {
                valid_model(id)?;
            } else {
                ensure!(model.is_empty(), "A2A 服务使用远端模型，请清空模型 ID");
            }
            id
        } else {
            ensure!(
                a["task"] == "save" || executable(cli).is_some(),
                "客户端不可用，请重新选择"
            );
            validate(cli, model)?;
            model
        };
        if role == "reviewer" {
            primary = Some((cli, effective));
        }
        if role == "secondary" {
            ensure!(
                Some((cli, effective)) != primary,
                "请为并行校验选择另一套配置或不同模型"
            );
        }
    }
    Ok(saved)
}

pub fn launch(
    root: &Path,
    a: &Value,
    profiles: &[Profile],
    proxy: impl Fn(Value) + Send + Clone + 'static,
) -> Result<Cancel> {
    let task = a["task"].as_str().context("未选择任务")?;
    ensure!(
        matches!(
            task,
            "generate" | "check" | "pre" | "retry" | "probe" | "discover" | "flow"
        ),
        "未知任务"
    );
    let id = a["book"].as_u64().context("缺少作品")?;
    let n = a["chapter"].as_u64().context("缺少章节")?;
    let s = Store::open(root)?;
    let b = s.read(id)?;
    b.chapter(n as usize)?;
    b.expect(a["epoch"].as_u64().context("缺少版本")?)?;
    let run = if task == "flow" {
        let plan: Plan = serde_json::from_value(a["flow"].clone())?;
        let mut team = Team::new();
        for (role, _) in ROLES {
            if !a[role].is_null() {
                team.insert(role.into(), serde_json::from_value(a[role].clone())?);
            }
        }
        let mut run = Run::start(id, n as usize, b.epoch, plan, team)?;
        if let Some(prior) = a["resume"].as_str() {
            run.resume(s.task(id, prior)?)?;
        }
        Some(run)
    } else {
        None
    };
    let active = run
        .as_ref()
        .map_or_else(|| roles(a), |r| r.plan.roles(r.outputs.len()));
    let external = !matches!(task, "probe" | "discover")
        && active.iter().any(|&role| {
            (role != "writer" || matches!(task, "generate" | "flow"))
                && a[role]["cli"]
                    .as_str()
                    .is_some_and(|v| !v.starts_with("api:"))
        });
    let workspace = if external {
        let path = s.agent_workspace(id)?;
        if let Some(expected) = a.get("workspacePath") {
            ensure!(
                expected == &json!(path),
                "工作区已变化，请重新打开 Agent 面板"
            );
        }
        Some(path)
    } else {
        None
    };
    let worker = forge_studio::system::sibling("forge-pipeline")?;
    #[cfg(test)]
    let worker = option_env!("CARGO_BIN_EXE_forge-pipeline")
        .map(std::path::PathBuf::from)
        .unwrap_or(worker);
    let mut cmd = forge_studio::system::background(worker);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.args([&id.to_string(), &n.to_string(), task])
        .env("FORGE_HOME", &s.root)
        .env("FORGE_EXPECT_EPOCH", b.epoch.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    cmd.env_remove("FORGE_EXPECT_WORKSPACE");
    if let Some(path) = &workspace {
        cmd.env("FORGE_EXPECT_WORKSPACE", path);
    }
    if task == "retry" {
        cmd.arg(
            a["proposal"]
                .as_u64()
                .context("缺少候选稿编号")?
                .to_string(),
        );
    }
    drop(s);
    let saved = if run.is_some() {
        settings_for(a, profiles, &active)?
    } else {
        settings(a, profiles)?
    };
    let mut routes = Routes::new();
    // Never inherit credentials or a stray second reviewer from a parent shell.
    cmd.env_remove("FORGE_API_PIPE")
        .env_remove("FORGE_FLOW_PIPE")
        .env_remove("FORGE_PARALLEL");
    for role in [
        "WRITER",
        "REVIEWER",
        "SECONDARY",
        "RESEARCHER",
        "PLANNER",
        "DIRECTOR",
    ] {
        for field in ["CLI", "MODEL", "BASE", "KEY"] {
            cmd.env_remove(format!("FORGE_{role}_{field}"));
        }
    }
    for role in active {
        if role == "writer" && !matches!(task, "generate" | "flow") {
            continue;
        }
        let cli = saved[role]["cli"].as_str().unwrap();
        let model = saved[role]["model"].as_str().unwrap();
        let key = role.to_uppercase();
        if role == "secondary" {
            cmd.env("FORGE_PARALLEL", "1");
        }
        if cli.starts_with("api:") {
            routes.insert(key, profile(profiles, cli)?.resolve(model)?);
        } else {
            cmd.env(format!("FORGE_{key}_CLI"), cli)
                .env(format!("FORGE_{key}_MODEL"), model);
        }
    }
    if run.is_some() {
        cmd.env("FORGE_FLOW_PIPE", "1").stdin(Stdio::piped());
    } else if !routes.is_empty() {
        cmd.env("FORGE_API_PIPE", "1").stdin(Stdio::piped());
    }
    // Recheck after a possible Keychain prompt, without holding the book lock during it.
    if !matches!(task, "probe" | "discover") {
        let store = Store::open(root)?;
        store.read(id)?.expect(b.epoch)?;
        if let Some(r) = &run {
            if !r.plan.advise && r.outputs.is_empty() {
                store.save_workflow(id, &r.plan, &r.team)?;
            }
        } else {
            forge_studio::local::save_options(&store.root, &saved)?;
        }
    }
    let label = if task == "probe" {
        "校验员测试".to_string()
    } else {
        format!("《{}》第 {n} 章", b.name)
    };
    let stop_dir = tempfile::tempdir()?;
    let remote = routes.values().any(|r| r.a2a);
    cmd.env("FORGE_STOP_FILE", stop_dir.path().join("stop"));
    let mut child = cmd.spawn().context("请构建并安装 forge-pipeline")?;
    #[cfg(windows)]
    let job = {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::JobObjects::*;
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() || unsafe { AssignProcessToJobObject(raw, child.as_raw_handle()) } == 0 {
            let e = std::io::Error::last_os_error();
            if !raw.is_null() {
                unsafe { drop(OwnedHandle::from_raw_handle(raw)) };
            }
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.into());
        }
        unsafe { OwnedHandle::from_raw_handle(raw) }
    };
    if let Some(mut input) = child.stdin.take()
        && let Err(error) = (if let Some(run) = &run {
            serde_json::to_writer(&mut input, &(&routes, run))
        } else {
            serde_json::to_writer(&mut input, &routes)
        })
        .and_then(|_| input.flush().map_err(serde_json::Error::io))
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error).context("无法将配置传给写作进程");
    }
    let stderr = child.stderr.take().unwrap();
    let cancelled = Cancel::default();
    let flag = cancelled.clone();
    let updates = proxy.clone();
    let reader = thread::spawn(move || {
        let mut last = String::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.is_empty() {
                continue;
            }
            last = line.chars().take(250).collect();
            updates(json!({"line":last,"label":label}));
        }
        last
    });
    let root = root.to_owned();
    let task = task.to_owned();
    thread::spawn(move || {
        let start = Instant::now();
        let mut success = false;
        let mut stopping = None;
        let message = loop {
            if flag.load(Ordering::Relaxed) || start.elapsed() > Duration::from_secs(900) {
                if remote {
                    let since = stopping.get_or_insert_with(|| {
                        let _ = std::fs::write(stop_dir.path().join("stop"), b"");
                        Instant::now()
                    });
                    if since.elapsed() < Duration::from_secs(4)
                        && child.try_wait().ok().flatten().is_none()
                    {
                        thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    if child.try_wait().ok().flatten().is_some() {
                        break None;
                    }
                }
                // The worker owns this process group, including CLI descendants.
                #[cfg(windows)]
                {
                    use std::os::windows::io::AsRawHandle;
                    if unsafe {
                        windows_sys::Win32::System::JobObjects::TerminateJobObject(
                            job.as_raw_handle(),
                            1,
                        )
                    } == 0
                    {
                        let _ = child.kill();
                    }
                }
                #[cfg(unix)]
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.wait();
                break Some(
                    if remote {
                        "已停止或超时，远端取消未确认"
                    } else {
                        "已停止或超时"
                    }
                    .to_owned(),
                );
            }
            match child.try_wait() {
                Ok(Some(status)) => {
                    success = status.success();
                    break success.then(|| {
                        if task == "probe" {
                            "校验员已连接，示例报告格式有效。".to_owned()
                        } else {
                            "任务完成，请查看校验报告或候选稿".to_owned()
                        }
                    });
                }
                Err(e) => break Some(e.to_string()),
                _ => thread::sleep(Duration::from_millis(120)),
            }
        };
        let last = reader.join().unwrap_or_default();
        let message = if task == "discover" { None } else { message };
        if let Some(mut run) = run {
            if let Ok(store) = Store::open(&root) {
                if let Ok(r) = store.task(id, &run.id) {
                    run = r;
                }
                if run.status == "running" {
                    run.status = if flag.load(Ordering::Relaxed) {
                        "stopped"
                    } else {
                        "failed"
                    }
                    .into();
                    run.note = message.unwrap_or(last);
                    if let Err(e) = store.checkpoint(&run) {
                        run.note = format!("任务记录保存失败 · {e}");
                    }
                }
            }
            proxy(
                json!({"done":true,"success":success,"line":run.note,"status":run.status,"run":run.id,"book":id,"task":"flow"}),
            );
            return;
        }
        proxy(json!({"done":true,"success":success,"line":message.unwrap_or(last),"task":task}));
    });
    Ok(cancelled)
}
