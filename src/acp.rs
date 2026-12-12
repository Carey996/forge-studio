// WorkBuddy's ACP stdio transport. Each invocation owns a fresh, text-only session.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
};
pub(crate) fn ask(cmd: &mut Command, cwd: &Path, model: &str, prompt: &str) -> Result<String> {
    cmd.args([
        "--acp",
        "--tools",
        "",
        "--strict-mcp-config",
        "--no-session-persistence",
        "--permission-mode",
        "dontAsk",
    ])
    .stderr(Stdio::null());
    if !model.is_empty() {
        cmd.args(["--model", model]);
    }
    let mut child = cmd.spawn()?;
    let result = (|| {
        let mut input = child.stdin.take().context("无法启动 ACP 输入流")?;
        let mut reader = BufReader::new(
            child
                .stdout
                .take()
                .context("无法启动 ACP 输出流")?
                .take(8_000_000),
        );
        let mut send = |v: Value| -> Result<()> {
            writeln!(input, "{v}")?;
            input.flush()?;
            Ok(())
        };
        let mut turn = 1;
        let mut session = String::new();
        let mut text = String::new();
        send(
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}),
        )?;
        for line in (&mut reader).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let msg: Value = serde_json::from_str(&line).context("ACP 返回了无效的 JSON 消息")?;
            if let Some(method) = msg["method"].as_str() {
                if !msg["id"].is_null() {
                    let id = &msg["id"];
                    if method == "session/request_permission" {
                        send(
                            json!({"jsonrpc":"2.0","id":id,"result":{"outcome":{"outcome":"cancelled"}}}),
                        )?;
                    } else {
                        send(
                            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Not supported"}}),
                        )?;
                    }
                } else if method == "session/update"
                    && turn == 3
                    && msg["params"]["sessionId"] == session
                {
                    let update = &msg["params"]["update"];
                    if update["sessionUpdate"] == "agent_message_chunk"
                        && update["content"]["type"] == "text"
                    {
                        text.push_str(update["content"]["text"].as_str().context("ACP 文本无效")?);
                    }
                }
                continue;
            }
            ensure!(
                msg["id"] == turn && msg["error"].is_null(),
                "ACP 调用失败，请检查 WorkBuddy 登录状态与版本"
            );
            let result = &msg["result"];
            match turn {
                1 => {
                    ensure!(result["protocolVersion"] == 1, "ACP 协议不匹配");
                    send(
                        json!({"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":cwd,"mcpServers":[]}}),
                    )?;
                }
                2 => {
                    session = result["sessionId"]
                        .as_str()
                        .filter(|v| !v.is_empty())
                        .context("缺少 ACP 会话")?
                        .to_owned();
                    send(
                        json!({"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":session,"prompt":[{"type":"text","text":prompt}]}}),
                    )?;
                }
                _ => {
                    ensure!(
                        result["stopReason"] == "end_turn" && !text.trim().is_empty(),
                        "ACP 没有完整返回文本"
                    );
                    return Ok(text);
                }
            }
            turn += 1;
        }
        bail!("ACP 会话中断或输出过长")
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}
