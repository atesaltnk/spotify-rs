//! spotify-rs setup wizard.
//!
//! The app exe sits compressed inside this file (build.rs). No administrator rights needed:
//! installs to `%LOCALAPPDATA%\Programs\spotify-rs`, adds Start menu and desktop shortcuts,
//! writes an uninstall entry to Settings > Apps (the app itself does the uninstall:
//! `spotify-rs.exe --uninstall`).
//!
//! Command line:
//! - (none)                the wizard
//! - `--update --pid N`     update started by the app: installs once N exits, then reopens the app
//! - `--dir PATH`           install folder (otherwise the registered install, otherwise the default)
//! - `--silent`             install without a window (also works together with `--update`)
//! - `--no-launch`          don't open the app after a silent update

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../../src/lang.rs"]
#[macro_use]
mod lang;
#[path = "../../src/setupkit.rs"]
mod setupkit;
#[path = "../../src/winicon.rs"]
mod winicon;

mod debug;
mod shell;

use setupkit::Registration;
use slint::ComponentHandle;
use std::{
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

slint::include_modules!();

const VERSION: &str = env!("SPOTIFY_RS_VERSION");
static PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.bin"));
const PAYLOAD_SIZE: &str = env!("SPOTIFY_RS_PAYLOAD_SIZE");
const FONT_LICENSE: &[u8] = include_bytes!("../../ui/fonts/OFL.txt");

#[derive(Default)]
struct Args {
    update: bool,
    silent: bool,
    no_launch: bool,
    wait_pid: Option<u32>,
    dir: Option<PathBuf>,
    /// Language of the app that started the update ("tr" or "en").
    lang: Option<String>,
}

fn args() -> Args {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--update" => a.update = true,
            "--silent" => a.silent = true,
            "--no-launch" => a.no_launch = true,
            "--pid" => a.wait_pid = it.next().and_then(|v| v.parse().ok()),
            "--dir" => a.dir = it.next().map(PathBuf::from),
            "--lang" => a.lang = it.next(),
            _ => {}
        }
    }
    a
}

#[derive(Clone)]
struct Plan {
    dir: PathBuf,
    desktop: bool,
    start_menu: bool,
    /// Updates leave the shortcuts alone (if the user deleted them, they stay deleted).
    shortcuts: bool,
    wait_pid: Option<u32>,
}

/// `%TEMP%\spotify-rs-setup.log`: the only trace of silent installs and updates.
fn log(msg: &str) {
    let path = std::env::temp_dir().join("spotify-rs-setup.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{VERSION}] {msg}");
    }
}

fn main() {
    shell::init();
    let a = args();
    // That of the app if it says so or if it was used before, otherwise that of Windows.
    lang::set(match a.lang.as_deref() {
        Some(l) => l == "en",
        None => {
            let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
            lang::wanted(std::fs::read_to_string(base.join(setupkit::APP).join("settings.json")).ok().as_deref())
        }
    });
    let installed = setupkit::installed();
    let dir = a
        .dir
        .clone()
        .or_else(|| installed.as_ref().map(|i| i.dir.clone()))
        .unwrap_or_else(setupkit::default_install_dir);
    log(&format!("started: update={} silent={} folder={}", a.update, a.silent, dir.display()));

    if a.silent {
        let first = installed.is_none();
        let plan = Plan {
            dir,
            desktop: if first { true } else { setupkit::desktop_link().is_some_and(|l| l.exists()) },
            start_menu: true,
            shortcuts: !a.update,
            wait_pid: a.wait_pid,
        };
        let r = install(&plan, &|_, s| log(s));
        match &r {
            Ok(()) => log("install finished"),
            Err(e) => log(&format!("ERROR: {e}")),
        }
        if r.is_ok() && a.update && !a.no_launch {
            launch(&plan.dir);
        }
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    }

    if let Err(e) = run_ui(a, installed, dir) {
        log(&format!("could not open the window: {e}"));
    }
}

