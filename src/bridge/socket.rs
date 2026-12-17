use super::*;
use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        net::{UnixListener, UnixStream},
    },
    thread,
};

struct Listener(UnixListener, PathBuf);
impl Drop for Listener {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.1);
    }
}

pub(super) fn listen(home: &Path, task: &Task, run: Arc<Mutex<Run>>) -> Result<()> {
    let folder = home.join(".xulu-tasks");
    if !folder.try_exists()? {
        fs::DirBuilder::new().mode(0o700).create(&folder)?;
    }
    let meta = folder.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.mode() & 0o077 == 0 && meta.uid() == home.metadata()?.uid(),
        "任务目录不是当前用户的私有目录，未启动"
    );
    for role in ["writer", "reviewer"] {
        let path = relay::endpoint(home, task.code(), role)?;
        let listener = Listener(
            UnixListener::bind(&path).context("无法创建本机任务通道")?,
            path,
        );
        listener.0.set_nonblocking(true)?;
        let run = run.clone();
        thread::Builder::new().spawn(move || worker(listener, role, run))?;
    }
    Ok(())
}

fn worker(listener: Listener, role: &str, run: Arc<Mutex<Run>>) {
    while run.lock().unwrap().active() {
        match listener.0.accept() {
            Ok((stream, _)) => {
                let mut authenticated = false;
                if exchange(stream, role, &run, &mut authenticated).is_err() && authenticated {
                    run.lock()
                        .unwrap()
                        .finish("IDE 连接中断，授权已结束。已保存的步骤保留，请重新确认");
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(50)),
            Err(_) => {
                run.lock().unwrap().finish("本机任务通道不可用，请重试");
                break;
            }
        }
    }
}

fn exchange(
    stream: UnixStream,
    role: &str,
    run: &Mutex<Run>,
    authenticated: &mut bool,
) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(150)))?;
    stream.set_write_timeout(Some(Duration::from_secs(4)))?;
    let mut reader = BufReader::new(stream);
    let mut bytes = vec![];
    let opened = Instant::now();
    while run.lock().unwrap().active() {
        ensure!(
            *authenticated || opened.elapsed() < Duration::from_secs(5),
            "等待任务码超时"
        );
        let limit = 4_000_000usize.saturating_sub(bytes.len());
        ensure!(limit > 0, "请求过长");
        match (&mut reader)
            .take(limit as u64)
            .read_until(b'\n', &mut bytes)
        {
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Ok(0) => bail!("已断开"),
            result => {
                result?;
            }
        }
        ensure!(bytes.last() == Some(&b'\n'), "任务请求不完整");
        let msg: Value = serde_json::from_slice(&bytes)?;
        bytes.clear();
        let reply = {
            let mut run = run.lock().unwrap();
            ensure!(msg["args"]["task"] == run.code, "无效授权");
            *authenticated = true;
            match run.handle(
                role,
                msg["read"].as_bool().context("无效任务")?,
                &msg["args"],
            ) {
                Ok(data) => json!({"data":data}),
                Err(err) => {
                    run.update(&err.to_string());
                    json!({"error":err.to_string()})
                }
            }
        };
        writeln!(reader.get_mut(), "{reply}")?;
    }
    Ok(())
}
