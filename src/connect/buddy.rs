// WorkBuddy Desktop and CodeBuddy IDE use mcp.json, independent of the CLI's .mcp.json.
use super::*;
use serde::{
    Deserialize,
    de::{Error, MapAccess, Visitor},
};
use serde_json::value::{RawValue, to_raw_value};
use std::{collections::BTreeMap, fmt, io::Write};

pub(super) fn path(client: &str) -> Result<PathBuf> {
    let home = crate::system::home().context("无法定位用户主目录")?;
    let dir = if client == "workbuddy" {
        ["WORKBUDDY_CONFIG_DIR", "CODEBUDDY_CONFIG_DIR"]
            .into_iter()
            .filter_map(env::var_os)
            .find(|v| !v.to_string_lossy().trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".workbuddy"))
    } else {
        home.join(".codebuddy")
    };
    ensure!(
        dir.is_absolute() && !dir.is_symlink(),
        "客户端配置目录必须是绝对路径，不能是符号链接"
    );
    Ok(dir.join("mcp.json"))
}

// Keep unknown entries verbatim, including numbers and nested objects. Reject ambiguous keys.
type Fields = BTreeMap<String, Box<RawValue>>;
fn object(bytes: &[u8]) -> Result<Fields> {
    struct Unique;
    impl<'de> Visitor<'de> for Unique {
        type Value = Fields;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("JSON object")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut m: M) -> Result<Fields, M::Error> {
            let mut out = Fields::new();
            while let Some((key, value)) = m.next_entry()? {
                if out.insert(key, value).is_some() {
                    return Err(M::Error::custom("重复字段"));
                }
            }
            Ok(out)
        }
    }
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let fields = serde::Deserializer::deserialize_map(&mut parser, Unique)
        .context("无法解析 mcp.json，请检查格式和重复字段")?;
    parser.end()?;
    Ok(fields)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(rename = "type")]
    transport: String,
    command: PathBuf,
    args: Vec<String>,
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    ensure!(!path.is_symlink(), "mcp.json 是符号链接，未修改");
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure!(path.is_file(), "mcp.json 不是普通文件");
    Ok(Some(fs::read(path)?))
}
impl Registry {
    pub(super) fn desktop_change(&self, path: &Path, op: &str, role: &str) -> Result<Value> {
        Ok(self.desktop_update(path, op, &[role])?[role].take())
    }

    #[cfg(unix)]
    pub fn ide_bridge(&self, op: &str) -> Result<Value> {
        let Target::Desktop(path) = &self.target else {
            anyhow::bail!("需要 CodeBuddy CN IDE")
        };
        ensure!(self.client == "codebuddy-ide", "需要 CodeBuddy CN IDE");
        self.desktop_update(path, op, &["task-writer", "task-reviewer"])
    }
    pub fn ide_pair(&self, op: &str) -> Result<Value> {
        let Target::Desktop(path) = &self.target else {
            anyhow::bail!("需要 CodeBuddy CN IDE")
        };
        ensure!(self.client == "codebuddy-ide", "需要 CodeBuddy CN IDE");
        let roles = ["writer", "reviewer"];
        if op == "probe" {
            let mut pair = self.desktop_update(path, "status", &roles)?;
            for role in roles {
                ensure!(pair[role]["status"] == "on", "配置已变化，请重新检测");
                self.probe(role).with_context(|| {
                    format!(
                        "{}本地工具验证失败，请确认应用完整并重新检测",
                        if role == "writer" {
                            "主笔"
                        } else {
                            "校验员"
                        }
                    )
                })?;
            }
            pair["verified"] = json!(true);
            return Ok(pair);
        }
        self.desktop_update(path, op, &roles)
    }

