//! Test hook. When the app is started with SPOTIFY_RS_DEBUG=<folder>, it watches that folder's
//! cmd.txt, runs its commands in order, writes the output to out.txt and leaves done.txt when
//! finished. The sign-in link is written to auth_url.txt instead of being opened in the browser.
//! Screenshots are taken only from this window's own rendering (not from the desktop).

use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    fmt::Write as _,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use crate::{AppState, AppWindow, CardItem};

pub fn dir() -> Option<PathBuf> {
    let d = std::env::var_os("SPOTIFY_RS_DEBUG")?;
    let p = PathBuf::from(d);
    let _ = std::fs::create_dir_all(&p);
    Some(p)
}

struct Runner {
    queue: VecDeque<String>,
    until: Option<Instant>,
    out: String,
    active: bool,
}

enum Step {
    Done(String),
    Wait(u64),
    Quit,
}

/// Hook for app-level commands (e.g. `demo`).
pub type AppCmd = Rc<dyn Fn(&AppWindow, &str) -> String>;

pub fn start(ui: &AppWindow, dir: PathBuf, extra: Rc<dyn Fn() -> String>, app_cmd: AppCmd) -> slint::Timer {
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
            match run(&ui, &dir, &line, extra.as_ref(), app_cmd.as_ref()) {
                Step::Done(s) => {
                    let _ = writeln!(r.out, "> {line}\n{s}");
                }
                Step::Wait(ms) => {
                    r.until = Some(Instant::now() + Duration::from_millis(ms));
                    return;
                }
                Step::Quit => {
                    let _ = std::fs::write(dir.join("out.txt"), &r.out);
                    let _ = std::fs::write(dir.join("done.txt"), "ok");
                    r.active = false;
                    let _ = ui.hide();
                    let _ = slint::quit_event_loop();
                    return;
                }
            }
        }
        let _ = std::fs::write(dir.join("out.txt"), &r.out);
        let _ = std::fs::write(dir.join("done.txt"), "ok");
        r.active = false;
    });
    timer
}

fn pos(a: &[&str]) -> Option<LogicalPosition> {
    let x: f32 = a.first()?.parse().ok()?;
    let y: f32 = a.get(1)?.parse().ok()?;
    Some(LogicalPosition::new(x, y))
}

fn key_text(name: &str) -> Option<SharedString> {
    let k = match name.to_ascii_lowercase().as_str() {
        "enter" | "return" => Key::Return,
        "esc" | "escape" => Key::Escape,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "home" => Key::Home,
        "end" => Key::End,
        "space" => return Some(" ".into()),
        _ => {
            let mut it = name.chars();
            let c = it.next()?;
            return it.next().is_none().then(|| c.to_string().into());
        }
    };
    Some(k.into())
}

fn press_key(ui: &AppWindow, spec: &str) -> String {
    let parts: Vec<&str> = spec.split('+').collect();
    let (mods, key) = parts.split_at(parts.len() - 1);
    let mut held = Vec::new();
    for m in mods {
        let k: SharedString = match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Key::Control.into(),
            "alt" => Key::Alt.into(),
            "shift" => Key::Shift.into(),
            other => return format!("bilinmeyen değiştirici: {other}"),
        };
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: k.clone() });
        held.push(k);
    }
    let Some(t) = key_text(key[0]) else { return format!("bilinmeyen tuş: {}", key[0]) };
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: t });
    for k in held.into_iter().rev() {
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: k });
    }
    "ok".into()
}

fn click(ui: &AppWindow, p: LogicalPosition) {
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerMoved { position: p });
    w.dispatch_event(WindowEvent::PointerPressed { position: p, button: PointerEventButton::Left });
    w.dispatch_event(WindowEvent::PointerReleased { position: p, button: PointerEventButton::Left });
}

fn snap(ui: &AppWindow, dir: &Path, name: &str) -> String {
    let path = if Path::new(name).is_absolute() { PathBuf::from(name) } else { dir.join(name) };
    match ui.window().take_snapshot() {
        Ok(buf) => match image::save_buffer(&path, buf.as_bytes(), buf.width(), buf.height(), image::ColorType::Rgba8) {
            Ok(()) => format!("{} ({}x{})", path.display(), buf.width(), buf.height()),
            Err(e) => format!("kaydedilemedi: {e}"),
        },
        Err(e) => format!("görüntü alınamadı: {e}"),
    }
}

