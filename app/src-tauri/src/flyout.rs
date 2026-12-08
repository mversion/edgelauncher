//! The flyout window: where it opens, the cloaked reveal, and closing when the pointer leaves.
//!
//! The window is shown once at start and afterwards only cloaked and uncloaked (DWM), so the page
//! keeps rendering and an open never shows a stale or half-laid-out frame. An open places the
//! window while cloaked and tells the page; the page starts its animation and calls `ready` after
//! a few frames have drawn, and only then is the window uncloaked.
use crate::corners::{self, Monitor};
use crate::win::{self, Rect};
use crate::Shared;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Anchor {
    /// A hot-corner zone: the natural path to the flyout is diagonal, so the whole box spanning
    /// the corner and the flyout counts as inside.
    Corner(Rect),
    /// The tray icon: the icon and the strip between it and the flyout count as inside.
    Tray(Rect),
    /// Nothing to hover from (second launch, --open): only the window itself.
    Free(Rect),
}

impl Anchor {
    fn rect(&self) -> Rect { match self { Anchor::Corner(r) | Anchor::Tray(r) | Anchor::Free(r) => *r } }
}

pub struct Fly {
    pub hwnd: isize,
    pub open: bool,
    pub closing: bool,
    pub revealed: bool,
    /// Opened by a click (tray, second launch): focused, and closes when it loses focus.
    pub sticky: bool,
    /// The keep-open pin (or --open / --bench / --corner): hovering away doesn't close it.
    pub keep_open: bool,
    /// Menus, drags, renames and dialogs in progress: neither hover-out nor focus loss closes it.
    pub holds: i32,
    pub anchor: Option<Anchor>,
    pub from_top: bool,
    pub x: i32,
    /// The edge kept still when the content height changes: the bottom edge, or the top when
    /// the flyout hangs from a top taskbar or a top corner.
    pub edge: i32,
    pub scale: f64,
    pub max_h: i32,
    /// Logical size the page asked for.
    pub width: f64,
    pub content_h: f64,
    /// The window in front before the flyout opened: keystroke actions go back to it.
    pub prev_foreground: isize,
    pub generation: u64,
    pub trigger_at: Option<Instant>,
    pub timings: Vec<f64>,
    pub first_logged: bool,
    pub started: Instant,
    pub outside_since: Option<Instant>,
}

impl Fly {
    pub fn new() -> Self {
        Fly {
            hwnd: 0, open: false, closing: false, revealed: false, sticky: false, keep_open: false, holds: 0, anchor: None,
            from_top: false, x: 0, edge: 0, scale: 1.0, max_h: 900, width: 416.0, content_h: 480.0, prev_foreground: 0,
            generation: 0, trigger_at: None, timings: vec![], first_logged: false, started: Instant::now(), outside_since: None,
        }
    }
    fn hw(&self) -> windows::Win32::Foundation::HWND { win::hwnd(self.hwnd) }
    fn size(&self) -> (i32, i32) {
        let w = (self.width * self.scale).round() as i32;
        let h = ((self.content_h * self.scale).round() as i32).min(self.max_h).max(1);
        (w, h)
    }
    fn place(&self) {
        let (w, h) = self.size();
        let y = if self.from_top { self.edge } else { self.edge - h };
        win::place(self.hw(), self.x, y, w, h);
    }
}

fn monitor_at<'a>(mons: &'a [Monitor], x: i32, y: i32) -> Option<&'a Monitor> {
    mons.iter().find(|m| m.bounds.contains(x, y)).or_else(|| mons.iter().find(|m| m.primary)).or(mons.first())
}

