use anyhow::{Context, Result};
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

pub fn home() -> Option<PathBuf> {
    env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}
pub fn config() -> Result<PathBuf> {
    let base = home().context("缺少用户主目录")?;
    #[cfg(windows)]
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| base.join("AppData/Local"));
    #[cfg(not(windows))]
    let base = base.join("Library/Application Support");
    Ok(base.join("Forge Studio"))
}
pub fn sibling(name: &str) -> Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name(format!("{name}{}", env::consts::EXE_SUFFIX)))
}
pub fn background(path: impl AsRef<OsStr>) -> Command {
    let cmd = Command::new(path);
    #[cfg(windows)]
    let cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = cmd;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        cmd
    };
    cmd
}
pub fn open(path: &str) -> Result<()> {
    #[cfg(windows)]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let wide: Vec<_> = path.encode_utf16().chain([0]).collect();
        let r = unsafe {
            ShellExecuteW(
                null_mut(),
                null(),
                wide.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        anyhow::ensure!(r as isize > 32, "无法打开目标");
    }
    #[cfg(not(windows))]
    Command::new("/usr/bin/open").arg(path).spawn()?;
    Ok(())
}

#[cfg(not(windows))]
fn terminal_script(path: &Path, workspace: &Path) -> Result<tempfile::TempPath> {
    use std::{io::Write, os::unix::fs::PermissionsExt};
    fn quote(path: &Path) -> Result<String> {
        Ok(format!(
            "'{}'",
            path.to_str()
                .context("终端路径编码异常")?
                .replace('\'', "'\\''")
        ))
    }
    let mut file = tempfile::Builder::new()
        .prefix("forge-login-")
        .suffix(".command")
        .tempfile()?;
    writeln!(file, "#!/bin/sh")?;
    writeln!(file, r#"/bin/rm -f -- "$0""#)?;
    writeln!(file, "workspace={}", quote(workspace)?)?;
    writeln!(
        file,
        r#"cd -P -- "$workspace" && [ "$PWD" = "$workspace" ] || {{
    echo '工作区已变化，登录已取消。请在叙炉中重新绑定工作区。' >&2
    exit 1
}}"#
    )?;
    writeln!(file, "exec {}", quote(path)?)?;
    file.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o700))?;
    Ok(file.into_temp_path())
}

pub fn terminal(path: &Path, workspace: &Path) -> Result<()> {
    anyhow::ensure!(
        path.is_absolute() && workspace.is_dir() && workspace.canonicalize()? == workspace,
        "工作区已变化，请重新绑定"
    );
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        Command::new(path)
            .current_dir(workspace)
            .env("PWD", workspace)
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE)
            .spawn()?;
    }
    #[cfg(not(windows))]
    {
        // Terminal starts its own login shell, ignoring the cwd of /usr/bin/open.
        // Hand it a private, self-removing launcher instead of the CLI itself.
        let mut script = terminal_script(path, workspace)?;
        let status = Command::new("/usr/bin/open")
            .args(["-a", "Terminal"])
            .arg(&script)
            .status()?;
        anyhow::ensure!(status.success(), "无法打开登录终端");
        script.disable_cleanup(true);
    }
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn terminal_launches_in_the_exact_workspace_or_stops() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().canonicalize()?;
        let workspace = home.join("我的书 '$(touch injected)' $HOME");
        let clients = home.join("作者's CLI");
        fs::create_dir(&workspace)?;
        fs::create_dir(&clients)?;
        for cli in ["codebuddy", "gemini"] {
            let path = clients.join(cli);
            fs::write(&path, "#!/bin/sh\npwd -P\nprintf '%s' \"$PWD\"\n")?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
            let script = terminal_script(&path, &workspace)?;
            let output = Command::new(&script).current_dir(&home).output()?;
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let cwd = workspace.display();
            assert_eq!(String::from_utf8(output.stdout)?, format!("{cwd}\n{cwd}"));
            assert!(!script.exists());
            assert!(!home.join("injected").exists());
            assert!(fs::read_dir(&workspace)?.next().is_none());
        }
        let script = terminal_script(&clients.join("codebuddy"), &workspace)?;
        fs::remove_dir(&workspace)?;
        let output = Command::new(&script).current_dir(&home).output()?;
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!script.exists());
        Ok(())
    }
}