fn run_ui(a: Args, installed: Option<setupkit::Installed>, dir: PathBuf) -> Result<(), slint::PlatformError> {
    let ui = SetupWindow::new()?;
    lang::show();
    let mode = if a.update {
        "update"
    } else if installed.is_some() {
        "reinstall"
    } else {
        "install"
    };
    ui.set_mode(mode.into());
    ui.set_version(VERSION.into());
    ui.set_old_version(installed.as_ref().map(|i| i.version.clone()).unwrap_or_default().into());
    ui.set_dir(dir.display().to_string().into());
    if installed.is_some() {
        // On reinstall, existing shortcuts are kept and missing ones are not forced back.
        ui.set_desktop(setupkit::desktop_link().is_some_and(|l| l.exists()));
        ui.set_start_menu(setupkit::start_menu_link().is_some_and(|l| l.exists()));
    }
    ui.set_running(!setupkit::running(None).is_empty());

    let update = a.update;
    let wait_pid = a.wait_pid;
    ui.on_install({
        let w = ui.as_weak();
        move || {
            let Some(ui) = w.upgrade() else { return };
            let plan = Plan {
                dir: PathBuf::from(ui.get_dir().as_str()),
                desktop: ui.get_desktop(),
                start_menu: ui.get_start_menu(),
                shortcuts: !update,
                wait_pid,
            };
            ui.set_progress(0.0);
            ui.set_status(lang::t("Hazırlanıyor…", "Getting ready…").into());
            ui.set_page("progress".into());
            let w = w.clone();
            std::thread::spawn(move || {
                shell::init();
                let report = |p: f32, s: &str| {
                    log(s);
                    let s = s.to_string();
                    let _ = w.upgrade_in_event_loop(move |ui| {
                        ui.set_progress(p);
                        ui.set_status(s.into());
                    });
                };
                let r = install(&plan, &report);
                if let Err(e) = &r {
                    log(&format!("ERROR: {e}"));
                }
                let _ = w.upgrade_in_event_loop(move |ui| match r {
                    Ok(()) if update => {
                        launch(&plan.dir);
                        let _ = slint::quit_event_loop();
                    }
                    Ok(()) => ui.set_page("done".into()),
                    Err(e) => {
                        ui.set_error(e.into());
                        ui.set_page("error".into());
                    }
                });
            });
        }
    });
    ui.on_browse({
        let w = ui.as_weak();
        move || {
            let Some(ui) = w.upgrade() else { return };
            let current = PathBuf::from(ui.get_dir().as_str());
            if let Some(mut p) = shell::pick_folder(&current) {
                // Our own folder is created inside the chosen folder (so files don't spill onto the desktop).
                if !p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(setupkit::APP)) {
                    p.push(setupkit::APP);
                }
                ui.set_dir(p.display().to_string().into());
            }
        }
    });
    ui.on_finish({
        let w = ui.as_weak();
        move || {
            if let Some(ui) = w.upgrade() {
                if ui.get_launch() {
                    launch(Path::new(ui.get_dir().as_str()));
                }
            }
            let _ = slint::quit_event_loop();
        }
    });
    ui.on_cancel(|| {
        let _ = slint::quit_event_loop();
    });

    if update {
        ui.invoke_install();
    }

    // Window icon (from the multi-size icon in the exe, as in the app).
    let icon_timer = Rc::new(slint::Timer::default());
    {
        let me = Rc::downgrade(&icon_timer);
        let mut tries = 0u32;
        icon_timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
            tries += 1;
            if winicon::apply() || tries >= 50 {
                if let Some(t) = me.upgrade() {
                    t.stop();
                }
            }
        });
    }
    let _debug = std::env::var_os("SPOTIFY_RS_SETUP_DEBUG").map(|d| debug::start(&ui, PathBuf::from(d)));

    ui.run()
}

