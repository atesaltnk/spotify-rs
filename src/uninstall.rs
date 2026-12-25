//! `spotify-rs.exe --uninstall [--silent]`: "Uninstall" in Settings > Apps runs this.
//! Deletes the shortcuts and the uninstall entry and closes open copies; from the install folder it
//! deletes only our own files (and the folder if it ends up empty). Sign-in data and settings are
//! deleted only if the user wants; `--silent` never asks and leaves them alone.

use crate::{lang, setupkit};
use std::{path::Path, time::Duration};

pub fn run(silent: bool) {
    dpi_aware();
    if !silent && !ask(lang::t("spotify-rs bilgisayarından kaldırılsın mı?", "Remove spotify-rs from your computer?"), false)
    {
        return;
    }
    let others = setupkit::running(None);
    if !others.is_empty() {
        setupkit::close_and_wait(&others, Duration::from_secs(10));
    }
    let wipe = !silent
        && ask(
            lang::t(
                "Giriş bilgilerin ve ayarların da silinsin mi?\n\nHayır dersen spotify-rs'i yeniden kurduğunda oturumun açık olur.",
                "Delete your login and your settings too?\n\nIf you choose No, you will still be logged in when you install spotify-rs again.",
            ),
            true,
        );

    for link in [setupkit::start_menu_link(), setupkit::desktop_link()].into_iter().flatten() {
        let _ = std::fs::remove_file(link);
    }
    let registered = setupkit::installed().map(|i| i.dir);
    setupkit::unregister();
    if wipe {
        for var in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                let _ = std::fs::remove_dir_all(Path::new(&base).join(setupkit::APP));
            }
        }
    }
    // The message box comes before the delete command: while the box is open this exe is running and
    // can't be deleted, and the command waits only ~2 s. Once the box closes, the process ends right away.
    if !silent {
        info(lang::t("spotify-rs kaldırıldı.", "spotify-rs was removed."));
    }
    // Files are deleted only when running from the registered install folder (e.g. not a development build).
    let exe = std::env::current_exe().ok();
    if let (Some(dir), Some(reg)) = (exe.as_deref().and_then(Path::parent), registered.as_deref()) {
        if same_dir(dir, reg) {
            delete_after_exit(dir);
        }
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    n(a) == n(b)
}

/// Once this process has exited (a running exe can't be deleted), deletes our own files and the
/// folders left empty. Runs `rmdir` without /s: if other files are there, the folder is left alone.
fn delete_after_exit(dir: &Path) {
    let d = dir.display().to_string();
    let line = format!(
        "/d /c \"ping -n 3 127.0.0.1 >nul & del /f /q \"{d}\\spotify-rs.exe\" \"{d}\\spotify-rs.old*.exe\" \"{d}\\spotify-rs.exe.new\" \"{d}\\licenses\\Figtree-OFL.txt\" & rmdir \"{d}\\licenses\" & rmdir \"{d}\"\""
    );
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let spawn = |flags: u32| {
            std::process::Command::new("cmd.exe")
                .raw_arg(&line)
                .current_dir(std::env::temp_dir())
                .creation_flags(flags)
                .spawn()
        };
        let _ = spawn(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| spawn(CREATE_NO_WINDOW));
    }
    #[cfg(not(windows))]
    let _ = line;
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, flags: u32) -> i32;
        pub fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
    }
}

fn dpi_aware() {
    #[cfg(windows)]
    // SAFETY: only sets the process DPI mode (-4: per-monitor v2); failure doesn't matter.
    unsafe {
        win::SetProcessDpiAwarenessContext(-4);
    }
}

fn message(text: &str, flags: u32) -> i32 {
    #[cfg(windows)]
    {
        let (t, c) = (setupkit::wide(text), setupkit::wide("spotify-rs"));
        // SAFETY: the strings live for the whole call and are null-terminated.
        unsafe { win::MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), flags) }
    }
    #[cfg(not(windows))]
    {
        let _ = (text, flags);
        0
    }
}

/// Yes/No question; with `no_default`, No is selected.
fn ask(text: &str, no_default: bool) -> bool {
    const MB_YESNO: u32 = 0x4;
    const MB_ICONQUESTION: u32 = 0x20;
    const MB_DEFBUTTON2: u32 = 0x100;
    const MB_SETFOREGROUND: u32 = 0x1_0000;
    const IDYES: i32 = 6;
    let flags = MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND | if no_default { MB_DEFBUTTON2 } else { 0 };
    message(text, flags) == IDYES
}

fn info(text: &str) {
    const MB_ICONINFORMATION: u32 = 0x40;
    const MB_SETFOREGROUND: u32 = 0x1_0000;
    message(text, MB_ICONINFORMATION | MB_SETFOREGROUND);
}