    fn desktop_update(&self, path: &Path, op: &str, roles: &[&str]) -> Result<Value> {
        ensure!(
            matches!(op, "status" | "connect" | "disconnect"),
            "未知的接入操作"
        );

        let dir = path.parent().context("缺少配置目录")?;
        ensure!(!dir.is_symlink(), "配置目录不能是符号链接");
        // Serialize changes from different books and roles. Never run configured commands.
        let _lock = if op != "status" && (op == "connect" || dir.try_exists()?) {
            fs::create_dir_all(dir)?;
            let lock = dir.join(".xulu-mcp.lock");
            ensure!(!lock.is_symlink(), "配置锁不能是符号链接");
            let f = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(lock)?;
            fs2::FileExt::try_lock_exclusive(&f).context("正在更新 MCP 配置，请重试")?;
            Some(f)
        } else {
            None
        };
        let original = read(path)?;
        let mut doc = object(original.as_deref().unwrap_or(b"{}"))?;
        let mut servers = match doc.get("mcpServers") {
            Some(raw) => object(raw.get().as_bytes())?,
            None => Fields::new(),
        };
        let disabled = doc
            .get("disabledMcpServers")
            .map(|v| serde_json::from_str::<Vec<String>>(v.get()))
            .transpose()?
            .unwrap_or_default();
        let mut result = json!({});
        let mut changed = false;
        let wanted = if op == "connect" { "on" } else { "off" };
        for &role in roles {
            let name = self.name(role);
            let args = self.args(role)?;
            let status = if disabled.contains(&name) {
                "conflict"
            } else if let Some(raw) = servers.get(&name) {
                match serde_json::from_str::<Entry>(raw.get()) {
                    Ok(e)
                        if e.transport == "stdio"
                            && e.command.as_os_str() == self.binary.as_os_str()
                            && e.args == args =>
                    {
                        "on"
                    }
                    _ => "conflict",
                }
            } else {
                "off"
            };
            result[role] = json!({"name":name,"status":status,"path":path});
            if op == "status" || status == wanted {
                continue;
            }
            ensure!(
                status != "conflict",
                super::ConfigConflict("同名连接已禁用或配置不同，未修改。请在客户端核对。")
            );
            // Stage all roles in memory. A conflict in either leaves the original file intact.
            changed = true;
            if op == "connect" {
                servers.insert(
                    name,
                    to_raw_value(&json!({"type":"stdio","command":self.binary,"args":args}))?,
                );
            } else {
                servers.remove(&name);
            }
        }
        if changed {
            doc.insert("mcpServers".into(), to_raw_value(&servers)?);
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            serde_json::to_writer_pretty(&mut tmp, &doc)?;
            tmp.write_all(b"\n")?;
            tmp.as_file().sync_all()?;
            ensure!(
                !dir.is_symlink() && read(path)? == original,
                "配置已变化，请重新检测"
            );
            if original.is_some() {
                tmp.persist(path)?;
            } else {
                tmp.persist_noclobber(path)?;
            }
            result = self.desktop_update(path, "status", roles)?;
            ensure!(
                roles.iter().all(|&role| result[role]["status"] == wanted),
                "回读配置未确认，请重新检测"
            );
        }
        Ok(result)
    }

    // Only start the bundled helper, never a command taken from user configuration.
    fn probe(&self, role: &str) -> Result<()> {
        use std::io::{Read, Seek};
        let mut input = tempfile::tempfile()?;
        for msg in [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"xulu","version":"1"},"capabilities":{}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        ] {
            writeln!(input, "{msg}")?;
        }
        input.rewind()?;
        let mut out = tempfile::tempfile()?;
        let mut child = crate::system::background(&self.binary)
            .args(self.args(role)?)
            .current_dir(self.temp.path())
            .stdin(input)
            .stdout(out.try_clone()?)
            .stderr(Stdio::null())
            .spawn()?;
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                ensure!(status.success(), "服务启动失败");
                break;
            }
            if start.elapsed() > Duration::from_secs(4) {
                let _ = child.kill();
                let _ = child.wait();
                anyhow::bail!("工具检测超时");
            }
            thread::sleep(Duration::from_millis(20));
        }
        out.rewind()?;
        let mut text = String::new();
        out.take(128 * 1024).read_to_string(&mut text)?;
        let mut lines = text.lines();
        let init: Value = serde_json::from_str(lines.next().context("服务无响应")?)?;
        ensure!(
            init["id"] == 1 && init["result"]["serverInfo"]["name"] == "forge-studio",
            "服务标识异常"
        );
        let result: Value = serde_json::from_str(lines.next().context("缺少工具列表")?)?;
        let tools = result["result"]["tools"]
            .as_array()
            .context("无效的工具列表")?;
        let expected = [
            "books",
            "context",
            "materials",
            "outline",
            "search",
            if role == "writer" {
                "propose"
            } else {
                "review"
            },
        ];
        ensure!(
            result["id"] == 2
                && tools.len() == expected.len()
                && expected
                    .iter()
                    .all(|&name| tools.iter().any(|v| v["name"] == name)),
            "工具权限与所选角色不匹配"
        );
        Ok(())
    }
}
