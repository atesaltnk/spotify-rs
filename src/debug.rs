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

/// Start of drawing and end of drawing (before the picture is handed to the screen) of every frame.
#[derive(Default)]
struct Frames {
    hooked: bool,
    on: bool,
    list: Vec<(Instant, Instant)>,
    /// Where the page stood in each frame, and by how many ms the motion went on.
    places: Vec<(f32, f32)>,
}

thread_local! {
    static FRAMES: RefCell<Frames> = RefCell::default();
}

fn frames_start(ui: &AppWindow) -> String {
    let hooked = FRAMES.with_borrow_mut(|f| {
        f.on = true;
        f.list.clear();
        f.places.clear();
        std::mem::replace(&mut f.hooked, true)
    });
    if hooked {
        return "ok".into();
    }
    let begin = std::cell::Cell::new(None);
    let weak = ui.as_weak();
    let r = ui.window().set_rendering_notifier(move |state, _| match state {
        slint::RenderingState::BeforeRendering => begin.set(Some(Instant::now())),
        slint::RenderingState::AfterRendering => {
            if let Some(b) = begin.take() {
                let Some(ui) = weak.upgrade() else { return };
                let g = ui.global::<AppState>();
                FRAMES.with_borrow_mut(|f| {
                    if f.on {
                        f.list.push((b, Instant::now()));
                        f.places.push((g.get_scroll_at(), g.get_frame_ms()));
                    }
                });
            }
        }
        _ => {}
    });
    format!("{r:?}")
}

/// Time between frames and time spent drawing, in ms; pauses over 150 ms are not counted. Every frame goes
/// to frames.csv: start and end of drawing, place of the page, step of the motion.
fn frames_stop(dir: &Path) -> String {
    let (list, places) = FRAMES.with_borrow_mut(|f| {
        f.on = false;
        (std::mem::take(&mut f.list), std::mem::take(&mut f.places))
    });
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let mut csv = String::from("start,end,place,step\n");
    for ((b, a), (y, step)) in list.iter().zip(&places) {
        let _ = writeln!(csv, "{:.3},{:.3},{y},{step:.2}", ms(*b - list[0].0), ms(*a - list[0].0));
    }
    let _ = std::fs::write(dir.join("frames.csv"), csv);
    let line = |name: &str, mut v: Vec<f64>| {
        if v.is_empty() {
            return format!("{name}: none");
        }
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        format!("{name}: mean {mean:.2} p50 {:.2} p90 {:.2} p99 {:.2} max {:.2}", at(0.5), at(0.9), at(0.99), at(1.0))
    };
    let gaps: Vec<(usize, f64)> =
        list.windows(2).enumerate().map(|(i, w)| (i, ms(w[1].0 - w[0].0))).filter(|(_, g)| *g < 150.0).collect();
    let late = |over: f64| gaps.iter().filter(|(_, g)| *g > over).count();
    let mut s = format!("frames {} late(>20 ms) {} late(>30 ms) {}\n", gaps.len(), late(20.0), late(30.0));
    let _ = writeln!(s, "{}", line("interval", gaps.iter().map(|(_, g)| *g).collect()));
    let _ = writeln!(s, "{}", line("drawing", list.iter().map(|(b, a)| ms(*a - *b)).collect()));
    let rest = gaps.iter().map(|(i, _)| ms(list[*i + 1].0 - list[*i].1)).collect();
    let _ = writeln!(s, "{}", line("screen + waiting", rest));
    let first: Vec<String> = list.windows(2).take(12).map(|w| format!("{:.0}", ms(w[1].0 - w[0].0))).collect();
    let _ = writeln!(s, "first intervals: {}", first.join(" "));
    let mut worst = gaps.clone();
    worst.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (i, g) in worst.iter().take(8) {
        let _ = writeln!(s, "  #{i} interval {g:.1} drawing {:.1}", ms(list[*i].1 - list[*i].0));
    }
    s
}

fn move_to(ui: &AppWindow, p: LogicalPosition) {
    // Events sent this way don't pass the window's own event hook.
    crate::POINTER.set(Some(p));
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: p });
}