fn card(id: &str) -> CardItem {
    CardItem { id: id.into(), ..Default::default() }
}

fn call(ui: &AppWindow, name: &str, arg: &str) -> String {
    let g = ui.global::<AppState>();
    match name {
        "login" => g.invoke_login(),
        "logout" => g.invoke_logout(),
        "home" => g.invoke_nav_home(),
        "back" => g.invoke_nav_back(),
        "forward" => g.invoke_nav_forward(),
        "open" => g.invoke_open_item(card(arg)),
        "play" => g.invoke_play_item(card(arg)),
        "artist" => g.invoke_open_artist(arg.into()),
        "album" => g.invoke_open_album(arg.into()),
        "search" => {
            g.set_search_text(arg.into());
            g.invoke_search_changed(arg.into());
        }
        "filter" => g.set_search_filter(arg.into()),
        "play-page" => g.invoke_play_page(arg.parse().unwrap_or(-1)),
        "play-search" => g.invoke_play_search(arg.parse().unwrap_or(0)),
        "play-queue" => g.invoke_play_queue(arg.parse().unwrap_or(0)),
        "toggle-play" => g.invoke_toggle_play(),
        "next" => g.invoke_next(),
        "prev" => g.invoke_prev(),
        "seek" => g.invoke_seek(arg.parse().unwrap_or(0.0)),
        "volume" => g.invoke_set_volume(arg.parse().unwrap_or(0.5)),
        "mute" => g.invoke_toggle_mute(),
        "shuffle" => g.invoke_toggle_shuffle(),
        "repeat" => g.invoke_cycle_repeat(),
        "like" => {
            let (uri, v) = arg.split_once(' ').unwrap_or((arg, "true"));
            g.invoke_like(uri.into(), v == "true");
        }
        "show-all" => {
            let (origin, idx) = arg.split_once(' ').unwrap_or((arg, "0"));
            g.invoke_show_all(origin.into(), idx.parse().unwrap_or(0));
        }
        "lib-filter" => {
            g.set_lib_filter(arg.into());
            g.invoke_lib_changed();
        }
        "lib-query" => {
            g.set_lib_query(arg.into());
            g.invoke_lib_changed();
        }
        "lib-alpha" => {
            g.set_lib_alpha(arg == "true");
            g.invoke_lib_changed();
        }
        "lib-collapsed" => g.set_lib_collapsed(arg == "true"),
        "right" => g.set_right_mode(arg.into()),
        "update" => g.invoke_update_clicked(),
        "client-input" => g.set_client_id_input(arg.into()),
        "save-client" => g.invoke_save_client_id(arg.into()),
        "change-client" => g.invoke_change_client_id(),
        "client-back" => g.invoke_client_back(),
        "dashboard" => g.invoke_open_dashboard(),
        // Track menu: "page 3" is the 4th track on the page, "search 0", "queue 1", "recent 0".
        "track-menu" => {
            let (origin, idx) = arg.split_once(' ').unwrap_or((arg, "0"));
            let i: usize = idx.parse().unwrap_or(0);
            let model = match origin {
                "search" => g.get_search_tracks(),
                "queue" => g.get_queue_next(),
                "recent" => g.get_recent_tracks(),
                _ => g.get_page_tracks(),
            };
            let Some(item) = model.row_data(i) else { return format!("{origin} listesinde {i}. öğe yok") };
            g.set_menu_x(200.0);
            g.set_menu_y(200.0);
            g.invoke_track_menu(item, origin.into(), i as i32);
        }
        "page-menu" => {
            g.set_menu_x(300.0);
            g.set_menu_y(300.0);
            g.invoke_page_menu();
        }
        "menu-action" => g.invoke_menu_action(arg.into()),
        "menu-close" => g.set_menu_open(false),
        "sleep-menu" => {
            g.set_menu_kind("sleep".into());
            g.set_menu_x(900.0);
            g.set_menu_y(700.0);
            g.set_menu_open(true);
        }
        "page-save" => g.invoke_page_save(),
        "new-playlist" => g.invoke_new_playlist(),
        "dialog" => g.set_dialog(arg.into()),
        "dialog-name" => g.set_dialog_name(arg.into()),
        "dialog-ok" => g.invoke_dialog_ok(),
        "lyrics" => g.invoke_toggle_lyrics(),
        "lyrics-seek" => g.invoke_lyrics_seek(arg.parse().unwrap_or(0)),
        "settings" => g.invoke_open_settings(),
        "autoplay" => g.invoke_set_autoplay(arg != "false"),
        "np-on-play" => g.invoke_set_np_on_play(arg == "true"),
        "clear-queue" => g.invoke_clear_queue(),
        "queue-tab" => {
            g.set_queue_tab(arg.into());
            g.invoke_queue_tab_changed();
        }
        "play-recent" => g.invoke_play_recent(arg.parse().unwrap_or(0)),
        "devices" => g.invoke_open_devices(),
        "pick-device" => {
            let (id, name) = arg.split_once(' ').unwrap_or((arg, ""));
            g.invoke_pick_device(id.into(), name.into());
        }
        "key-action" => g.invoke_key_action(arg.into()),
        _ => return format!("bilinmeyen çağrı: {name}"),
    }
    "ok".into()
}

