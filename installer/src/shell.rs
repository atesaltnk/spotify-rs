//! Shell tasks (COM): creating shortcuts (.lnk) and the folder picker.

use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile,
        },
        UI::{
            Shell::{
                FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, IShellLinkW,
                SHCNE_ASSOCCHANGED, SHCNE_UPDATEITEM, SHCNF_FLUSH, SHCNF_IDLIST, SHCNF_PATHW, SHChangeNotify,
                SHCreateItemFromParsingName, SIGDN_FILESYSPATH, ShellLink,
            },
            WindowsAndMessaging::GetForegroundWindow,
        },
    },
    core::{HSTRING, Interface},
};

/// Initializes COM (single-threaded apartment) on this thread; does nothing if it is already initialized.
pub fn init() {
    // SAFETY: only initializes COM; the return code (already initialized etc.) doesn't matter.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

/// Writes a shortcut at `link` that opens `target` (its icon is the exe's own icon).
pub fn create_link(link: &Path, target: &Path, workdir: &Path, desc: &str) -> windows::core::Result<()> {
    // SAFETY: the COM objects are used only inside this function, in an initialized apartment.
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        sl.SetPath(&HSTRING::from(target.as_os_str()))?;
        sl.SetWorkingDirectory(&HSTRING::from(workdir.as_os_str()))?;
        sl.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        sl.SetDescription(&HSTRING::from(desc))?;
        let file: IPersistFile = sl.cast()?;
        file.Save(&HSTRING::from(link.as_os_str()), true.into())?;
    }
    Ok(())
}

/// Tells the shell the files changed, which refreshes the Windows icon cache. Otherwise a shortcut
/// pinned to the taskbar keeps showing the old icon even after the exe at the same path got a new one.
pub fn refresh_icons(paths: &[&Path]) {
    // SAFETY: the paths are null-terminated UTF-16 buffers that live for the whole function; with
    // SHCNF_FLUSH the call doesn't return before the notification is processed.
    unsafe {
        for p in paths {
            let w: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW | SHCNF_FLUSH, Some(w.as_ptr().cast()), None);
        }
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST | SHCNF_FLUSH, None, None);
    }
}

/// The Windows folder picker; opens at `start` (or its first existing parent folder).
pub fn pick_folder(start: &Path) -> Option<PathBuf> {
    // SAFETY: the COM objects are used only inside this function, on the UI thread; the returned
    // string is freed with CoTaskMemFree.
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dlg.GetOptions().ok()?;
        dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dlg.SetTitle(&HSTRING::from(crate::lang::t("spotify-rs'in kurulacağı klasörü seç", "Choose the folder to install spotify-rs in")));
        let mut p = Some(start);
        while let Some(dir) = p {
            if dir.is_dir() {
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None) {
                    let _ = dlg.SetFolder(&item);
                }
                break;
            }
            p = dir.parent();
        }
        dlg.Show(Some(GetForegroundWindow())).ok()?;
        let item = dlg.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let out = name.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(name.0 as *const _));
        out
    }
}
