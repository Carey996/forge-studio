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
pub fn terminal(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        Command::new(path)
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE)
            .spawn()?;
    }
    #[cfg(not(windows))]
    Command::new("/usr/bin/open")
        .args(["-a", "Terminal"])
        .arg(path)
        .spawn()?;
    Ok(())
}