/// Opens next to `anchor` (physical pixels). `sticky`: opened by a click, so focus it.
pub fn open(app: &AppHandle, anchor: Anchor, sticky: bool) {
    let sh = app.state::<Shared>();
    let mut f = sh.fly.lock().unwrap();
    if f.open && !f.closing {
        if f.anchor == Some(anchor) || (!matches!(anchor, Anchor::Corner(_)) && !matches!(f.anchor, Some(Anchor::Corner(_)))) {
            // already open here: a click makes a hover-opened flyout sticky and focused
            if sticky && !f.sticky {
                f.sticky = true;
                drop(f);
                focus(app);
            }
            return;
        }
    }
    if f.open {
        // open on another monitor (or re-hovered during the close fade): move it, no fade
        let gen = f.generation;
        finish_close(&mut f, gen);
        let _ = app.emit_to("flyout", "close", serde_json::json!({ "instant": true, "generation": gen }));
    }
    let fg = crate::actions::capture_foreground();
    if fg != f.hwnd && fg != 0 { f.prev_foreground = fg; }
    let mons = corners::monitors();
    let (cx, cy) = anchor.rect().center();
    let Some(m) = monitor_at(&mons, cx, cy) else { return };
    f.scale = m.scale;
    let gap = (12.0 * m.scale) as i32;
    f.max_h = (m.work.b - m.work.t - 2 * gap).max(200);
    let (w, _) = f.size();
    f.from_top = cy < (m.bounds.t + m.bounds.b) / 2;
    f.x = (cx - w / 2).clamp(m.work.l + gap, (m.work.r - w - gap).max(m.work.l + gap));
    f.edge = if f.from_top { m.work.t + gap } else { m.work.b - gap };
    win::cloak(f.hw(), true); // revealed once the page has drawn its first frames
    f.place();
    f.open = true;
    f.closing = false;
    f.revealed = false;
    f.sticky = sticky;
    f.anchor = Some(anchor);
    f.outside_since = None;
    f.generation += 1;
    f.trigger_at = Some(Instant::now());
    let payload = serde_json::json!({ "fromTop": f.from_top, "sticky": sticky, "generation": f.generation });
    drop(f);
    let _ = app.emit_to("flyout", "open", payload);
}

fn finish_close(f: &mut Fly, gen: u64) {
    if gen != f.generation { return; }
    win::cloak(f.hw(), true);
    f.open = false;
    f.closing = false;
    f.revealed = false;
    f.sticky = false;
    f.keep_open = false;
    f.holds = 0;
    f.anchor = None;
}

/// Starts the close (the page fades out, then calls `closed`), or closes at once.
pub fn close(app: &AppHandle, instant: bool) {
    let sh = app.state::<Shared>();
    let mut f = sh.fly.lock().unwrap();
    if !f.open || (f.closing && !instant) { return; }
    f.closing = true;
    f.keep_open = false;
    let gen = f.generation;
    if instant { finish_close(&mut f, gen); }
    drop(f);
    let _ = app.emit_to("flyout", "close", serde_json::json!({ "instant": instant, "generation": gen }));
}

/// The page finished its close fade.
pub fn closed(app: &AppHandle, generation: u64) {
    let sh = app.state::<Shared>();
    let mut f = sh.fly.lock().unwrap();
    if f.open && f.closing { finish_close(&mut f, generation); }
}

/// The page has drawn the start of its open animation: uncloak, and focus it if sticky.
pub fn ready(app: &AppHandle, generation: u64) {
    let sh = app.state::<Shared>();
    let mut f = sh.fly.lock().unwrap();
    if !f.open || f.closing || f.revealed || f.generation != generation { return; }
    f.revealed = true;
    win::cloak(f.hw(), false);
    if let Some(t) = f.trigger_at.take() {
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        f.timings.push(ms);
        if !f.first_logged {
            f.first_logged = true;
            let since = f.started.elapsed().as_secs_f64() * 1000.0;
            sh.store.log("startup.log", &format!("first open visible {since:.0} ms after process start, {ms:.0} ms after the trigger"));
        }
    }
    let sticky = f.sticky;
    drop(f);
    if sticky { focus(app); }
}

fn focus(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("flyout") {
        let _ = w.set_focus();
    }
    let _ = app.emit_to("flyout", "focus-search", ());
}

