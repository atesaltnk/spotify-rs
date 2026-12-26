//! Draws moving things in step with the screen.
//!
//! Slint starts its frames from a timer of its own (16 ms, on Windows 17-20 ms in practice), which knows
//! nothing about when the screen refreshes: every third frame or so came too late and scrolling stuttered.
//! While something moves, a small thread waits for the desktop compositor instead (it wakes up once per
//! refresh) and exactly one frame is drawn each time; redraws asked for in between wait for the next one.

use std::{
    cell::Cell,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use slint::{ComponentHandle, winit_030::WinitWindowAccessor};

use crate::{AppState, AppWindow};

#[link(name = "dwmapi")]
unsafe extern "system" {
    /// Waits until the compositor has put the next picture on the screen.
    fn DwmFlush() -> i32;
}

/// If the compositor stays silent for this long (screen off, locked), frames are not held back.
const SILENT: Duration = Duration::from_millis(100);

/// Shared with the thread that waits for the screen.
#[derive(Default)]
struct Clock {
    run: Mutex<bool>,
    wake: Condvar,
    /// A tick is on its way to the event loop; no second one is sent meanwhile.
    sent: AtomicBool,
}

impl Clock {
    fn set(&self, run: bool) {
        *self.run.lock().unwrap_or_else(|e| e.into_inner()) = run;
        self.wake.notify_one();
    }
}

struct Pace {
    weak: slint::Weak<AppWindow>,
    clock: Arc<Clock>,
    on: Cell<bool>,
    /// The next redraw is the one for this refresh.
    due: Cell<bool>,
    /// A redraw was asked for between two refreshes.
    held: Cell<bool>,
    last: Cell<Instant>,
    /// Time between two refreshes, in ms.
    period: Cell<f32>,
}

thread_local! {
    static PACE: Cell<Option<&'static Pace>> = const { Cell::new(None) };
}

/// Called once, before the event loop starts.
pub fn start(ui: &AppWindow) {
    let clock = Arc::new(Clock::default());
    let (c, weak) = (clock.clone(), ui.as_weak());
    if std::thread::Builder::new().name("pace".into()).spawn(move || wait_for_screen(&c, &weak)).is_err() {
        return;
    }
    // Lives as long as the app's only window.
    PACE.set(Some(Box::leak(Box::new(Pace {
        weak: ui.as_weak(),
        clock,
        on: Cell::new(false),
        due: Cell::new(false),
        held: Cell::new(false),
        last: Cell::new(Instant::now()),
        period: Cell::new(1000.0 / 60.0),
    }))));
}

fn wait_for_screen(clock: &Clock, weak: &slint::Weak<AppWindow>) {
    let mut quick = 0;
    loop {
        {
            let mut run = clock.run.lock().unwrap_or_else(|e| e.into_inner());
            while !*run {
                run = clock.wake.wait(run).unwrap_or_else(|e| e.into_inner());
            }
        }
        let t = Instant::now();
        // SAFETY: takes no arguments and only blocks this thread.
        let failed = unsafe { DwmFlush() } < 0;
        // Never spin when the compositor doesn't make us wait.
        quick = if t.elapsed() < Duration::from_millis(1) { quick + 1 } else { 0 };
        if failed || quick > 2 {
            std::thread::sleep(Duration::from_millis(15));
        }
        if !clock.sent.swap(true, Ordering::AcqRel) && weak.upgrade_in_event_loop(|_| tick()).is_err() {
            return; // the app is closing
        }
    }
}

/// Once per refresh, in the event loop.
fn tick() {
    let Some(p) = PACE.get() else { return };
    p.clock.sent.store(false, Ordering::Release);
    let Some(ui) = p.weak.upgrade() else { return };
    if !p.on.get() {
        return;
    }
    let now = Instant::now();
    let passed = now.duration_since(p.last.replace(now)).as_secs_f32() * 1000.0;
    let w = ui.window();
    let minimized = w.with_winit_window(|w| w.is_minimized().unwrap_or(false)).unwrap_or(true);
    let moving = w.has_active_animations() && !minimized;
    if !moving && !p.held.get() {
        p.on.set(false);
        p.clock.set(false);
        return;
    }
    // Whole refreshes, so that equal steps on the screen are equal steps in the motion.
    let g = ui.global::<AppState>();
    g.set_frame_ms((passed / p.period.get()).round().clamp(1.0, 4.0) * p.period.get());
    g.set_frame(g.get_frame().wrapping_add(1));
    if !moving {
        p.on.set(false);
        p.clock.set(false);
    }
    p.held.set(false);
    p.due.set(true);
    w.with_winit_window(|w| w.request_redraw());
}

/// The window is asked to redraw: whether to do it now (`false`: it is done at the next refresh).
pub fn draw_now(w: &slint::Window) -> bool {
    let Some(p) = PACE.get() else { return true };
    if p.due.replace(false) {
        return true;
    }
    if !p.on.get() {
        if w.has_active_animations() {
            let hz = w.with_winit_window(|w| w.current_monitor()?.refresh_rate_millihertz()).flatten().unwrap_or(0);
            p.period.set(if hz >= 20_000 { 1_000_000.0 / hz as f32 } else { 1000.0 / 60.0 });
            p.last.set(Instant::now());
            p.on.set(true);
            p.clock.set(true);
        }
        return true;
    }
    if p.last.get().elapsed() > SILENT {
        return true;
    }
    p.held.set(true);
    false
}
