//! Per-user Windows setup. The release asset is the application itself.
use anyhow::{Context, Result};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use windows::{
    Win32::{
        System::Com::*,
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{HSTRING, Interface},
};
pub const ASSET: &str = "Agent-OS-Setup.exe";

pub fn installed_path() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("Missing LocalAppData")?)
            .join("Programs")
            .join("Agent OS")
            .join("agentos.exe"),
    )
}

fn copy_app(source: &Path, target: &Path, shortcut: &Path) -> Result<()> {
    let folder = target.parent().context("Missing installation folder")?;
    fs::create_dir_all(folder)?;
    fs::create_dir_all(shortcut.parent().context("Missing Start menu")?)?;
    let temp = target.with_extension(format!("{}.tmp", std::process::id()));
    fs::copy(source, &temp)?;
    if let Err(err) = fs::rename(&temp, target) {
        let _ = fs::remove_file(&temp);
        return Err(err).context("Close Agent OS and try setup again");
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| -> Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(target))?;
            link.SetWorkingDirectory(&HSTRING::from(folder))?;
            link.cast::<IPersistFile>()?
                .Save(&HSTRING::from(shortcut), true)?;
            Ok(())
        })();
        CoUninitialize();
        result
    }
}

pub fn setup(source: &Path, launch: bool) -> Result<()> {
    let target = installed_path()?;
    let shortcut = PathBuf::from(std::env::var_os("APPDATA").context("Missing AppData")?)
        .join(r"Microsoft\Windows\Start Menu\Programs\Agent OS.lnk");
    copy_app(source, &target, &shortcut)?;
    if launch {
        Command::new(&target)
            .current_dir(target.parent().unwrap())
            .creation_flags(0x08000000)
            .spawn()?;
    }
    Ok(())
}

pub fn is_setup(path: &Path) -> bool {
    path.file_name().and_then(|f| f.to_str()).is_some_and(|s| {
        s.eq_ignore_ascii_case(ASSET) || s.to_ascii_lowercase().starts_with("agent-os-setup (")
    })
}

pub fn report_error(error: &anyhow::Error) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(format!("{error:#}")),
            windows::core::w!("Agent OS setup"),
            MB_ICONERROR,
        );
    }
}

#[test]
fn install_and_replace_in_isolated_profile() -> Result<()> {
    let folder = std::env::temp_dir().join(format!("agent-os-package-{}", std::process::id()));
    fs::create_dir(&folder)?;
    let source = folder.join(ASSET);
    let target = folder.join("app").join("agentos.exe");
    let link = folder.join("Start Menu").join("Agent OS.lnk");
    for data in [b"old", b"new"] {
        fs::write(&source, data)?;
        copy_app(&source, &target, &link)?;
        assert_eq!(fs::read(&target)?, data);
        assert!(link.metadata()?.len() > 0);
    }
    fs::remove_dir_all(folder)?;
    Ok(())
}
