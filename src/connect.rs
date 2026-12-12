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

const ROLES: [&str; 4] = ["reader", "writer", "reviewer", "publisher"];
pub struct Registry {
    root: PathBuf,
    binary: PathBuf,
    client: String,
    cli: PathBuf,
    temp: tempfile::TempDir,
    book: u64,
}
impl Registry {
    pub fn new(root: &Path, book: u64, client: &str, binary: PathBuf) -> Result<Self> {
        ensure!(
            matches!(client, "codex" | "claude" | "codebuddy" | "gemini"),
            "请选择 Codex、Claude Code、Gemini CLI 或 WorkBuddy Code"
        );
        let store = Store::open(root)?;
        store.read(book)?;
        ensure!(binary.is_file(), "未找到 forge-mcp，请检查应用包");
        Ok(Self {
            root: store.root,
            binary,
            client: client.into(),
            cli: executable(client).context("未检测到该客户端")?,
            temp: tempfile::tempdir()?,
            book,
        })
    }

    fn run(&self, args: &[&str]) -> Result<Output> {
        // Keep client configuration commands away from any per-project hooks or configuration.
        let out = tempfile::tempfile()?;
        let err = tempfile::tempfile()?;
        let mut child = client_command(&self.cli)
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
        let key = format!(
            "{:x}",
            Sha256::digest(self.root.as_os_str().as_encoded_bytes())
        );
        format!("xulu-{}-{}-{role}", &key[..10], self.book)
    }
    fn args(&self, role: &str) -> Result<Vec<String>> {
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
            "同名连接与当前书库配置不符，未修改。请在客户端核对。"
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
    manager.change(
        a["action"].as_str().context("缺少操作")?,
        a["role"].as_str().context("缺少角色")?,
    )
}