fn cards_of(m: &slint::ModelRc<CardItem>) -> String {
    let mut s = String::new();
    for i in 0..m.row_count() {
        if let Some(c) = m.row_data(i) {
            let _ = writeln!(s, "  [{i}] {} | {} | {} | cover={}", c.id, c.title, c.subtitle, c.cover.size().width);
        }
    }
    s
}

fn tracks_of(m: &slint::ModelRc<crate::TrackItem>, limit: usize) -> String {
    let mut s = String::new();
    for i in 0..m.row_count().min(limit) {
        if let Some(t) = m.row_data(i) {
            let _ = writeln!(
                s,
                "  [{i}] {} — {} | {} | {} | {} | liked={} cover={}",
                t.title,
                t.artist,
                t.album,
                t.added,
                t.duration,
                t.liked,
                t.cover.size().width
            );
        }
    }
    if m.row_count() > limit {
        let _ = writeln!(s, "  … toplam {}", m.row_count());
    }
    s
}

fn rows(ui: &AppWindow, which: &str) -> String {
    let g = ui.global::<AppState>();
    match which {
        "library" => cards_of(&g.get_library()),
        "shortcuts" => cards_of(&g.get_shortcuts()),
        "grid" => cards_of(&g.get_grid_items()),
        "page" => tracks_of(&g.get_page_tracks(), 60),
        "search" => tracks_of(&g.get_search_tracks(), 60),
        "queue" => tracks_of(&g.get_queue_next(), 60),
        "sections" | "page-sections" | "search-sections" => {
            let m = match which {
                "sections" => g.get_sections(),
                "page-sections" => g.get_page_sections(),
                _ => g.get_search_sections(),
            };
            let mut s = String::new();
            for i in 0..m.row_count() {
                if let Some(sec) = m.row_data(i) {
                    let _ = writeln!(s, "{} ({})", sec.title, sec.items.row_count());
                    s.push_str(&cards_of(&sec.items));
                }
            }
            s
        }
        _ => format!("bilinmeyen liste: {which}"),
    }
}

