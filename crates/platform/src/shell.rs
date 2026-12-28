//! Windows Explorer: shortcuts and change notifications.

use anyhow::Result;
use std::path::Path;

/// What a `.lnk` file starts. Its icon is the first icon of the target.
pub struct Shortcut<'a> {
    pub target: &'a Path,
    pub args: &'a str,
    pub working_dir: &'a Path,
    pub description: &'a str,
}

#[cfg(windows)]
mod inner {
    use super::Shortcut;
    use crate::paths::plain_path;
    use anyhow::{Context, Result};
    use std::path::Path;
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        IShellLinkW, SHChangeNotify, ShellLink, SHCNE_UPDATEDIR, SHCNF_PATHW,
    };

    pub fn create_shortcut(lnk: &Path, shortcut: &Shortcut) -> Result<()> {
        if let Some(parent) = lnk.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let target = HSTRING::from(plain_path(shortcut.target).as_os_str());
        let working_dir = HSTRING::from(plain_path(shortcut.working_dir).as_os_str());
        // SAFETY: COM is initialized on this thread first (an error means that it
        // already is), and every string outlives the call that reads it.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .context("CoCreateInstance(ShellLink) failed")?;
            link.SetPath(&target)?;
            link.SetArguments(&HSTRING::from(shortcut.args))?;
            link.SetWorkingDirectory(&working_dir)?;
            link.SetDescription(&HSTRING::from(shortcut.description))?;
            link.SetIconLocation(&target, 0)?;
            link.cast::<IPersistFile>()?
                .Save(&HSTRING::from(lnk.as_os_str()), true)
                .with_context(|| format!("saving shortcut {} failed", lnk.display()))
        }
    }

    pub fn notify_shell(path: &Path) {
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: with SHCNF_PATHW the first item is a NUL-terminated path.
        unsafe {
            SHChangeNotify(
                SHCNE_UPDATEDIR,
                SHCNF_PATHW,
                Some(path.as_ptr().cast()),
                None,
            )
        };
    }
}

#[cfg(not(windows))]
mod inner {
    use super::Shortcut;
    use anyhow::{bail, Result};
    use std::path::Path;

    pub fn create_shortcut(_lnk: &Path, _shortcut: &Shortcut) -> Result<()> {
        bail!("shortcuts are only available on Windows")
    }

    pub fn notify_shell(_path: &Path) {}
}

/// Write the shortcut file *lnk* and create its folder.
pub fn create_shortcut(lnk: &Path, shortcut: &Shortcut) -> Result<()> {
    inner::create_shortcut(lnk, shortcut)
}

/// Tell the shell that a folder changed, so that the Start Menu rescans it.
/// Without this the shortcuts sit on disk but the menu keeps its cached list.
pub fn notify_shell(path: &Path) {
    inner::notify_shell(path)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_holds_its_target_and_arguments() {
        let dir = std::env::temp_dir().join(format!("soundmini-lnk-{}", std::process::id()));
        let exe = std::env::current_exe().unwrap();
        let lnk = dir.join("group").join("Test.lnk");
        let shortcut = Shortcut {
            target: &exe,
            args: "uninstall --yes",
            working_dir: &dir,
            description: "About",
        };
        create_shortcut(&lnk, &shortcut).unwrap();
        let bytes = std::fs::read(&lnk).unwrap();
        let name = exe.file_name().unwrap().to_string_lossy();
        for text in [&*name, "uninstall --yes", "About"] {
            let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            assert!(bytes.windows(text.len()).any(|w| w == text));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
