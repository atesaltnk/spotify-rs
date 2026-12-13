//! Test hook (a smaller version of the app's). When started with `SPOTIFY_RS_SETUP_DEBUG=<folder>`,
//! it runs the commands in that folder's cmd.txt in order, writes the output to out.txt and leaves
//! done.txt when finished. Commands: `click x y`, `snap name.png`, `wait ms`, `state`, `quit`.
//! Screenshots are taken only from this window's own rendering.

use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    fmt::Write as _,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use crate::SetupWindow;

struct Runner {
    queue: VecDeque<String>,
    until: Option<Instant>,
    out: String,
    active: bool,
}

pub fn start(ui: &SetupWindow, dir: PathBuf) -> slint::Timer {
    let _ = std::fs::create_dir_all(&dir);
    let weak = ui.as_weak();
    let runner = RefCell::new(Runner { queue: VecDeque::new(), until: None, out: String::new(), active: false });
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(100), move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut r = runner.borrow_mut();
        if !r.active {
            let cmd = dir.join("cmd.txt");
            let Ok(text) = std::fs::read_to_string(&cmd) else { return };
            let _ = std::fs::remove_file(&cmd);
            let _ = std::fs::remove_file(dir.join("done.txt"));
            r.queue = text
                .trim_start_matches('\u{feff}')
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .collect();
            r.out.clear();
            r.active = true;
        }
        if let Some(t) = r.until {
            if Instant::now() < t {
                return;
            }
            r.until = None;
        }
        while let Some(line) = r.queue.pop_front() {
            let mut parts = line.split_whitespace();
            let cmd = parts.next().unwrap_or("");
            let args: Vec<&str> = parts.collect();
            let out = match cmd {
                "click" => match (args.first().and_then(|v| v.parse::<f32>().ok()), args.get(1).and_then(|v| v.parse::<f32>().ok())) {
                    (Some(x), Some(y)) => {
                        let p = LogicalPosition::new(x, y);
                        let w = ui.window();
                        w.dispatch_event(WindowEvent::PointerMoved { position: p });
                        w.dispatch_event(WindowEvent::PointerPressed { position: p, button: PointerEventButton::Left });
                        w.dispatch_event(WindowEvent::PointerReleased { position: p, button: PointerEventButton::Left });
                        "ok".to_string()
                    }
                    _ => "usage: click x y".to_string(),
                },
                "snap" => snap(&ui, &dir, args.first().copied().unwrap_or("snap.png")),
                "wait" => {
                    let ms = args.first().and_then(|v| v.parse().ok()).unwrap_or(500);
                    r.until = Some(Instant::now() + Duration::from_millis(ms));
                    let _ = writeln!(r.out, "> {line}");
                    return;
                }
                "state" => format!(
                    "page={} mode={} version={} old={} dir={} desktop={} start-menu={} launch={} running={} progress={:.2} status={:?} error={:?}",
                    ui.get_page(),
                    ui.get_mode(),
                    ui.get_version(),
                    ui.get_old_version(),
                    ui.get_dir(),
                    ui.get_desktop(),
                    ui.get_start_menu(),
                    ui.get_launch(),
                    ui.get_running(),
                    ui.get_progress(),
                    ui.get_status(),
                    ui.get_error()
                ),
                "quit" => {
                    let _ = writeln!(r.out, "> quit");
                    let _ = std::fs::write(dir.join("out.txt"), &r.out);
                    let _ = std::fs::write(dir.join("done.txt"), "ok");
                    r.active = false;
                    let _ = slint::quit_event_loop();
                    return;
                }
                _ => format!("unknown command: {cmd}"),
            };
            let _ = writeln!(r.out, "> {line}\n{out}");
        }
        let _ = std::fs::write(dir.join("out.txt"), &r.out);
        let _ = std::fs::write(dir.join("done.txt"), "ok");
        r.active = false;
    });
    timer
}

fn snap(ui: &SetupWindow, dir: &Path, name: &str) -> String {
    let path = if Path::new(name).is_absolute() { PathBuf::from(name) } else { dir.join(name) };
    match ui.window().take_snapshot() {
        Ok(buf) => match image::save_buffer(&path, buf.as_bytes(), buf.width(), buf.height(), image::ColorType::Rgba8) {
            Ok(()) => format!("{} ({}x{})", path.display(), buf.width(), buf.height()),
            Err(e) => format!("could not save: {e}"),
        },
        Err(e) => format!("could not capture the image: {e}"),
    }
}
