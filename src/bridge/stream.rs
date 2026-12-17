// CodeBuddy print-mode NDJSON. Only the terminal record goes to Runner::parse.
// The preview is disposable and never participates in the submission protocol.
use super::*;
use serde::Deserialize;
use std::{
    collections::{HashSet, VecDeque},
    io::{BufRead, BufReader, Read},
};

#[derive(Debug)]
pub(super) struct MissingResult;
impl std::fmt::Display for MissingResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CLI 输出中断，缺少完整最终结果，未提交本步")
    }
}
impl std::error::Error for MissingResult {}

const MAX_FRAME: u64 = 16_000_000;
const MAX_IDS: usize = 120_000;
const TAIL: usize = 480;

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    subtype: Option<&'a str>,
    uuid: Option<&'a str>,
    #[serde(borrow)]
    event: Option<&'a serde_json::value::RawValue>,
}
#[derive(Deserialize)]
struct Event<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    #[serde(borrow)]
    delta: Option<&'a serde_json::value::RawValue>,
}
#[derive(Deserialize)]
struct Delta<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    text: Option<String>,
}

pub(super) fn read(
    pipe: impl Read,
    draft: bool,
    mut publish: impl FnMut(&str, Option<LiveDraft>),
) -> Result<Vec<u8>> {
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::new();
    let mut terminal = None;
    let mut started = false;
    let mut seen = HashSet::new();
    let mut preview = Body::default();
    let mut number = 0usize;
    loop {
        line.clear();
        if reader
            .by_ref()
            .take(MAX_FRAME + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            break;
        }
        ensure!(
            line.len() as u64 <= MAX_FRAME,
            "CLI 单条事件过长，未提交本步"
        );
        number += 1;
        let raw = std::str::from_utf8(&line)
            .map_err(|e| {
                let reason=if e.error_len().is_none(){"UTF-8 字符截断"}else{"无效 UTF-8 字节"};
                anyhow::anyhow!("CLI 第 {number} 行第 {} 字节出现{reason}，未提交本步。请检查客户端输出或改用仅接收最终结果",e.valid_up_to()+1)
            })?
            .trim_start_matches('\u{feff}')
            .trim();
        if raw.is_empty() {
            continue;
        }
        ensure!(terminal.is_none(), "CLI 最终结果后仍有输出，未提交本步");
        if !started && (raw.starts_with("Warning:") || raw.starts_with("Note:")) {
            continue;
        }
        // Some wrappers still return the original pretty-printed JSON array.
        if !started && (raw.starts_with('[') || raw == "{") {
            reader
                .take(MAX_FRAME + 1 - line.len() as u64)
                .read_to_end(&mut line)?;
            ensure!(line.len() as u64 <= MAX_FRAME, "CLI 输出过长，未提交本步");
            return Ok(line);
        }
        started = true;
        let frame: Envelope =
            serde_json::from_str(raw).context("CLI 事件不完整或格式错误，未提交本步")?;
        let mut live = None;
        let next = match frame.kind {
            "result" => {
                terminal = Some(std::mem::take(&mut line));
                "已收到最终结果，等待进程退出"
            }
            "error" => bail!("CLI 返回错误，未提交本步"),
            "system" if frame.subtype == Some("init") => "已初始化",
            "system" if frame.subtype == Some("status") => "已收到客户端状态",
            "assistant" => "已收到模型消息，等待最终结果",
            "stream_event" => {
                let event: Event = serde_json::from_str(frame.event.context("缺少流事件")?.get())
                    .context("流事件格式错误")?;
                match event.kind {
                    "message_start" => {
                        preview = Body::default();
                        live = draft.then(LiveDraft::default);
                        "模型开始响应"
                    }
                    "message_stop" => "模型响应结束，等待最终结果",
                    "content_block_delta" => {
                        let delta: Delta =
                            serde_json::from_str(event.delta.context("缺少增量")?.get())
                                .context("增量格式错误")?;
                        match delta.kind {
                            "thinking_delta" => "模型处理中",
                            "text_delta" if draft => {
                                if let Some(id) = frame.uuid.filter(|s| !s.is_empty()) {
                                    ensure!(
                                        id.len() <= 128 && seen.len() < MAX_IDS,
                                        "CLI 增量标识超限，未提交本步"
                                    );
                                    if !seen.insert(id.to_owned()) {
                                        continue;
                                    }
                                }
                                let text = delta.text.context("缺少文本增量")?;
                                if preview.push(&text) {
                                    live = Some(preview.snapshot());
                                    "正在生成正文"
                                } else if preview.count > 0 {
                                    continue;
                                } else {
                                    "正在接收候选结果"
                                }
                            }
                            "text_delta" => "正在接收校验报告",
                            _ => continue,
                        }
                    }
                    _ => continue,
                }
            }
            _ => continue,
        };
        publish(next, live);
    }
    // Empty is never success. Let the caller classify authentication/network
    // diagnostics when the process exits without a terminal event.
    if started && terminal.is_none() {
        return Err(MissingResult.into());
    }
    Ok(terminal.unwrap_or_default())
}

