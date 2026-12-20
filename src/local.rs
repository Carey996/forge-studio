use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub const CLIENTS: &[(&str, &str)] = &[
    ("codex", "Codex"),
    ("claude", "Claude Code"),
    ("dsh", "DSH · DeepSeek"),
    ("codebuddy", "WorkBuddy Code"),
    ("ollama", "Ollama"),
    ("gemini", "Gemini CLI"),
];

pub fn label(cli: &str) -> &str {
    if cli == "codebuddy-acp" {
        return "WorkBuddy · ACP";
    }
    CLIENTS
        .iter()
        .find(|c| c.0 == cli)
        .map(|c| c.1)
        .unwrap_or(cli)
}

// Finder does not import the interactive shell PATH. Node launchers need these paths too.
pub fn client_command(path: impl AsRef<std::path::Path>) -> Command {
    let mut cmd = crate::system::background(path.as_ref());
    let mut paths: Vec<PathBuf> = vec![
        #[cfg(target_os = "macos")]
        PathBuf::from("/opt/homebrew/bin"),
        #[cfg(target_os = "macos")]
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(value) = env::var_os("PATH") {
        paths.splice(..0, env::split_paths(&value).filter(|d| d.is_absolute()));
    }
    if let Ok(value) = env::join_paths(paths) {
        cmd.env("PATH", value);
    }
    cmd
}

pub fn executable(cli: &str) -> Option<PathBuf> {
    let cli = if cli == "codebuddy-acp" {
        "codebuddy"
    } else {
        cli
    };
    if !CLIENTS.iter().any(|c| c.0 == cli) {
        return None;
    }
    let home = crate::system::home()?;
    #[cfg(windows)]
    let mut dirs = vec![
        home.join(".local/bin"),
        home.join("AppData/Roaming/npm"),
        home.join("AppData/Local/Programs/Ollama"),
    ];
    #[cfg(windows)]
    if let Some(appdata) = env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    #[cfg(unix)]
    let mut dirs = vec![
        home.join(".local/bin"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
        "/Applications/ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS".into(),
        "/Applications/Codex.app/Contents/Resources".into(),
    ];
    if let Some(path) = env::var_os("PATH") {
        dirs.splice(..0, env::split_paths(&path));
    }
    #[cfg(unix)]
    match cli {
        "dsh" => {
            for apps in [PathBuf::from("/Applications"), home.join("Applications")] {
                dirs.push(apps.join("DeepSeek Harness.app/Contents/Resources/runtime/cli/bin"));
            }
        }
        "codebuddy" => dirs.insert(
            0,
            home.join(
                "Library/Application Support/Forge Studio/clients/workbuddy/node_modules/.bin",
            ),
        ),
        _ => (),
    }
    if cli == "gemini"
        && let Ok(dir) = crate::system::config()
    {
        dirs.push(dir.join("clients/gemini/node_modules/.bin"));
    }
    if let Some(dir) = env::var_os("FORGE_CLI_DIR") {
        dirs.insert(0, dir.into());
    }
    #[cfg(windows)]
    return dirs
        .into_iter()
        .filter(|d| d.is_absolute())
        .flat_map(|dir| ["exe", "cmd"].map(|ext| dir.join(cli).with_extension(ext)))
        .find(|p| p.is_file());
    #[cfg(unix)]
    dirs.into_iter()
        .filter(|d| d.is_absolute())
        .map(|dir| dir.join(cli))
        .find(|path| {
            use std::os::unix::fs::PermissionsExt;
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}
pub fn options(root: &Path) -> Value {
    let names: Vec<_> = CLIENTS
        .iter()
        .map(|c| c.0)
        .chain(["codebuddy-acp"])
        .filter(|s| executable(s).is_some())
        .collect();
    let path = root.join(".agents.json");
    let saved = if !path.is_symlink() {
        fs::read(path)
            .ok()
            .and_then(|t| serde_json::from_slice::<Value>(&t).ok())
    } else {
        None
    };
    json!({"names":names,"saved":saved})
}

pub fn model_id(s: &str) -> Result<()> {
    ensure!(
        s.len() <= 65
            && !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./:".contains(c)),
        "模型名格式无效"
    );
    Ok(())
}
pub fn validate(cli: &str, model: &str) -> Result<()> {
    model_id(model)?;
    ensure!(
        cli != "ollama" || !model.is_empty(),
        "请指定已安装的 Ollama 模型"
    );
    if cli == "dsh" && !model.is_empty() {
        let (provider, id) = model
            .split_once('/')
            .unwrap_or(("deepseek-official", model));
        ensure!(
            !provider.is_empty()
                && !id.is_empty()
                && !provider.starts_with('-')
                && !id.starts_with('-'),
            "DSH 模型请填模型名或 provider/model"
        );
    }
    Ok(())
}

pub const DSH_ACCOUNT_MODEL: &str = "deepseek-account/deepseek-flash";
const DSH_ACCOUNT_PATCH: &str = include_str!("../scripts/dsh-account.patch.yml");

pub fn is_dsh_account(model: &str) -> bool {
    model
        .split_once('/')
        .is_some_and(|(provider, _)| provider == "deepseek-account")
}

// Overlay this one invocation only. Never rewrite profiles or copy desktop credentials.
pub(crate) fn dsh_patch(model: &str) -> String {
    let mut yaml = String::new();
    if is_dsh_account(model) {
        for block in DSH_ACCOUNT_PATCH.split("- id: ").skip(1) {
            let id = block.lines().next().unwrap_or_default().trim();
            if matches!(id, "credentials" | "authorization" | "deepseek-account") {
                yaml.push_str("- id: ");
                yaml.push_str(block);
                if !block.ends_with('\n') {
                    yaml.push('\n');
                }
            }
        }
    }
    for id in [
        "tool-goal",
        "tool-todo",
        "tool-working-directory",
        "tool-bash",
        "tool-pwsh",
        "tool-fs",
        "tool-fs-search",
        "tool-jobs",
        "tool-web",
        "tool-workflow",
        "tool-skill",
        "tool-agent-team",
        "tool-subagent",
        "tool-subagent-control",
        "tool-subagent-fork",
        "tool-plugin-manager",
        "mcp-resources",
        "session-title-llm",
    ] {
        yaml.push_str(&format!("- id: {id}\n  disabled: true\n"));
    }
    if !model.is_empty() {
        let (provider, id) = model
            .split_once('/')
            .unwrap_or(("deepseek-official", model));
        yaml.push_str(&format!("- id: agent-default-model\n  name: '@deepseek-ai/dsh-agent-default-model'\n  config:\n    provider: '{provider}'\n    model: '{id}'\n"));
    }
    yaml
}

pub(crate) fn answer(cli: &str, ok: bool, stdout: &[u8], stderr: &[u8]) -> Result<String> {
    // Only surface known error categories. Client diagnostics can contain private prompts or tokens.
    let text = std::str::from_utf8(stdout).context("客户端输出编码异常")?;
    // CodeBuddy's JSON format may include user messages and memory. Only accept the final result.
    let parsed = if matches!(cli, "codebuddy" | "gemini") {
        let mut body = text.trim_start_matches('\u{feff}').trim_start();
        // Discard startup notices only. Never scan the transcript for a successful event.
        if cli == "codebuddy" {
            while body.starts_with("Warning:") || body.starts_with("Note:") {
                let Some((_, rest)) = body.split_once('\n') else {
                    break;
                };
                body = rest.trim_start();
            }
        }
        serde_json::from_str::<Value>(body).ok()
    } else {
        None
    };
    let result = parsed.as_ref().and_then(|p| {
        if let Some(events) = p.as_array() {
            events.last()
        } else {
            Some(p)
        }
    });
    let value = if cli == "gemini" {
        parsed
            .as_ref()
            .filter(|v| v.is_object() && v["error"].is_null())
            .and_then(|v| v["response"].as_str())
    } else if cli == "codebuddy" {
        result
            .filter(|v| {
                v["type"] == "result" && v["subtype"] == "success" && v["is_error"] == false
            })
            .and_then(|v| v["result"].as_str())
    } else {
        Some(text)
    };
    if !ok || value.is_none() {
        let mut details = String::from_utf8_lossy(stderr).to_lowercase();
        if let Some(event) = result {
            for field in ["subtype", "result", "errors", "error", "message", "code"] {
                if let Some(v) = event.get(field) {
                    details.push(' ');
                    details.push_str(&v.to_string().to_lowercase());
                }
            }
        } else if !ok || cli == "codebuddy" {
            details.push_str(&text.to_lowercase());
        }
        let contains = |words: &[&str]| words.iter().any(|w| details.contains(w));
        if contains(&[
            "node: no such file",
            "node: command not found",
            "cannot find module",
            "err_module_not_found",
        ]) {
            bail!("{} 缺少 Node.js 或客户端组件，请检查安装和路径", label(cli));
        }
        if contains(&["error_max_turns", "max turns reached", "max_turns_exceeded"]) {
            bail!(
                "{} 在限定轮次内未完成，请检查客户端规则或改用其他校验员",
                label(cli)
            );
        }
        if contains(&[
            "context_length_exceeded",
            "context window",
            "input too long",
            "prompt is too long",
            "too many tokens",
            "上下文过长",
        ]) {
            bail!(
                "{} 上下文超限，请减少共享资料或换用长上下文模型",
                label(cli)
            );
        }
        if contains(&[
            "model_not_found",
            "invalid_model",
            "invalid model",
            "unknown model",
            "unsupported model",
            "model not found",
            "模型不存在",
            "模型不可用",
        ]) {
            bail!(
                "{} 模型不可用，请点「选模型」重新选择或清空模型 ID",
                label(cli)
            );
        }
        if contains(&[
            "econnreset",
            "enotfound",
            "etimedout",
            "econnrefused",
            "fetch failed",
            "network error",
            "socket hang up",
            "connection timed out",
        ]) {
            bail!("{} 网络连接失败，请检查网络和代理设置", label(cli));
        }
        if contains(&[
            "operation not permitted",
            "permission denied",
            "eacces",
            "workspace not trusted",
            "untrusted directory",
        ]) {
            bail!(
                "{} 访问被拒绝，请检查工作区权限及客户端信任设置",
                label(cli)
            );
        }
        if contains(&[
            "insufficient",
            "quota",
            "resource_exhausted",
            "http 429",
            "too many requests",
            "http 402",
            "积分不足",
            "余额不足",
            "额度不足",
        ]) {
            bail!(
                "{} 额度不足，请切换校验员或检查套餐。未改用其他模型。",
                label(cli)
            );
        }
        if cli == "dsh" {
            if contains(&[
                "no api key",
                "missing api key",
                "api key not found",
                "api key is missing",
            ]) {
                if details.contains("deepseek-official") {
                    bail!(
                        "DSH 官方 API 未找到 API Key。使用已登录的桌面账号请选「DSH · 桌面账号」或输入 deepseek-account/deepseek-flash，再测试校验员"
                    );
                }
                bail!("DSH 未找到当前服务的 API Key，请核对 headless 服务和凭据配置");
            }
            if contains(&[
                "unauthorized",
                "http 401",
                "未登录",
                "not logged in",
                "authentication required",
                "invalid api key",
                "login required",
            ]) {
                bail!(
                    "DSH 认证失败。桌面账号请检查 DeepSeek Harness 登录状态，API 模型请检查对应服务的密钥"
                );
            }
            bail!("DSH 未正常完成，请核对 headless 配置、模型 ID 和客户端版本");
        }
        if contains(&[
            "authentication required",
            "auth method",
            "auth type",
            "gemini_api_key",
            "/login",
            "unauthorized",
            "http 401",
            "未登录",
            "凭据",
            "credential",
            "api key",
        ]) {
            if cli == "gemini" {
                bail!(
                    "请在「自动创作 → 分步任务」点击「登录 Gemini CLI」完成授权，或在「Agent 管理」添加 Gemini 接口。"
                );
            }
            if cli == "codebuddy" {
                bail!(
                    "请在「自动创作 → 分步任务」点击「登录 WorkBuddy Code」，用同一账号完成 /login 后重试。"
                );
            }
            bail!("{} 未完成授权，请检查客户端登录和模型凭据", label(cli));
        }
        if cli == "codebuddy" {
            let reason = if text.trim().is_empty() {
                "未返回内容"
            } else if parsed.is_none() {
                "未返回有效 JSON"
            } else if result.is_some_and(|v| v["is_error"] == true) {
                "客户端报告执行错误"
            } else {
                "缺少最终成功结果"
            };
            bail!("WorkBuddy Code {reason}。请先测试校验员，或用 WorkBuddy · ACP 运行");
        }
        bail!("{} 未正常完成，请检查客户端和服务状态", label(cli));
    }
    let answer = value.unwrap_or_default().trim();
    ensure!(!answer.is_empty(), "{cli} 没有输出");
    Ok(answer.into())
}
pub fn ask(cli: &str, model: &str, workspace: Option<&Path>, prompt: &str) -> Result<String> {
    validate(cli, model)?;
    let dir = tempfile::tempdir()?;
    let mut command = client_command(executable(cli).context("找不到本地客户端")?);
    let cwd = workspace.unwrap_or(dir.path());
    if workspace.is_some() {
        ensure!(
            cwd.is_dir() && cwd.canonicalize()? == cwd,
            "工作区已变化，请重新绑定"
        );
    }
    command
        .current_dir(cwd)
        .env("PWD", cwd)
        .env_remove("FORGE_EXPECT_WORKSPACE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("FORGE_HOME")
        .env_remove("FORGE_WRITER_KEY")
        .env_remove("FORGE_REVIEWER_KEY")
        .env_remove("FORGE_SECONDARY_KEY")
        .env_remove("FORGE_STOP_FILE")
        .env_remove("FORGE_FLOW_PIPE")
        .env_remove("FORGE_API_PIPE");
    match cli {
        "codebuddy-acp" => return crate::acp::ask(&mut command, cwd, model, prompt),
        "codex" => {
            command.args([
                "exec",
                "--ephemeral",
                "--skip-git-repo-check",
                "--ignore-user-config",
                "--sandbox",
                "read-only",
                "--color",
                "never",
            ]);
            if !model.is_empty() {
                command.args(["--model", model]);
            }
            command.arg("-");
        }
        "claude" => {
            command.args([
                "-p",
                "--tools",
                "",
                "--strict-mcp-config",
                "--disable-slash-commands",
                "--no-session-persistence",
                "--output-format",
                "text",
            ]);
            if !model.is_empty() {
                command.args(["--model", model]);
            }
        }
        "dsh" => {
            let patch = dir.path().join("writing.patch.yml");
            fs::write(&patch, dsh_patch(model))?;
            command
                .args(["--profile", "headless", "--patch"])
                .arg(patch)
                .args([
                    "--permission-mode",
                    "read-only",
                    "--approval-policy",
                    "never",
                    "-",
                ]);
        }
        "codebuddy" => {
            command.args([
                "-p",
                "--tools",
                "",
                "--strict-mcp-config",
                "--no-session-persistence",
                "--max-turns",
                "1",
                "--output-format",
                "json",
            ]);
            if !model.is_empty() {
                command.args(["--model", model]);
            }
        }
        "gemini" => {
            // Temporary settings stay outside the bound workspace. Never touch
            // the author's own .gemini/settings.json, even during parallel reviews.
            let settings = dir.path().join(".gemini");
            fs::create_dir(&settings)?;
            fs::write(
                settings.join("settings.json"),
                serde_json::to_vec(&json!({
                    "tools":{"core":[]},
                    "hooksConfig":{"enabled":false},
                    "general":{"enableAutoUpdate":false,"enableAutoUpdateNotification":false},
                    "telemetry":{"enabled":false,"logPrompts":false}
                }))?,
            )?;
            let policy = dir.path().join("text-only.toml");
            fs::write(
                &policy,
                r#"[[rule]]
toolName = "*"
decision = "deny"
priority = 999
"#,
            )?;
            if env::var_os("GEMINI_CLI_SYSTEM_DEFAULTS_PATH").is_none() {
                command.env(
                    "GEMINI_CLI_SYSTEM_DEFAULTS_PATH",
                    settings.join("settings.json"),
                );
            }
            if env::var_os("GEMINI_CLI_TRUST_WORKSPACE").is_none() {
                command.env("GEMINI_CLI_TRUST_WORKSPACE", "true");
            }
            command
                .env("GEMINI_TELEMETRY_ENABLED", "false")
                .env("GEMINI_TELEMETRY_LOG_PROMPTS", "false")
                .env("NO_BROWSER", "true")
                .args([
                    "--extensions",
                    "none",
                    "--allowed-mcp-server-names",
                    "forge-no-mcp",
                    "--policy",
                ])
                .arg(policy)
                .args([
                    "--output-format",
                    "json",
                    "--prompt",
                    "按标准输入的要求直接返回最终文本，不使用工具。",
                ]);
            if !model.is_empty() {
                command.args(["--model", model]);
            }
        }
        "ollama" => {
            command.args(["run", model]);
        }
        _ => bail!("不支持此客户端"),
    }
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().context("无法写入客户端")?;
    // Drain both pipes while sending a long chapter. Some CLIs emit diagnostics before reading stdin.
    let (send, out) = std::thread::scope(|scope| {
        let sender = scope.spawn(move || stdin.write_all(prompt.as_bytes()));
        let out = child.wait_with_output();
        (sender.join(), out)
    });
    let out = out?;
    let text = answer(cli, out.status.success(), &out.stdout, &out.stderr).map_err(|e| {
        let model = if model.is_empty() { "默认" } else { model };
        let code = out
            .status
            .code()
            .map_or_else(|| "进程中断".into(), |n| format!("退出码 {n}"));
        anyhow::anyhow!("{e}（模型 {model}，{code}）")
    })?;
    send.map_err(|_| anyhow::anyhow!("写入客户端失败"))??;
    Ok(text)
}
pub fn save_options(root: &Path, v: &Value) -> Result<()> {
    crate::store::atomic(&root.join(".agents.json"), &serde_json::to_vec(v)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gemini_envelope_never_becomes_a_draft() {
        let good = json!({"session_id":"private","response":" 正文 ","stats":{"tokens":42}});
        assert_eq!(
            answer("gemini", true, good.to_string().as_bytes(), b"").unwrap(),
            "正文"
        );
        for bad in [
            json!({"response":"private","error":{"message":"private"}}),
            json!({"response":""}),
            json!({"result":"private"}),
            json!([good]),
        ] {
            let e = answer("gemini", true, bad.to_string().as_bytes(), b"private").unwrap_err();
            assert!(!e.to_string().contains("private"));
        }
        assert!(
            answer(
                "gemini",
                false,
                br#"{"error":{"message":"RESOURCE_EXHAUSTED"}}"#,
                b""
            )
            .unwrap_err()
            .to_string()
            .contains("额度")
        );
        assert!(
            answer("gemini", false, b"", b"Please set an Auth method")
                .unwrap_err()
                .to_string()
                .contains("登录 Gemini CLI")
        );
    }
    #[test]
    fn workbuddy_accepts_only_a_final_success() {
        let result =
            json!({"type":"result","is_error":false,"subtype":"success","result":"只有正文"});
        let transcript = json!([{"role":"user","content":"原始提示"},result]);
        let with_notice = format!("Warning: client update available\n{transcript}\n");
        assert_eq!(
            answer("codebuddy", true, with_notice.as_bytes(), b"").unwrap(),
            "只有正文"
        );
        for v in [result.clone(), transcript] {
            assert_eq!(
                answer("codebuddy", true, &serde_json::to_vec(&v).unwrap(), b"").unwrap(),
                "只有正文"
            );
        }
        for v in [
            json!([result,{"type":"message"}]),
            json!({"type":"result","is_error":true,"subtype":"error","result":"private data"}),
            json!("unfinished"),
        ] {
            assert!(
                !answer(
                    "codebuddy",
                    true,
                    &serde_json::to_vec(&v).unwrap(),
                    b"private data"
                )
                .unwrap_err()
                .to_string()
                .contains("private data")
            );
        }
        assert!(
            answer("codebuddy", false, b"", b"Authentication required")
                .unwrap_err()
                .to_string()
                .contains("/login")
        );
    }
    #[test]
    fn workbuddy_classifies_failures_without_exposing_private_text() {
        for (msg, hint) in [
            ("model_not_found", "模型不可用"),
            ("context_length_exceeded", "上下文"),
            ("error_max_turns", "轮次"),
            ("ECONNRESET", "网络"),
            ("node: No such file or directory", "Node.js"),
        ] {
            let result = json!({"type":"result","is_error":true,"subtype":msg,"result":"private"});
            let err = answer("codebuddy", false, result.to_string().as_bytes(), b"")
                .unwrap_err()
                .to_string();
            assert!(err.contains(hint) && !err.contains("private"), "{err}");
        }
    }
    #[test]
    fn dsh_diagnostics_do_not_conflate_components_and_credentials() {
        let error = |msg: &str| {
            answer("dsh", false, b"", msg.as_bytes())
                .unwrap_err()
                .to_string()
        };
        let missing = error("deepseek-official: No API key. private-marker");
        assert!(missing.contains(DSH_ACCOUNT_MODEL) && !missing.contains("private-marker"));
        assert!(error("HTTP 401 Unauthorized").contains("认证失败"));
        assert!(error("credentials plugin failed").contains("headless"));
        assert!(error("credential fetch failed").contains("网络"));
        assert!(error("unknown model").contains("模型不可用"));
        assert!(answer("dsh", false, b"valid-looking reply", b"warning").is_err());
    }

    #[test]
    fn dsh_overlays_only_an_explicit_model() {
        assert!(!dsh_patch("").contains("agent-default-model"));
        assert!(dsh_patch("deepseek-flash").contains("provider: 'deepseek-official'"));
        assert!(dsh_patch("custom/test").contains("provider: 'custom'\n    model: 'test'"));
        for bad in ["/test", "test/", "a'\nkey: value", "--flag"] {
            assert!(validate("dsh", bad).is_err());
        }
    }
    #[test]
    fn dsh_account_mode_reuses_desktop_auth_components_but_keeps_other_routes() {
        assert!(validate("dsh", DSH_ACCOUNT_MODEL).is_ok());
        assert!(is_dsh_account(DSH_ACCOUNT_MODEL));
        assert!(!is_dsh_account("deepseek-flash"));
        assert!(!is_dsh_account("custom/deepseek-account"));

        let patch = dsh_patch(DSH_ACCOUNT_MODEL);
        for id in ["credentials", "authorization", "deepseek-account"] {
            assert!(patch.contains(&format!("- id: {id}\n")), "{id}");
        }
        for name in [
            "@deepseek-ai/dsh-credentials-local",
            "@deepseek-ai/dsh-authorization",
            "@deepseek-ai/dsh-deepseek-account",
        ] {
            assert!(patch.contains(name), "{name}");
        }
        for tool in [
            "tool-fs",
            "tool-bash",
            "tool-web",
            "mcp-resources",
            "session-title-llm",
        ] {
            assert!(
                patch.contains(&format!("- id: {tool}\n  disabled: true\n")),
                "{tool}"
            );
        }
        assert!(patch.contains("provider: 'deepseek-account'\n    model: 'deepseek-flash'"));
        assert!(!patch.to_lowercase().contains("api_key"));

        assert!(!dsh_patch("").contains("deepseek-account"));
        let official = dsh_patch("deepseek-flash");
        assert!(official.contains("provider: 'deepseek-official'"));
        assert!(!official.contains("deepseek-account"));
        let custom = dsh_patch("custom/test");
        assert!(custom.contains("provider: 'custom'\n    model: 'test'"));
        assert!(!custom.contains("deepseek-account"));
    }
}