fn state(ui: &AppWindow, extra: &dyn Fn() -> String) -> String {
    let g = ui.global::<AppState>();
    let mut s = String::new();
    let _ = writeln!(s, "login={} msg={:?} toast={:?} user={:?}", g.get_login_state(), g.get_login_msg(), g.get_toast(), g.get_user_name());
    let _ = writeln!(
        s,
        "client-input-len={} client-error={:?} has-client={}",
        g.get_client_id_input().len(),
        g.get_client_error(),
        g.get_has_client()
    );
    let _ = writeln!(
        s,
        "version={} update={:?} update-version={:?} update-progress={:.2}",
        g.get_app_version(),
        g.get_update_state(),
        g.get_update_version(),
        g.get_update_progress()
    );
    let _ = writeln!(s, "view={} back={} forward={}", g.get_view(), g.get_can_back(), g.get_can_forward());
    let _ = writeln!(
        s,
        "library={} filter={:?} query={:?} alpha={} collapsed={}",
        g.get_library().row_count(),
        g.get_lib_filter(),
        g.get_lib_query(),
        g.get_lib_alpha(),
        g.get_lib_collapsed()
    );
    let secs = g.get_sections();
    let titles: Vec<String> = (0..secs.row_count())
        .filter_map(|i| secs.row_data(i))
        .map(|x| format!("{}({})", x.title, x.items.row_count()))
        .collect();
    let _ = writeln!(s, "shortcuts={} sections={}", g.get_shortcuts().row_count(), titles.join(", "));
    let _ = writeln!(
        s,
        "page id={} label={:?} title={:?} owner={:?} meta={:?} loading={} note={:?} tracks={} sections={} color={:?}",
        g.get_page_id(),
        g.get_page_label(),
        g.get_page_title(),
        g.get_page_owner(),
        g.get_page_meta(),
        g.get_page_loading(),
        g.get_page_note(),
        g.get_page_tracks().row_count(),
        g.get_page_sections().row_count(),
        g.get_page_color()
    );
    let _ = writeln!(
        s,
        "search={:?} loading={} top={} ({}) tracks={} grid={:?}({})",
        g.get_search_text(),
        g.get_search_loading(),
        g.get_top_result().title,
        g.get_top_kind(),
        g.get_search_tracks().row_count(),
        g.get_grid_title(),
        g.get_grid_items().row_count()
    );
    let _ = writeln!(
        s,
        "np has={} title={:?} artist={:?} ctx={:?} ({:?}) liked={} playing={} progress={:.3} {}/{}",
        g.get_np_has(),
        g.get_np_title(),
        g.get_np_artist(),
        g.get_np_context(),
        g.get_np_context_name(),
        g.get_np_liked(),
        g.get_playing(),
        g.get_progress(),
        g.get_pos_text(),
        g.get_dur_text()
    );
    let _ = writeln!(
        s,
        "shuffle={} repeat={} volume={:.2} muted={} queue={} right={}",
        g.get_shuffle(),
        g.get_repeat_mode(),
        g.get_volume(),
        g.get_muted(),
        g.get_queue_next().row_count(),
        g.get_right_mode()
    );
    s.push_str(&extra());
    s
}

fn run(ui: &AppWindow, dir: &Path, line: &str, extra: &dyn Fn() -> String, app_cmd: &dyn Fn(&AppWindow, &str) -> String) -> Step {
    let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    let args: Vec<&str> = rest.split_whitespace().collect();
    let w = ui.window();
    let out = match cmd {
        "wait" => return Step::Wait(rest.parse().unwrap_or(500)),
        "quit" => return Step::Quit,
        "snap" => snap(ui, dir, if rest.is_empty() { "snap.png" } else { rest }),
        "click" => match pos(&args) {
            Some(p) => {
                click(ui, p);
                "ok".into()
            }
            None => "kullanım: click x y".into(),
        },
        "dbl" => match pos(&args) {
            Some(p) => {
                click(ui, p);
                click(ui, p);
                "ok".into()
            }
            None => "kullanım: dbl x y".into(),
        },
        "move" => match pos(&args) {
            Some(p) => {
                w.dispatch_event(WindowEvent::PointerMoved { position: p });
                "ok".into()
            }
            None => "kullanım: move x y".into(),
        },
        "scroll" => match (pos(&args), args.get(2).and_then(|d| d.parse::<f32>().ok())) {
            (Some(p), Some(dy)) => {
                w.dispatch_event(WindowEvent::PointerMoved { position: p });
                w.dispatch_event(WindowEvent::PointerScrolled { position: p, delta_x: 0.0, delta_y: dy });
                "ok".into()
            }
            _ => "kullanım: scroll x y dy".into(),
        },
        "type" => {
            for c in rest.chars() {
                let t: SharedString = c.to_string().into();
                w.dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
                w.dispatch_event(WindowEvent::KeyReleased { text: t });
            }
            "ok".into()
        }
        "key" => press_key(ui, rest),
        "size" => match (args.first().and_then(|v| v.parse::<f32>().ok()), args.get(1).and_then(|v| v.parse::<f32>().ok())) {
            (Some(x), Some(y)) => {
                w.set_size(LogicalSize::new(x, y));
                "ok".into()
            }
            _ => "kullanım: size w h".into(),
        },
        "state" => state(ui, extra),
        "rows" => rows(ui, rest),
        "demo" => app_cmd(ui, "demo"),
        "app" => app_cmd(ui, rest),
        "call" => {
            let (name, arg) = rest.split_once(' ').unwrap_or((rest, ""));
            call(ui, name, arg.trim())
        }
        _ => format!("bilinmeyen komut: {cmd}"),
    };
    Step::Done(out)
}
