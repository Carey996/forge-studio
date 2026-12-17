// Only the desktop registers a fixed executable and arguments. Never accept a user-supplied command.
use crate::{
    local::{client_command, executable},
    store::Store,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    thread,
    time::{Duration, Instant},
};

mod buddy;

// Only a mismatch detected before attempting a write guarantees no change.
#[derive(Debug)]
struct ConfigConflict(&'static str);
impl std::fmt::Display for ConfigConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for ConfigConflict {}

enum Target {
    Cli(PathBuf),
    Desktop(PathBuf),
}
const ROLES: [&str; 5] = ["planner", "reader", "writer", "reviewer", "publisher"];
pub struct Registry {
    root: PathBuf,
    binary: PathBuf,
    client: String,
    target: Target,
    temp: tempfile::TempDir,
    book: u64,
}
impl Registry {
    pub fn new(root: &Path, book: u64, client: &str, binary: PathBuf) -> Result<Self> {
        ensure!(
            matches!(
                client,
                "codex" | "claude" | "codebuddy" | "gemini" | "workbuddy" | "codebuddy-ide"
            ),
            "不支持该 MCP 客户端"
        );
        let store = Store::open(root)?;
        store.read(book)?;
        ensure!(binary.is_file(), "未找到 forge-mcp，请检查应用包");
        Ok(Self {
            root: store.root,
            binary,
            client: client.into(),
            target: match client {
                "workbuddy" | "codebuddy-ide" => Target::Desktop(buddy::path(client)?),
                _ => Target::Cli(executable(client).context("未检测到该客户端")?),
            },
            temp: tempfile::tempdir()?,
            book,
        })
    }

    fn run(&self, args: &[&str]) -> Result<Output> {
        // Keep client configuration commands away from any per-project hooks or configuration.
        let out = tempfile::tempfile()?;
        let err = tempfile::tempfile()?;
        let Target::Cli(cli) = &self.target else {
            bail!("桌面配置不执行 CLI")
        };
        let mut child = client_command(cli)
            .current_dir(self.temp.path())
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .arg("mcp")
            .args(args)
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(err.try_clone()?)
            .spawn()?;
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if start.elapsed() > Duration::from_secs(12) {
                let _ = child.kill();
                let _ = child.wait();
                bail!("客户端响应超时，请刷新连接状态后再试");
            }
            thread::sleep(Duration::from_millis(25));
        };
        fn bytes(mut f: fs::File) -> Result<Vec<u8>> {
            use std::io::{Read, Seek};
            f.rewind()?;
            let mut buf = vec![];
            f.take(512 * 1024).read_to_end(&mut buf)?;
            Ok(buf)
        }
        Ok(Output {
            status,
            stdout: bytes(out)?,
            stderr: bytes(err)?,
        })
    }
    fn name(&self, role: &str) -> String {
        if matches!(role, "task-writer" | "task-reviewer") {
            return format!("xulu-{role}");
        }
        let key = format!(
            "{:x}",
            Sha256::digest(self.root.as_os_str().as_encoded_bytes())
        );
        format!("xulu-{}-{}-{role}", &key[..10], self.book)
    }
    fn args(&self, role: &str) -> Result<Vec<String>> {
        if let Some(task_role) = role.strip_prefix("task-") {
            return Ok(vec!["--ide-task".into(), task_role.into()]);
        }
        Ok(vec![
            "--home".into(),
            self.root.to_str().context("书库路径编码异常")?.into(),
            "--book".into(),
            self.book.to_string(),
            "--role".into(),
            role.into(),
        ])
    }
    fn existing(&self, name: &str) -> Result<Option<Value>> {
        if self.client == "codex" {
            let output = self.run(&["get", name, "--json"])?;
            if !output.status.success() {
                if String::from_utf8_lossy(&output.stderr)
                    .contains(&format!("No MCP server named '{name}' found"))
                {
                    return Ok(None);
                }
                bail!("无法核对 Codex 配置，未继续操作。请检查客户端版本与配置。");
            }
            let mut data: Value = serde_json::from_slice(&output.stdout)?;
            ensure!(data["name"] == name, "客户端返回了错误的连接名");
            if data["enabled"] != true {
                return Ok(Some(Value::Null));
            }
            Ok(Some(data["transport"].take()))
        } else {
            // Avoid "mcp list/get" for clients that may launch servers during inspection.
            if self.client == "gemini" {
                let home = env::var_os("GEMINI_CLI_HOME")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
                    .or_else(crate::system::home)
                    .context("无法定位 Gemini CLI 配置")?;
                ensure!(home.is_absolute(), "Gemini CLI 配置路径必须是绝对路径");
                let path = home.join(".gemini/settings.json");
                ensure!(
                    !path.is_symlink(),
                    "Gemini CLI 配置是符号链接，请在客户端核对"
                );
                if !path.try_exists()? {
                    return Ok(None);
                }
                let mut data: Value = serde_json::from_slice(&fs::read(path)?)
                    .context("无法解析 Gemini CLI 配置，未做修改")?;
                let Some(entry) = data["mcpServers"].get_mut(name) else {
                    return Ok(None);
                };
                if !entry.as_object().is_some_and(|v| {
                    v.keys()
                        .all(|k| matches!(k.as_str(), "command" | "args" | "type"))
                }) {
                    return Ok(Some(Value::Null));
                }
                if entry.get("type").is_none() {
                    entry["type"] = json!("stdio");
                }
                return Ok(Some(entry.take()));
            }
            if self.client == "codebuddy" {
                let dir = env::var_os("CODEBUDDY_CONFIG_DIR")
                    .map(PathBuf::from)
                    .or_else(|| crate::system::home().map(|v| v.join(".codebuddy")))
                    .context("无法定位 WorkBuddy Code 配置")?;
                ensure!(dir.is_absolute(), "WorkBuddy Code 配置路径必须是绝对路径");
                let path = dir.join(".mcp.json");
                ensure!(
                    !path.is_symlink(),
                    "WorkBuddy Code 配置是符号链接，请在客户端核对"
                );
                if !path.try_exists()? {
                    return Ok(None);
                }
                let mut data: Value = serde_json::from_slice(&fs::read(path)?)
                    .context("无法解析 WorkBuddy Code 配置")?;
                if data["disabledMcpServers"]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|a| a == name))
                {
                    return Ok(Some(Value::Null));
                }
                return Ok(data["mcpServers"].get_mut(name).map(Value::take));
            }
            let home = env::var_os("CLAUDE_CONFIG_DIR")
                .or_else(|| crate::system::home().map(PathBuf::into_os_string))
                .context("无法定位 Claude Code 配置")?;
            let path = PathBuf::from(home).join(".claude.json");
            ensure!(
                path.is_absolute() && !path.is_symlink(),
                "Claude Code 配置须为绝对路径且不能是符号链接"
            );
            if !path.try_exists()? {
                return Ok(None);
            }
            let mut data: Value =
                serde_json::from_slice(&fs::read(path)?).context("无法解析 Claude Code 配置")?;
            Ok(data["mcpServers"].get_mut(name).map(Value::take))
        }
    }
    fn state(&self, role: &str) -> Result<&'static str> {
        let Some(v) = self.existing(&self.name(role))? else {
            return Ok("off");
        };
        if v["type"] == "stdio"
            && v["command"] == json!(self.binary)
            && v["args"] == json!(self.args(role)?)
            && (v["env"].is_null() || v["env"] == json!({}))
            && v["cwd"].is_null()
            && (v["env_vars"].is_null() || v["env_vars"] == json!([]))
        {
            Ok("on")
        } else {
            Ok("conflict")
        }
    }
    pub fn change(&self, op: &str, role: &str) -> Result<Value> {
        ensure!(ROLES.contains(&role), "角色无效");
        if let Target::Desktop(path) = &self.target {
            return self.desktop_change(path, op, role);
        }
        let name = self.name(role);
        let status = self.state(role)?;
        let add = match op {
            "connect" => true,
            "disconnect" => false,
            "status" => return Ok(json!({"status":status,"name":name})),
            _ => bail!("未知的接入操作"),
        };
        ensure!(
            status != "conflict",
            ConfigConflict("同名连接与当前书库配置不符，未修改。请在客户端核对。")
        );
        let wanted = if add { "on" } else { "off" };
        if status != wanted {
            let codebuddy = self.client == "codebuddy";
            let mut flags = vec![if !add {
                "remove"
            } else if codebuddy {
                "add-json"
            } else {
                "add"
            }];
            if codebuddy || self.client == "gemini" {
                flags.extend(["--scope", "user"]);
            }
            if self.client == "claude" {
                flags.extend(["--scope", "user"]);
                if add {
                    flags.extend(["--transport", "stdio"]);
                }
            }
            flags.push(&name);
            let args = self.args(role)?;
            let config;
            if codebuddy && add {
                config = json!({"type":"stdio","command":self.binary,"args":args}).to_string();
                flags.push(&config);
            } else if add {
                let binary = self.binary.to_str().context("程序路径编码异常")?;
                if self.client == "gemini" {
                    flags.extend([binary, "--"]);
                } else {
                    flags.extend(["--", binary]);
                }
                flags.extend(args.iter().map(String::as_str));
            }
            let result = self.run(&flags)?;
            ensure!(
                result.status.success(),
                "客户端未能更新连接，请刷新并检查本机配置权限"
            );
            ensure!(
                self.state(role)? == wanted,
                "客户端已执行操作，但回读配置未确认，请刷新后核对"
            );
        }
        Ok(json!({"status":wanted,"name":name}))
    }
}
pub fn request(root: &Path, a: &Value) -> Result<Value> {
    let client = a["client"].as_str().context("缺少客户端")?;
    let book = a["book"].as_u64().context("缺少作品")?;
    let manager = Registry::new(root, book, client, crate::system::sibling("forge-mcp")?)?;
    #[cfg(unix)]
    if let Some(op) = a["bridge"].as_str() {
        return manager.ide_bridge(op);
    }
    if let Some(op) = a["pair"].as_str() {
        return manager.ide_pair(op);
    }
    manager.change(
        a["action"].as_str().context("缺少操作")?,
        a["role"].as_str().context("缺少角色")?,
    )
}

