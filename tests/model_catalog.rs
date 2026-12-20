#![cfg(feature = "pipeline")]
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::{Command, Stdio},
};

fn catalog(dir: &std::path::Path, source: &str, input: Value) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_forge-pipeline"))
        .args(["models", source])
        .env("FORGE_CLI_DIR", dir)
        .env("CODEX_HOME", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    write!(child.stdin.take().unwrap(), "{input}").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn codex_excludes_hidden_models_and_private_instructions() {
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("models_cache.json"),r#"{"models":[{"slug":"write","visibility":"list","instructions":"private"},{"slug":"internal","visibility":"hide"}]}"#).unwrap();
    let list = catalog(t.path(), "codex", Value::Null);
    assert_eq!(list["ids"], json!(["write"]));
    assert!(!list.to_string().contains("private"));
}
#[cfg(unix)]
#[test]
fn clients_list_models_without_running_a_prompt() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    let wd = t.path();
    for (name, args, out, expected) in [
        (
            "codebuddy",
            "--help",
            "  --model <model>  Currently supported: (hy4std, hy4flash-free, hy4std, --invalid)",
            vec!["hy4std", "hy4flash-free"],
        ),
        (
            "gemini",
            "models list --output-format json",
            r#"[{"modelId":"auto"},{"id":"flash"}]"#,
            vec!["auto", "flash"],
        ),
        (
            "dsh",
            "--profile headless --dump-config-schema",
            r#"{"$defs":{"config50":{"properties":{"models":{"default":[{"id":"deepseek-flash"},{"id":"deepseek-v4-pro"}]}}}}}"#,
            vec![
                "deepseek-flash",
                "deepseek-v4-pro",
                "deepseek-account/deepseek-flash",
            ],
        ),
        (
            "ollama",
            "list",
            "NAME    ID      SIZE    MODIFIED\nqwen:7b   112   7   now",
            vec!["qwen:7b"],
        ),
        (
            "claude",
            "-p --verbose --tools  --strict-mcp-config --disable-slash-commands --no-session-persistence --input-format stream-json --output-format stream-json",
            r#"{"type":"control_response","response":{"response":{"models":[{"value":"default"},{"value":"haiku"}]}}}"#,
            vec!["haiku"],
        ),
    ] {
        let file = wd.join(name);
        let check = if name == "claude" {
            r#"read -r line; case "$line" in *initialize*) ;; *) exit 1;; esac"#
        } else {
            "if read -r line; then exit 3; fi"
        };
        std::fs::write(
            &file,
            format!(
                "#!/bin/sh\n[ \"$*\" = '{args}' ] || exit 2\n{check}\nprintf '%s\\n' '{out}'\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            catalog(wd, name, Value::Null)["ids"],
            json!(expected),
            "{name}"
        );
        if name == "codebuddy" {
            assert_eq!(
                catalog(wd, "codebuddy-acp", Value::Null)["ids"],
                json!(expected)
            );
        }
    }
}
#[test]
fn api_only_requests_authenticated_model_metadata() {
    let t = tempfile::tempdir().unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://{}/custom/v1/chat/completions",
        server.local_addr().unwrap()
    );
    let remote = std::thread::spawn(move || {
        let (mut conn, _) = server.accept().unwrap();
        let lines = BufReader::new(&conn)
            .lines()
            .map_while(Result::ok)
            .take_while(|s| !s.is_empty())
            .collect::<Vec<_>>();
        assert_eq!(lines[0], "GET /custom/v1/models HTTP/1.1");
        assert!(
            lines
                .iter()
                .any(|s| s.eq_ignore_ascii_case("authorization: Bearer demo"))
        );
        let body = r#"{"data":[{"id":"vendor/author"},{"id":"bad name"},{"id":"vendor/author"}]}"#;
        write!(
            conn,
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
    });
    let list = catalog(t.path(), "api", json!({"base":url,"key":"demo"}));
    assert_eq!(list["ids"], json!(["vendor/author"]));
    remote.join().unwrap();
}

#[cfg(unix)]
#[test]
fn dsh_schema_exit_one_only_allows_known_projection_warning() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("dsh");
    let warning = json!({"level":"warning","message":"config/skillsUrls/items: transform callback validation and normalization are not executed or projected"});
    let mut schema = json!({"$defs":{"config":{"models":{"default":[{"id":"deepseek-flash"}]}}},
        "x-cordis":{"profile":"headless","complete":false,"diagnostics":[warning]}});
    let run = |data: &Value, code: i32| {
        std::fs::write(&cli, format!("#!/bin/sh\n[ \"$*\" = '--profile headless --dump-config-schema' ] || exit 9\necho private-marker >&2\nprintf '%s' '{data}'\nexit {code}\n")).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_forge-pipeline"))
            .args(["models", "dsh"])
            .env("FORGE_CLI_DIR", dir.path())
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&out.stderr).contains("private-marker"));
        out
    };
    let ok = run(&schema, 1);
    assert!(ok.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&ok.stdout).unwrap()["ids"],
        json!(["deepseek-flash", "deepseek-account/deepseek-flash"])
    );
    assert!(!run(&schema, 2).status.success());
    assert!(!run(&json!({}), 1).status.success());
    schema["x-cordis"]["diagnostics"][0]["level"] = json!("error");
    assert!(!run(&schema, 1).status.success());
    schema["x-cordis"]["diagnostics"] = json!([warning,{"level":"warning","message":"other"}]);
    assert!(!run(&schema, 1).status.success());
    schema["x-cordis"]["diagnostics"] = json!([warning]);
    schema["$defs"] = json!({});
    assert!(!run(&schema, 1).status.success());
}