/// Turns the wheel `n` times, `gap` ms apart, the way real input arrives (from outside the event loop).
fn wheel(ui: &AppWindow, p: LogicalPosition, dy: f32, n: u32, gap: u64) {
    move_to(ui, p);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for _ in 0..n {
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.window().dispatch_event(WindowEvent::PointerScrolled { position: p, delta_x: 0.0, delta_y: dy });
            });
            std::thread::sleep(Duration::from_millis(gap));
        }
    });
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
        "f11" => Key::F11,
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
            other => return format!("unknown modifier: {other}"),
        };
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: k.clone() });
        held.push(k);
    }
    let Some(t) = key_text(key[0]) else { return format!("unknown key: {}", key[0]) };
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: t });
    for k in held.into_iter().rev() {
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: k });
    }
    "ok".into()
}

fn click(ui: &AppWindow, p: LogicalPosition, button: PointerEventButton) {
    let w = ui.window();
    // Events sent this way don't pass the window's own event hook.
    crate::note_press(ui, p.x, p.y);
    move_to(ui, p);
    w.dispatch_event(WindowEvent::PointerPressed { position: p, button });
    w.dispatch_event(WindowEvent::PointerReleased { position: p, button });
}

fn snap(ui: &AppWindow, dir: &Path, name: &str) -> String {
    let path = if Path::new(name).is_absolute() { PathBuf::from(name) } else { dir.join(name) };
    match ui.window().take_snapshot() {
        Ok(buf) => match image::save_buffer(&path, buf.as_bytes(), buf.width(), buf.height(), image::ColorType::Rgba8) {
            Ok(()) => format!("{} ({}x{})", path.display(), buf.width(), buf.height()),
            Err(e) => format!("could not save: {e}"),
        },
        Err(e) => format!("could not capture the image: {e}"),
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
        "feature-save" => g.invoke_feature_save(),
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
        "lib-sort" => {
            g.set_lib_sort(arg.into());
            g.invoke_lib_changed();
        }
        "lib-view" => {
            g.set_lib_view(arg.parse().unwrap_or(1));
            g.invoke_lib_changed();
        }
        "home-chip" => {
            g.set_home_chip(arg.into());
            g.invoke_home_chip_changed();
        }
        // "3", "3 ctrl", "5 shift", "-1" (clear)
        "select" => {
            let row = arg.split(' ').next().and_then(|r| r.parse().ok()).unwrap_or(-1);
            g.invoke_page_select(row, arg.contains("ctrl"), arg.contains("shift"));
        }
        "page-query" => {
            g.set_page_query(arg.into());
            g.invoke_page_view_changed();
        }
        "page-sort" => g.invoke_page_sort_by(arg.into()),
        "page-compact" => g.set_page_compact(arg == "true"),
        "rec-add" => g.invoke_rec_add(arg.parse().unwrap_or(0)),
        "rec-play" => g.invoke_rec_play(arg.parse().unwrap_or(0)),
        "rec-refresh" => g.invoke_rec_refresh(),
        "disco-tab" => g.set_disco_tab(arg.parse().unwrap_or(0)),
        // Origin and row: "page 2", "search 0", "dialog 0".
        "play-episode" | "open-episode" | "episode-menu" => {
            let (origin, i) = arg.split_once(' ').unwrap_or((arg, "0"));
            let i = i.parse().unwrap_or(0);
            match name {
                "play-episode" => g.invoke_play_episode(origin.into(), i),
                "open-episode" => g.invoke_open_episode(origin.into(), i),
                _ => {
                    g.invoke_menu_at(300.0, 200.0, false, false);
                    g.invoke_episode_menu(origin.into(), i);
                }
            }
        }
        "more-episodes" => g.invoke_more_episodes(),
        "profile" => g.invoke_open_profile(),
        "profile-range" => g.invoke_set_profile_range(arg.into()),
        "browse" => g.invoke_open_browse(),
        "tile" => g.invoke_open_tile(arg.parse().unwrap_or(0)),
        "clear-searches" => g.invoke_clear_recent_searches(),
        "remove-search" => g.invoke_remove_recent_search(arg.parse().unwrap_or(0)),
        "feed" => g.invoke_open_feed(arg.into()),
        "feed-filter" => {
            g.set_feed_filter(arg.into());
            g.invoke_feed_changed();
        }
        "feed-open" => g.invoke_feed_open(arg.parse().unwrap_or(0)),
        "feed-play" => g.invoke_feed_play(arg.parse().unwrap_or(0)),
        "feed-menu" => {
            g.invoke_menu_at(300.0, 200.0, false, false);
            g.invoke_feed_menu(arg.parse().unwrap_or(0));
        }
        "card-menu" => {
            g.invoke_menu_at(300.0, 200.0, false, false);
            g.invoke_card_menu(card(arg));
        }
        "menu-kind" => {
            g.invoke_menu_at(500.0, 120.0, false, false);
            g.set_menu_kind(arg.into());
            g.set_menu_open(true);
        }
        "fullscreen" => g.invoke_set_fullscreen(arg != "false"),
        "fs-lyrics" => {
            g.set_fs_lyrics(arg != "false");
            g.invoke_fs_lyrics_toggled();
        }
        "mini" => g.invoke_set_mini(arg != "false"),
        "start-win" => g.invoke_set_start_win(arg != "false"),
        "lib-collapsed" => g.set_lib_collapsed(arg == "true"),
        "right" => g.set_right_mode(arg.into()),
        "right-width" => ui.set_right_width(arg.parse().unwrap_or(340.0)),
        "open-about" => g.invoke_open_about(arg.into()),
        "about-step" => g.invoke_about_step(arg.parse().unwrap_or(1)),
        "about-link" => g.invoke_about_link(arg.into()),
        "open-video" => g.invoke_open_video(arg.parse().unwrap_or(0)),
        "video-menu" => {
            g.invoke_menu_at(600.0, 200.0, false, false);
            g.invoke_video_menu(arg.parse().unwrap_or(0));
        }
        // "dR0" or "dR0 false"
        "follow" => {
            let (id, on) = arg.split_once(' ').unwrap_or((arg, "true"));
            g.invoke_follow_artist(id.into(), on != "false");
        }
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
                "recs" => g.get_page_recs(),
                _ => g.get_page_tracks(),
            };
            let Some(item) = model.row_data(i) else { return format!("no item {i} in the {origin} list") };
            g.invoke_menu_at(200.0, 200.0, false, false);
            g.invoke_track_menu(item, origin.into(), i as i32);
        }
        "page-menu" => {
            g.invoke_menu_at(300.0, 300.0, false, false);
            g.invoke_page_menu();
        }
        "menu-action" => g.invoke_menu_action(arg.into()),
        "menu-close" => g.set_menu_open(false),
        "sleep-menu" => {
            g.set_menu_kind("sleep".into());
            g.invoke_menu_at(900.0, 700.0, false, false);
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
        "set-lang" => g.invoke_set_lang(arg.into()),
        "restart" => g.invoke_restart(),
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
        _ => return format!("unknown call: {name}"),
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
        let _ = writeln!(s, "  … {} in total", m.row_count());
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
        "recs" => tracks_of(&g.get_page_recs(), 60),
        "recent-searches" => cards_of(&g.get_recent_searches()),
        "episodes" | "search-episodes" => {
            let m = if which == "episodes" { g.get_page_episodes() } else { g.get_search_episodes() };
            let mut s = String::new();
            for (i, e) in m.iter().enumerate() {
                let _ = writeln!(s, "  [{i}] {} | {} | {} | {} | liked={}", e.title, e.show, e.date, e.duration, e.liked);
            }
            s
        }
        "feed" => {
            let mut s = String::new();
            for (i, f) in g.get_feed_items().iter().enumerate() {
                let _ = writeln!(s, "  [{i}] {:?} {} | {} | {} | {}", f.head, f.id, f.title, f.sub, f.meta);
            }
            s
        }
        "credits" => {
            let mut s = String::new();
            for c in g.get_credits().iter() {
                let _ = writeln!(s, "  {:?} {} ({})", c.head, c.name, c.id);
            }
            s
        }
        "cards" => {
            let mut s = format!(
                "  {} | {} | following={} | picture={} cover={} | {}\n",
                g.get_np_artist_name(),
                g.get_np_listeners(),
                g.get_np_following(),
                g.get_np_artist_img().size().width,
                g.get_np_cover_l().size().width,
                g.get_np_bio().chars().take(60).collect::<String>(),
            );
            for v in g.get_np_videos().iter() {
                let _ = writeln!(s, "  video {} | {} | {:?}", v.title, v.artist, v.cover.size());
            }
            for p in g.get_np_people().iter() {
                let _ = writeln!(s, "  {} | {} | {:?} artist={} following={}", p.name, p.role, p.id, p.artist, p.following);
            }
            let _ = writeln!(
                s,
                "  dialog {} | {} | {} | {} paragraphs | {} links | picture {} of {}",
                g.get_about_name(),
                g.get_about_followers(),
                g.get_about_listeners(),
                g.get_about_bio().row_count(),
                g.get_about_links().row_count(),
                g.get_about_pic(),
                g.get_about_pics(),
            );
            s
        }
        "menu-tracks" => format!("{} {}", g.get_menu_count(), g.get_menu_item().title),
        "sections" | "page-sections" | "search-sections" | "disco" => {
            let m = match which {
                "sections" => g.get_sections(),
                "page-sections" => g.get_page_sections(),
                "disco" => g.get_page_disco(),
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
        _ => format!("unknown list: {which}"),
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
        "library={} filter={:?} query={:?} sort={} lib-view={} collapsed={}",
        g.get_library().row_count(),
        g.get_lib_filter(),
        g.get_lib_query(),
        g.get_lib_sort(),
        g.get_lib_view(),
        g.get_lib_collapsed()
    );
    let _ = writeln!(
        s,
        "page kind={} sort={:?} desc={} query={:?} selected={} recs={:?}({}) episodes={} disco={}",
        g.get_page_kind(),
        g.get_page_sort(),
        g.get_page_desc_order(),
        g.get_page_query(),
        g.get_page_sel_count(),
        g.get_page_recs_state(),
        g.get_page_recs().row_count(),
        g.get_page_episodes().row_count(),
        g.get_page_disco().row_count()
    );
    let _ = writeln!(
        s,
        "menu open={} kind={} count={} dialog={:?} feed={:?}({}) fullscreen={} mini={} np-episode={:?}",
        g.get_menu_open(),
        g.get_menu_kind(),
        g.get_menu_count(),
        g.get_dialog(),
        g.get_feed_kind(),
        g.get_feed_items().row_count(),
        g.get_fullscreen(),
        g.get_mini(),
        g.get_np_episode()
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
        "click" | "rclick" => match pos(&args) {
            Some(p) => {
                click(ui, p, if cmd == "click" { PointerEventButton::Left } else { PointerEventButton::Right });
                "ok".into()
            }
            None => "usage: click x y".into(),
        },
        "dbl" => match pos(&args) {
            Some(p) => {
                click(ui, p, PointerEventButton::Left);
                click(ui, p, PointerEventButton::Left);
                "ok".into()
            }
            None => "usage: dbl x y".into(),
        },
        "move" => match pos(&args) {
            Some(p) => {
                move_to(ui, p);
                "ok".into()
            }
            None => "usage: move x y".into(),
        },
        "scroll" => match (pos(&args), args.get(2).and_then(|d| d.parse::<f32>().ok())) {
            (Some(p), Some(dy)) => {
                move_to(ui, p);
                let dx = args.get(3).and_then(|d| d.parse().ok()).unwrap_or(0.0);
                w.dispatch_event(WindowEvent::PointerScrolled { position: p, delta_x: dx, delta_y: dy });
                "ok".into()
            }
            _ => "usage: scroll x y dy [dx]".into(),
        },
        "wheel" => match (pos(&args), args.get(2).and_then(|d| d.parse().ok())) {
            (Some(p), Some(dy)) => {
                let n = args.get(3).and_then(|d| d.parse().ok()).unwrap_or(10);
                let gap = args.get(4).and_then(|d| d.parse().ok()).unwrap_or(50);
                wheel(ui, p, dy, n, gap);
                "ok".into()
            }
            _ => "usage: wheel x y dy [count] [gap ms]".into(),
        },
        "frames" if rest == "start" => frames_start(ui),
        "frames" => frames_stop(dir),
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
            _ => "usage: size w h".into(),
        },
        "state" => state(ui, extra),
        "rows" => rows(ui, rest),
        "demo" => app_cmd(ui, "demo"),
        "app" => app_cmd(ui, rest),
        "call" => {
            let (name, arg) = rest.split_once(' ').unwrap_or((rest, ""));
            call(ui, name, arg.trim())
        }
        _ => format!("unknown command: {cmd}"),
    };
    Step::Done(out)
}
