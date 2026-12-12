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