fn batch_with<F>(
    book: u64,
    client: &str,
    op: &str,
    roles: &[String],
    mut run: F,
) -> Value
where
    F: FnMut(&Value) -> Result<Value>,
{
    let mut unique = Vec::new();
    for role in roles {
        if !unique.contains(&role) {
            unique.push(role);
        }
    }
    if !matches!(op, "status" | "connect" | "disconnect") {
        let results: Vec<_> = unique
            .iter()
            .map(|role| json!({"role":role,"ok":false,"error":"未知的接入操作"}))
            .collect();
        return json!({"results":results});
    }
    let mut results = Vec::with_capacity(unique.len());
    for role in unique {
        if !ROLES.contains(&role.as_str()) {
            results.push(json!({"role":role,"ok":false,"error":"角色无效"}));
            continue;
        }
        let req = json!({"client":client,"book":book,"role":role,"action":op});
        let item = match run(&req) {
            Ok(reply) => {
                let valid = match op {
                    "connect" => reply["status"] == "on",
                    "disconnect" => reply["status"] == "off",
                    _ => matches!(reply["status"].as_str(), Some("on" | "off" | "conflict")),
                };
                if valid {
                    json!({"role":role,"ok":true,"reply":reply})
                } else {
                    json!({"role":role,"ok":false,"error":"客户端返回的状态与操作不符"})
                }
            }
            Err(error) => {
                let outcome = if op == "status" {
                    "read"
                } else if error.is::<ConfigConflict>() {
                    "conflict"
                } else {
                    "unknown"
                };
                json!({"role":role,"ok":false,"outcome":outcome,"error":format!("{error:#}")})
            }
        };
        results.push(item);
    }
    json!({"results":results})
}