/// Puts the new exe in place; the folder is never left without an exe. First it moves the file
/// directly (over the old exe if that is not running). If that fails (the old exe is still running
/// or a virus scanner holds the new file), it renames the old one and retries a few times; if it
/// still fails, it puts the old one back.
fn replace_exe(dir: &Path, new: &Path, exe: &Path) -> Result<(), String> {
    if std::fs::rename(new, exe).is_ok() {
        return Ok(());
    }
    let mut old = None;
    if exe.exists() {
        // A running exe can't be deleted but can be renamed; the app deletes it later.
        let mut o = dir.join(setupkit::OLD_EXE);
        if o.exists() && std::fs::remove_file(&o).is_err() {
            o = dir.join(format!("spotify-rs.old-{}.exe", std::process::id()));
        }
        std::fs::rename(exe, &o).map_err(|e| {
            tr!("Eski sürüm değiştirilemedi: {} ({e})", "The old version couldn't be replaced: {} ({e})", exe.display())
        })?;
        old = Some(o);
    }
    let mut last = None;
    for _ in 0..10 {
        match std::fs::rename(new, exe) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if let Some(o) = old {
        let _ = std::fs::rename(&o, exe);
    }
    let e = last.map(|e| e.to_string()).unwrap_or_default();
    Err(tr!("Dosya yerine konamadı: {} ({e})", "The file couldn't be put in place: {} ({e})", exe.display()))
}

fn install(p: &Plan, report: &dyn Fn(f32, &str)) -> Result<(), String> {
    // Keep each step visible briefly: installing takes less than a second.
    let step = |v: f32, s: &str| {
        report(v, s);
        std::thread::sleep(Duration::from_millis(180));
    };
    // The app that started the update is expected to exit on its own. The process id is used only
    // while it still belongs to spotify-rs.exe: Windows can give an exited process's id to another
    // process (e.g. when "Try again" is pressed minutes later). If it doesn't exit, the next step closes it.
    if let Some(pid) = p.wait_pid.filter(|pid| setupkit::running(None).contains(pid)) {
        step(0.05, lang::t("spotify-rs'in kapanması bekleniyor…", "Waiting for spotify-rs to close…"));
        setupkit::wait_exit(pid, Duration::from_secs(20));
    }
    // Every copy still open is closed: two copies can't use the same player profile.
    let others = setupkit::running(None);
    if !others.is_empty() {
        step(0.08, lang::t("spotify-rs kapatılıyor…", "Closing spotify-rs…"));
        if !setupkit::close_and_wait(&others, Duration::from_secs(10)) {
            return Err(lang::t(
                "spotify-rs kapatılamadı. Uygulamayı kapatıp tekrar dene.",
                "spotify-rs couldn't be closed. Close the app and try again.",
            )
            .into());
        }
    }

    step(0.15, lang::t("Dosyalar açılıyor…", "Unpacking the files…"));
    let size: usize = PAYLOAD_SIZE.parse().unwrap_or(0);
    let data = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(PAYLOAD, size).map_err(|e| {
        tr!(
            "Kurulum dosyası bozuk ({:?}). Yeniden indirip dene.",
            "The setup file is damaged ({:?}). Download it again.",
            e.status
        )
    })?;
    if data.len() != size {
        return Err(lang::t(
            "Kurulum dosyası bozuk (boyut tutmuyor). Yeniden indirip dene.",
            "The setup file is damaged (its size is wrong). Download it again.",
        )
        .into());
    }

    step(0.45, lang::t("Dosyalar kopyalanıyor…", "Copying the files…"));
    let dir = &p.dir;
    std::fs::create_dir_all(dir)
        .map_err(|e| tr!("Klasör oluşturulamadı: {} ({e})", "The folder couldn't be created: {} ({e})", dir.display()))?;
    let exe = dir.join(setupkit::EXE);
    let new = dir.join("spotify-rs.exe.new");
    std::fs::write(&new, &data)
        .map_err(|e| tr!("Dosya yazılamadı: {} ({e})", "The file couldn't be written: {} ({e})", new.display()))?;
    replace_exe(dir, &new, &exe)?;
    let lic = dir.join("licenses");
    let _ = std::fs::create_dir_all(&lic);
    let _ = std::fs::write(lic.join("Figtree-OFL.txt"), FONT_LICENSE);

    if p.shortcuts {
        step(0.75, lang::t("Kısayollar oluşturuluyor…", "Creating the shortcuts…"));
        for (want, link) in [(p.start_menu, setupkit::start_menu_link()), (p.desktop, setupkit::desktop_link())] {
            let Some(link) = link else { continue };
            if want {
                if let Some(parent) = link.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                shell::create_link(&link, &exe, dir, "spotify-rs").map_err(|e| {
                    tr!("Kısayol oluşturulamadı: {} ({e})", "The shortcut couldn't be created: {} ({e})", link.display())
                })?;
            } else {
                let _ = std::fs::remove_file(&link);
            }
        }
    }

    step(0.9, lang::t("Uygulamalar listesine ekleniyor…", "Adding it to the list of apps…"));
    let size_kb = (data.len() / 1024) as u32 + 64;
    setupkit::register(&Registration { dir, version: VERSION, size_kb })?;
    // The icon may have changed: make the taskbar pin and the other shortcuts show the new one.
    let mut links: Vec<PathBuf> = [setupkit::start_menu_link(), setupkit::desktop_link()].into_iter().flatten().collect();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        links.push(PathBuf::from(appdata).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\spotify-rs.lnk"));
    }
    let mut paths: Vec<&Path> = vec![&exe];
    paths.extend(links.iter().filter(|l| l.exists()).map(|l| l.as_path()));
    shell::refresh_icons(&paths);
    report(1.0, lang::t("Tamamlandı", "Done"));
    std::thread::sleep(Duration::from_millis(300));
    Ok(())
}

fn launch(dir: &Path) {
    let exe = dir.join(setupkit::EXE);
    let spawn = |flags: u32| {
        let mut c = std::process::Command::new(&exe);
        c.current_dir(dir).env_remove("SPOTIFY_RS_SETUP_DEBUG");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(flags);
        }
        c.spawn()
    };
    // If the wizard runs in a job object, the app must not close with it (opens normally if that isn't allowed).
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    match spawn(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| spawn(0)) {
        Ok(_) => log("app launched"),
        Err(e) => log(&format!("could not launch the app: {e}")),
    }
}
