mod support;
// Exercise actual installed clients without opening or changing the user's configuration.
use forge_studio::{connect::Registry, local::executable};
use std::{env, path::Path, process::Command};
#[test]
fn isolated_registration() {
    if let Ok(client) = env::var("FORGE_TEST_CLIENT") {
        let home = env::current_dir().unwrap();
        assert!(home.join("isolated-fixture").is_file());
        assert_eq!(Path::new(&env::var("HOME").unwrap()), home);
        let binary = Path::new(env!("CARGO_BIN_EXE_forge-mcp"));
        let root = home.join("测试 书库");
        support::seed(&root).unwrap();
        let mgr = Registry::new(&root, 1, &client, binary.into()).unwrap();
        let check = |op: &str, role: &str| {
            mgr.change(op, role).unwrap()["status"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(check("status", "reader"), "off");
        assert_eq!(check("connect", "reader"), "on");
        assert_eq!(check("connect", "reader"), "on");
        assert_eq!(check("connect", "writer"), "on");
        assert_eq!(check("status", "reviewer"), "off");
        let wrong = Registry::new(&root, 1, &client, env::current_exe().unwrap()).unwrap();
        assert!(wrong.change("disconnect", "writer").is_err());
        assert_eq!(check("disconnect", "reader"), "off");
        assert_eq!(check("status", "writer"), "on");
        assert_eq!(check("disconnect", "writer"), "off");
        assert!(mgr.change("connect", "admin").is_err());
        return;
    }
    for client in ["codex", "claude", "codebuddy", "gemini"] {
        let Some(cli) = executable(client) else {
            continue;
        };
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        std::fs::write(home.join("isolated-fixture"), "").unwrap();
        let result = Command::new(env::current_exe().unwrap())
            .args(["--exact", "isolated_registration"])
            .current_dir(&home)
            .env_clear()
            .env("HOME", &home)
            .env("CODEX_HOME", &home)
            .env("GEMINI_CLI_HOME", &home)
            .env("CLAUDE_CONFIG_DIR", &home)
            .env("PATH", "/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin")
            .env("FORGE_CLI_DIR", cli.parent().unwrap())
            .env("FORGE_TEST_CLIENT", client)
            .env("LANG", "en_US.UTF-8")
            .status()
            .unwrap();
        assert!(result.success(), "{client} MCP registration did not pass");
        println!("{client} 验证完成");
    }
}

#[test]
fn desktop_registration_without_cli() -> anyhow::Result<()> {
    use serde_json::{Value, json};
    use std::fs;
    if env::var_os("FORGE_TEST_DESKTOP").is_none() {
        let dir = tempfile::tempdir()?;
        let home = dir.path().canonicalize()?;
        fs::write(home.join("isolated-fixture"), "")?;
        assert!(
            Command::new(env::current_exe()?)
                .args(["--exact", "desktop_registration_without_cli"])
                .current_dir(&home)
                .env_clear()
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("FORGE_TEST_DESKTOP", "1")
                .status()?
                .success()
        );
        return Ok(());
    }
    let home = env::current_dir()?;
    assert!(home.join("isolated-fixture").is_file());
    assert_eq!(forge_studio::system::home().unwrap().canonicalize()?, home);
    let root = home.join("测试 书库");
    support::seed(&root)?;
    let binary = Path::new(env!("CARGO_BIN_EXE_forge-mcp"));
    fs::create_dir(home.join(".codebuddy"))?;
    let cli = home.join(".codebuddy/.mcp.json");
    fs::write(&cli, "untouched")?;
    for (client, folder) in [("workbuddy", ".workbuddy"), ("codebuddy-ide", ".codebuddy")] {
        let path = home.join(folder).join("mcp.json");
        let mgr = Registry::new(&root, 1, client, binary.into())?;
        let off = mgr.change("status", "writer")?;
        assert_eq!(off["status"], "off");
        assert!(!path.exists());
        let name = off["name"].as_str().unwrap();
        mgr.change("connect", "writer")?;
        let read = || serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();
        let mut doc = read();
        if client == "codebuddy-ide" {
            assert!(mgr.ide_pair("probe").is_err());
            let pair = mgr.ide_pair("connect")?;
            let bytes = fs::read(&path)?;
            assert_eq!(mgr.ide_pair("connect")?, pair);
            assert_eq!(bytes, fs::read(&path)?);
            assert_eq!(mgr.ide_pair("probe")?["verified"], true);
            let mut conflict = read();
            conflict["mcpServers"].as_object_mut().unwrap().remove(name);
            conflict["mcpServers"][pair["reviewer"]["name"].as_str().unwrap()]["disabled"] =
                json!(true);
            fs::write(&path, conflict.to_string())?;
            assert!(mgr.ide_pair("connect").is_err());
            assert!(mgr.ide_pair("disconnect").is_err());
            assert_eq!(read(), conflict);
            fs::write(&path, doc.to_string())?;
        }
        assert_eq!(
            doc["mcpServers"][name],
            json!({"type":"stdio","command":binary,"args":["--home",root.canonicalize()?,"--book","1","--role","writer"]})
        );
        doc["unrelated"] = json!([1, 2]);
        doc["mcpServers"]["other"] = json!({"url":"https://example.org"});
        fs::write(&path, doc.to_string())?;
        assert_eq!(mgr.change("connect", "reviewer")?["status"], "on");
        assert_eq!(mgr.change("disconnect", "reviewer")?["status"], "off");
        assert_eq!(read(), doc);
        for field in ["disabled", "custom", "env"] {
            let mut conflict = doc.clone();
            conflict["mcpServers"][name][field] = json!(true);
            fs::write(&path, conflict.to_string())?;
            assert_eq!(mgr.change("status", "writer")?["status"], "conflict");
            for op in ["connect", "disconnect"] {
                assert!(mgr.change(op, "writer").is_err());
            }
            assert_eq!(read(), conflict);
        }
        doc["disabledMcpServers"] = json!([name]);
        fs::write(&path, doc.to_string())?;
        assert!(mgr.change("disconnect", "writer").is_err());
        for bad in [
            "{",
            "null",
            r#"{"mcpServers":[]}"#,
            r#"{"mcpServers":{"x":1},"mcpServers":{}}"#,
        ] {
            fs::write(&path, bad)?;
            assert!(mgr.change("connect", "writer").is_err());
            assert_eq!(fs::read_to_string(&path)?, bad);
        }
        #[cfg(unix)]
        {
            fs::remove_file(&path)?;
            std::os::unix::fs::symlink(&cli, &path)?;
            assert!(mgr.change("connect", "writer").is_err());
        }
        assert_eq!(fs::read_to_string(&cli)?, "untouched");
    }
    Ok(())
}
