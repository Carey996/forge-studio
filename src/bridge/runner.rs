use super::*;
use std::{fs, process::Command};

#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub enum Runner {
    #[default]
    CodeBuddy,
    Gemini,
    Claude,
    Dsh,
}

impl Runner {
    pub const ALL: [Self; 4] = [Self::CodeBuddy, Self::Gemini, Self::Claude, Self::Dsh];
    pub fn id(self) -> &'static str {
        match self {
            Self::CodeBuddy => "codebuddy",
            Self::Gemini => "gemini",
            Self::Claude => "claude",
            Self::Dsh => "dsh",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::CodeBuddy => "CodeBuddy CLI",
            Self::Gemini => "Gemini CLI",
            Self::Claude => "Claude Code",
            Self::Dsh => "DSH Headless",
        }
    }

    pub(super) fn configure(self, cmd: &mut Command, dir: &Path, stream: bool) -> Result<()> {
        match self {
            Self::CodeBuddy | Self::Claude => {
                cmd.args([
                    "-p",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--setting-sources",
                    "project",
                    "--settings",
                    r#"{"disableAllHooks":true,"autoMemoryEnabled":false}"#,
                    "--no-session-persistence",
                    "--max-turns",
                    "1",
                    "--input-format",
                    "text",
                    "--output-format",
                    if stream { "stream-json" } else { "json" },
                ]);
                if stream {
                    cmd.args(["--verbose", "--include-partial-messages"]);
                }
                if self == Self::Claude {
                    cmd.arg("--disable-slash-commands")
                        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
                }
            }
            Self::Gemini => {
                // Workspace settings are supplemental. The separate CLI policy
                // denies tool calls even if the project settings are ignored.
                let settings = dir.join(".gemini");
                fs::create_dir(&settings)?;
                fs::write(
                    settings.join("settings.json"),
                    serde_json::to_vec(&json!({
                        "tools":{"core":[]}, "hooksConfig":{"enabled":false},
                        "context":{"fileName":"XULU_NO_CONTEXT.md","includeDirectories":[]},
                        "general":{"enableAutoUpdate":false,"enableAutoUpdateNotification":false},
                        "telemetry":{"enabled":false,"logPrompts":false}
                    }))?,
                )?;
                let deny = dir.join("text-only.toml");
                fs::write(
                    &deny,
                    "[[rule]]\ntoolName = \"*\"\ndecision = \"deny\"\npriority = 999\n",
                )?;
                cmd.env("NO_BROWSER", "true")
                    .env("GEMINI_TELEMETRY_ENABLED", "false")
                    .env("GEMINI_TELEMETRY_LOG_PROMPTS", "false")
                    .args([
                        "--extensions",
                        "none",
                        "--allowed-mcp-server-names",
                        "forge-no-mcp",
                        "--policy",
                    ])
                    .arg(deny)
                    .args([
                        "--output-format",
                        "json",
                        "--prompt",
                        "根据标准输入返回指定的 JSON，不使用工具。",
                    ]);
            }
            Self::Dsh => {
                let patch = dir.join("chapter.patch.yml");
                let mut overlay = crate::local::dsh_patch("");
                for name in [
                    "agent-instructions",
                    "skill-filesystem",
                    "attachment-local",
                    "session-persistence-jsonl",
                    "session-telemetry-otel",
                ] {
                    overlay.push_str(&format!("- id: {name}\n  disabled: true\n"));
                }
                fs::write(&patch, overlay)?;
                cmd.args(["--profile", "headless", "--patch"])
                    .arg(patch)
                    .args([
                        "--permission-mode",
                        "read-only",
                        "--approval-policy",
                        "never",
                        "-",
                    ]);
            }
        }
        Ok(())
    }
    pub(super) fn parse(self, ok: bool, out: &[u8], err: &[u8]) -> Result<String> {
        if self == Self::Claude && ok {
            let v: Value = serde_json::from_slice(out).context("Claude Code 未返回有效 JSON")?;
            ensure!(
                v["type"] == "result" && v["subtype"] == "success" && v["is_error"] == false,
                "Claude Code 未成功完成本步，请检查授权、额度或模型"
            );
            return Ok(v["result"].as_str().context("缺少最终结果")?.to_owned());
        }
        crate::local::answer(self.id(), ok, out, err)
    }
}