pub fn batch(root: &Path, book: u64, client: &str, op: &str, roles: &[String]) -> Value {
    batch_with(book, client, op, roles, |req| request(root, req))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn classify_only_confirmed_preflight_conflicts_as_unchanged() {
        let results = batch_with(
            1,
            "codex",
            "connect",
            &["writer".into(), "reader".into()],
            |req| {
                if req["role"] == "writer" {
                    bail!(ConfigConflict("name mismatch"));
                }
                bail!("回读时发现冲突");
            },
        );
        assert_eq!(results["results"][0]["outcome"], "conflict");
        assert_eq!(results["results"][1]["outcome"], "unknown");
    }

    #[test]
    fn batch_dedupes_validates_and_isolates_failures() -> Result<()> {
        let roles = vec![
            "writer".to_string(),
            "reviewer".to_string(),
            "writer".to_string(),
            "admin".to_string(),
            "reader".to_string(),
            "reviewer".to_string(),
        ];
        let calls = RefCell::new(Vec::new());
        let reply = batch_with(
            7,
            "codex",
            "connect",
            &roles,
            |req| {
                let role = req["role"].as_str().unwrap().to_string();
                calls.borrow_mut().push(role.clone());
                if role == "reviewer" {
                    anyhow::bail!("模拟部分失败");
                }
                Ok(json!({"status":"on","name":format!("xulu-7-{role}")}))
            },
        );
        assert_eq!(
            calls.borrow().iter().map(String::as_str).collect::<Vec<_>>(),
            ["writer", "reviewer", "reader"]
        );
        let results = reply["results"].as_array().context("缺少 results")?;
        assert_eq!(results.len(), 4);
        assert_eq!(results[0]["role"], "writer");
        assert_eq!(results[0]["ok"], true);
        assert_eq!(results[0]["reply"]["status"], "on");
        assert_eq!(results[1]["role"], "reviewer");
        assert_eq!(results[1]["ok"], false);
        assert!(
            results[1]["error"]
                .as_str()
                .is_some_and(|e| e.contains("模拟部分失败"))
        );
        assert_eq!(results[2]["role"], "admin");
        assert_eq!(results[2]["ok"], false);
        assert_eq!(results[2]["error"], "角色无效");
        assert_eq!(results[3]["role"], "reader");
        assert_eq!(results[3]["ok"], true);
        Ok(())
    }

    #[test]
    fn batch_rejects_unknown_action_without_executing() -> Result<()> {
        let roles = vec![
            "writer".to_string(),
            "writer".to_string(),
            "admin".to_string(),
        ];
        let calls = RefCell::new(0usize);
        let reply = batch_with(
            1,
            "codex",
            "write",
            &roles,
            |_| {
                *calls.borrow_mut() += 1;
                Ok(json!({"status":"on"}))
            },
        );
        assert_eq!(*calls.borrow(), 0);
        let results = reply["results"].as_array().context("缺少 results")?;
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["role"], "writer");
        assert_eq!(results[0]["ok"], false);
        assert_eq!(results[0]["error"], "未知的接入操作");
        assert_eq!(results[1]["role"], "admin");
        let empty = batch(Path::new("/unused"), 1, "codex", "status", &[]);
        assert_eq!(empty, json!({"results":[]}));
        let invalid = batch(Path::new("/unused"),
            1,
            "codex",
            "connect",
            &["admin".to_string()],
        );
        assert_eq!(invalid["results"][0]["error"], "角色无效");
        Ok(())
    }

    #[test]
    fn batch_does_not_report_unexpected_status_as_success() -> Result<()> {
        let roles = vec!["writer".to_string(), "reviewer".to_string()];
        let reply = batch_with(
            1,
            "codex",
            "connect",
            &roles,
            |req| match req["role"].as_str() {
                Some("writer") => Ok(json!({"status":"off"})),
                _ => Ok(json!({"status":"on"})),
            },
        );
        let results = reply["results"].as_array().context("缺少 results")?;
        assert_eq!(results[0]["role"], "writer");
        assert_eq!(results[0]["ok"], false);
        assert_eq!(results[0]["error"], "客户端返回的状态与操作不符");
        assert!(results[0].get("reply").is_none());
        assert_eq!(results[1]["role"], "reviewer");
        assert_eq!(results[1]["ok"], true);
        assert_eq!(results[1]["reply"]["status"], "on");
        Ok(())
    }
}