// Recognise only the top-level JSON body string. Validate its short prefix with
// serde, then decode one escaped character at a time across arbitrary deltas.
#[derive(Default)]
struct Body {
    prefix: String,
    inside: bool,
    done: bool,
    escape: String,
    tail: VecDeque<char>,
    count: usize,
}
impl Body {
    fn snapshot(&self) -> LiveDraft {
        LiveDraft {
            chars: self.count,
            tail: self.tail.iter().collect(),
        }
    }
    fn push(&mut self, text: &str) -> bool {
        let before = self.count;
        for c in text.chars() {
            if self.done {
                break;
            }
            if !self.inside {
                if self.prefix.len() >= 4096 {
                    self.done = true;
                    break;
                }
                self.prefix.push(c);
                if c == '"'
                    && self.prefix[..self.prefix.len() - 1]
                        .trim_end()
                        .ends_with(':')
                {
                    let p = self.prefix.trim_start();
                    let p = p.strip_prefix("```json").unwrap_or(p);
                    if let Ok(v) = serde_json::from_str::<Value>(&format!("{p}\"}}"))
                        && v["body"] == ""
                    {
                        self.inside = true;
                        self.prefix.clear();
                    }
                }
                continue;
            }
            let ch = if !self.escape.is_empty() {
                self.escape.push(c);
                if self.escape.starts_with("\\u") && self.escape.len() < 6 {
                    continue;
                }
                if self.escape.len() == 6
                    && self
                        .escape
                        .get(2..)
                        .and_then(|s| u16::from_str_radix(s, 16).ok())
                        .is_some_and(|n| (0xd800..=0xdbff).contains(&n))
                {
                    continue;
                }
                if self.escape.len() > 6 && self.escape.len() < 12 {
                    continue;
                }
                let Ok(ch) = serde_json::from_str::<char>(&format!("\"{}\"", self.escape)) else {
                    self.done = true;
                    break;
                };
                self.escape.clear();
                ch
            } else if c == '\\' {
                self.escape.push(c);
                continue;
            } else if c == '"' || c < ' ' {
                self.done = true;
                break;
            } else {
                c
            };
            self.count += 1;
            if self.tail.len() == TAIL {
                self.tail.pop_front();
            }
            self.tail.push_back(ch);
        }
        self.count != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FINAL: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"ok"}"#;
    struct Bytewise<'a>(&'a [u8]);
    impl Read for Bytewise<'_> {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(&mut b[..1])
        }
    }
    #[test]
    fn split_utf8_escapes_and_duplicate_events() -> Result<()> {
        let raw = r#"```json
{"header":{"body":"不可展示","stage":"draft"},"body":"鲸\n\u96e8\ud83d\udc33\"\\声声"}
```"#;
        let mut input = String::from("Note: startup\n");
        for (i, c) in raw.chars().enumerate() {
            let frame=json!({"type":"stream_event","uuid":i.to_string(),"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":c.to_string()}}}).to_string();
            for _ in 0..2 {
                input.push_str(&frame);
                input.push_str("\r\n");
            }
        }
        input.push_str(FINAL);
        let mut tail = LiveDraft::default();
        let out = read(Bytewise(input.as_bytes()), true, |_, v| {
            if let Some(v) = v {
                tail = v;
            }
        })?;
        assert_eq!(tail.tail, "鲸\n雨🐳\"\\声声");
        assert_eq!(tail.chars, 8);
        assert_eq!(out, FINAL.as_bytes());
        read(input.as_bytes(), false, |_, v| assert!(v.is_none()))?;
        Ok(())
    }
    #[test]
    fn only_terminal_success_can_be_used() -> Result<()> {
        for input in [
            format!("{FINAL}\n{FINAL}"),
            format!("{FINAL}\n{{"),
            format!("{{\"type\":\"error\"}}\n{FINAL}"),
            "{\"type\":\"assistant\"}".to_owned(),
        ] {
            assert!(read(input.as_bytes(), true, |_, _| {}).is_err());
        }
        assert!(read(&[0xff_u8][..], true, |_, _| {}).is_err());
        for input in [FINAL.to_owned(), format!("[\n{FINAL}\n]")] {
            let out = read(input.as_bytes(), true, |_, _| {})?;
            assert_eq!(Runner::CodeBuddy.parse(true, &out, b"")?, "ok");
            assert!(Runner::CodeBuddy.parse(false, &out, b"").is_err());
        }
        Ok(())
    }
    #[test]
    fn frame_cap_is_not_a_limit_on_total_stream_bytes() -> Result<()> {
        let huge = std::io::repeat(b'x').take(MAX_FRAME + 1);
        assert!(read(huge, true, |_, _| {}).is_err());
        let mut frame=json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"x".repeat(1_000_000)}}}).to_string();
        frame.push('\n');
        let mut reader: Box<dyn Read> = Box::new(FINAL.as_bytes());
        for _ in 0..17 {
            reader = Box::new(frame.as_bytes().chain(reader));
        }
        let mut states = vec![];
        let out = read(reader, true, |m, v| {
            if states.last().map(String::as_str) != Some(m) {
                states.push(m.to_owned());
            }
            assert!(v.is_none());
        })?;
        assert_eq!(states, ["模型处理中", "已收到最终结果，等待进程退出"]);
        assert_eq!(out, FINAL.as_bytes());
        Ok(())
    }
}
