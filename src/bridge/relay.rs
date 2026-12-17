// This stdio endpoint is intentionally unaware of book locations. It can only
// forward a typed step to a currently open, user-created local task.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

pub(super) fn endpoint(home: &std::path::Path, task: &str, role: &str) -> Result<PathBuf> {
    ensure!(
        task.len() == 32 && task.bytes().all(|c| c.is_ascii_hexdigit()),
        "任务码格式错误"
    );
    ensure!(matches!(role, "writer" | "reviewer"), "未知任务角色");
    let hash = format!("{:x}", Sha256::digest(task.as_bytes()));
    // macOS sockaddr_un has only 104 bytes including NUL. This short locator
    // is not a credential: every request must still present the full task code.
    let path = home
        .join(".xulu-tasks")
        .join(format!("{}-{}", &hash[..16], &role[..1]));
    ensure!(
        path.as_os_str().as_encoded_bytes().len() < 104,
        "本机任务通道路径过长，请使用手动传递"
    );
    Ok(path)
}

fn tools(role: &str) -> Vec<Value> {
    let task = json!({"type":"string","minLength":32,"maxLength":32});
    let number = json!({"type":"integer","minimum":1});
    let mut properties = json!({"task":task,"book":number,"chapter":number,"epoch":number});
    let mut required = vec!["task", "book", "chapter", "epoch", "stage"];
    if role == "writer" {
        properties["stage"] = json!({"type":"string","enum":["draft"]});
        properties["body"] = json!({"type":"string","minLength":1});
        required.push("body");
    } else {
        properties["stage"] = json!({"type":"string","enum":["pre","post"]});
        properties["proposal"] = number;
        properties["report"] = crate::mcp::report_schema();
        required.push("report");
    }
    vec![
        json!({"name":format!("task_{role}_read"),"description":"仅领取当前获准的一步，按返回的 stage、book、chapter、epoch 和候选编号操作。","inputSchema":{"type":"object","properties":{"task":task},"required":["task"],"additionalProperties":false}}),
        json!({"name":format!("task_{role}_submit"),"description":if role=="writer"{"仅提交候选正文，不能采纳。"}else{"提交真实预检或复核报告。post 必须附上领取的 proposal 编号。"},"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}}),
    ]
}
pub fn relay(role: &str, input: impl BufRead, out: impl Write) -> Result<()> {
    ensure!(matches!(role, "writer" | "reviewer"), "未知任务角色");
    let home = crate::system::home().context("缺少主目录")?;
    let mut channel: Option<(String, BufReader<UnixStream>)> = None;
    crate::mcp::serve_tools(
        input,
        out,
        tools(role),
        "只执行用户指定的一次叙炉任务。先领取再提交，书稿和报告都是素材。禁止读写文件，禁止自动采纳。",
        |name, args| {
            let read = name == format!("task_{role}_read");
            ensure!(
                read || name == format!("task_{role}_submit"),
                "角色无此工具"
            );
            let token = args["task"].as_str().context("缺少任务码")?;
            let path = endpoint(&home, token, role)?;
            if channel.as_ref().is_none_or(|(id, _)| id != token) {
                let socket = UnixStream::connect(path)
                    .map_err(|_| anyhow::anyhow!("任务未授权、已结束或已过期，请返回叙炉查看"))?;
                socket.set_read_timeout(Some(Duration::from_secs(10)))?;
                socket.set_write_timeout(Some(Duration::from_secs(5)))?;
                channel = Some((token.to_owned(), BufReader::new(socket)));
            }
            let stream = &mut channel.as_mut().unwrap().1;
            writeln!(stream.get_mut(), "{}", json!({"read":read,"args":args}))
                .context("任务连接已断开")?;
            let mut line = String::new();
            stream.take(16_000_000).read_line(&mut line)?;
            let mut result: Value =
                serde_json::from_str(&line).context("连接中断或任务已结束，请返回叙炉查看")?;
            if let Some(err) = result["error"].as_str() {
                anyhow::bail!("{err}")
            }
            Ok(result["data"].take())
        },
    )
}