/// The page's content size changed (logical px): resize, keeping the anchored edge still.
pub fn set_size(app: &AppHandle, width: f64, height: f64) {
    let sh = app.state::<Shared>();
    let mut f = sh.fly.lock().unwrap();
    let changed_w = (f.width - width).abs() > 0.5;
    f.width = width;
    f.content_h = height.ceil();
    if f.open {
        if changed_w {
            // keep it centred where it was
            let (old_w, _) = (win::window_rect(f.hw()).r - f.x, 0);
            let (w, _) = f.size();
            f.x += (old_w - w) / 2;
        }
        f.place();
    }
}

pub fn is_open(app: &AppHandle) -> bool {
    let __s = app.state::<Shared>(); let f = __s.fly.lock().unwrap();
    f.open && !f.closing
}

/// The window lost focus: a click-opened flyout closes, as a menu would.
pub fn focus_changed(app: &AppHandle, focused: bool) {
    let sh = app.state::<Shared>();
    let mut f = sh.fly.lock().unwrap();
    if focused {
        if f.open { f.sticky = true; }
        return;
    }
    let close_now = f.open && !f.closing && f.sticky && !f.keep_open && f.holds == 0;
    drop(f);
    if close_now { close(app, false); }
}

pub fn hold(app: &AppHandle, on: bool) {
    let sh = app.state::<Shared>();
    let mut f = sh.fly.lock().unwrap();
    f.holds = (f.holds + if on { 1 } else { -1 }).max(0);
    f.outside_since = None;
}

/// Watches the cursor every 50 ms: hot corners, and closing when the pointer has left.
pub fn watch(app: AppHandle) {
    std::thread::spawn(move || {
        let mut mons = corners::monitors();
        let mut refreshed = Instant::now();
        let mut watcher = corners::Watcher::new();
        loop {
            std::thread::sleep(Duration::from_millis(50));
            if refreshed.elapsed() > Duration::from_secs(4) { mons = corners::monitors(); refreshed = Instant::now(); }
            let (x, y) = win::cursor();
            let sh = app.state::<Shared>();
            let (spots, dwell, close_delay) = {
                let c = sh.cfg.lock().unwrap();
                (c.settings.hot_spots.clone().unwrap_or_default(), c.settings.hot_corner_delay_ms, c.settings.close_delay_ms)
            };
            if let Some(zone) = watcher.tick(&spots, &mons, dwell, x, y) {
                // Opening moves the window with SetWindowPos, which waits for the main thread
                // (it owns the window). Doing that here while holding `fly` deadlocked against a
                // page command on the main thread waiting for `fly` (2.0.0 hang), so the main
                // thread does it.
                let a = app.clone();
                let _ = app.run_on_main_thread(move || open(&a, Anchor::Corner(zone), false));
                continue;
            }

            // Hovering away closes it even after a click inside; only the keep-open pin, a drag,
            // an open menu or a rename in progress hold it open.
            let mut f = sh.fly.lock().unwrap();
            if !f.open || f.closing || !f.revealed || f.keep_open || f.holds > 0 { f.outside_since = None; continue; }
            let wr = win::window_rect(f.hw());
            let mut inside = wr.inflate(10).contains(x, y);
            match f.anchor {
                Some(Anchor::Corner(c)) if !inside => inside = c.union(&wr).contains(x, y),
                Some(Anchor::Tray(ir)) if !inside => {
                    // icon, plus the strip between it and the flyout
                    let corridor = Rect { l: ir.l.min(wr.l), r: ir.r.max(wr.r), t: ir.t.min(wr.b), b: ir.b.max(wr.t) };
                    inside = ir.inflate(4).contains(x, y) || (corridor.contains(x, y) && x >= ir.l - 40 && x <= ir.r + 40);
                }
                _ => {}
            }
            if inside { f.outside_since = None; continue; }
            let since = *f.outside_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_millis(close_delay.max(0) as u64) {
                f.outside_since = None;
                drop(f);
                let a = app.clone();
                let _ = app.run_on_main_thread(move || close(&a, false));
            }
        }
    });
}
