//! Edge Launcher (TrayLauncher up to 2.0.1): a launcher that opens from the tray icon or a hot corner of any monitor.
//!
//! Switches: --data <folder> (a separate copy on other tiles), --quit, --open, --corner N,
//! --run "Name" (repeatable), --bench N, --style <name>, --theme <name>.
mod actions;
mod config;
mod corners;
mod fileinfo;
mod flyout;
mod homeassistant;
mod icons;
mod instance;
mod jumplists;
mod menus;
mod paths;
mod placement;
mod startup;
mod streamdeck;
mod update;
mod win;

use config::{Config, Item, Store};
use flyout::{Anchor, Fly};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use win::Rect;

pub struct Shared {
    pub store: Store,
    pub cfg: Mutex<Config>,
    pub fly: Mutex<Fly>,
    pub menu: Mutex<menus::MenuCtx>,
    pub update: Mutex<Option<update::DesktopUpdate>>,
    pub ha: Mutex<HashMap<String, String>>,
    pub boot: Boot,
    pub tray_rect: Mutex<Option<Rect>>,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Boot {
    pub version: String,
    pub data_folder: String,
    pub is_override: bool,
    pub installed: bool,
    pub style_override: Option<String>,
    pub theme_override: Option<String>,
    pub problem: Option<String>,
    #[serde(skip)]
    pub open: bool,
    #[serde(skip)]
    pub corner: Option<usize>,
    #[serde(skip)]
    pub bench: usize,
    #[serde(skip)]
    pub run: Vec<String>,
    /// --settings [section]: open the settings window at start.
    #[serde(skip)]
    pub settings: Option<String>,
}

// ------------------------------------------------------------------------------ config helpers

pub(crate) fn find_item(app: &AppHandle, id: &str) -> Option<Item> {
    let __s = app.state::<Shared>(); let c = __s.cfg.lock().unwrap();
    c.groups.iter().flat_map(|g| g.items.iter()).find(|i| i.id == id).cloned()
}

/// Changes the config, saves it and tells both windows.
pub(crate) fn mutate(app: &AppHandle, f: impl FnOnce(&mut Config)) {
    let sh = app.state::<Shared>();
    let cfg = {
        let mut c = sh.cfg.lock().unwrap();
        f(&mut c);
        c.clone()
    };
    after_change(app, &cfg);
}

fn after_change(app: &AppHandle, cfg: &Config) {
    let sh = app.state::<Shared>();
    if let Err(e) = sh.store.save(cfg) { sh.store.log("error.log", &format!("saving config.json: {e}")); }
    if !sh.store.is_override {
        if let Some(want) = cfg.settings.start_with_windows {
            if startup::enabled() != want || (want && startup::is_installed() && !startup::points_here()) { startup::set(want); }
        } else if startup::enabled() && startup::is_installed() && !startup::points_here() {
            // Not chosen in settings yet (1.0 left it unset): an installed copy takes over the
            // existing sign-in entry, which may still name 1.0 or an old build folder.
            startup::set(true);
        }
    }
    homeassistant::configure(cfg.settings.home_assistant_credential.clone(), cfg.settings.home_assistant_url.clone(), cfg.settings.home_assistant_token.clone());
    icons::clear_cache();
    refresh_tray(app);
    let _ = app.emit("config", cfg);
}

pub(crate) fn error_box(app: &AppHandle, text: &str) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    app.dialog().message(text).title("Edge Launcher").kind(MessageDialogKind::Error).show(|_| {});
}

/// Opens a URL, file or folder with its default handler.
pub(crate) fn actions_open_url(target: &str) {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let t = target.to_string();
    std::thread::spawn(move || unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(t), None, None, SW_SHOWNORMAL);
    });
}

pub(crate) fn set_update(app: &AppHandle, found: Option<update::DesktopUpdate>) {
    *app.state::<Shared>().update.lock().unwrap() = found.clone();
    if let Some(tray) = app.tray_by_id("main") {
        let tip = match &found { Some(u) => format!("Edge Launcher: version {} is ready", u.version), None => "Edge Launcher".into() };
        let _ = tray.set_tooltip(Some(tip));
    }
    refresh_tray(app);
    let _ = app.emit("update", found);
}

// ------------------------------------------------------------------------------ running items

pub(crate) fn run_item_by_id(app: &AppHandle, id: &str, admin: bool) {
    let Some(item) = find_item(app, id) else { return };
    let prev = app.state::<Shared>().fly.lock().unwrap().prev_foreground;
    flyout::close(app, true);
    let app = app.clone();
    if item.kind == "HomeAssistant" {
        tauri::async_runtime::spawn(async move { ha_press(app, item).await });
        return;
    }
    std::thread::spawn(move || {
        if let Err(e) = actions::run(&item, admin, prev) {
            error_box(&app, &format!("Couldn't run \"{}\".\n\n{e}", item.name));
        }
    });
}

/// A Home Assistant tile: on when off; off (after asking) when on. Then follow the state for up
/// to 2 minutes: a wake-on-LAN switch only reads "on" once the PC boots and answers ping.
async fn ha_press(app: AppHandle, item: Item) {
    let before = app.state::<Shared>().ha.lock().unwrap().get(&item.target).cloned();
    let on = before.as_deref() == Some("on");
    if on && item.arguments.as_deref().unwrap_or("").is_empty() {
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog().message(format!("Turn off {}?", item.name)).title("Edge Launcher").kind(MessageDialogKind::Info)
            .buttons(MessageDialogButtons::OkCancel).show(move |ok| { let _ = tx.send(ok); });
        if !rx.await.unwrap_or(false) { return; }
    }
    match homeassistant::set(&item.target, !on).await {
        Ok(state) => set_ha(&app, &item.target, &state),
        Err(e) => { error_box(&app, &format!("Couldn't switch \"{}\".\n\n{e}", item.name)); return; }
    }
    for _ in 0..24 {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let s = homeassistant::states(vec![item.target.clone()]).await;
        if let Some(v) = s.get(&item.target) {
            set_ha(&app, &item.target, v);
            if Some(v) != before.as_ref() { return; }
        }
    }
}

fn set_ha(app: &AppHandle, entity: &str, state: &str) {
    app.state::<Shared>().ha.lock().unwrap().insert(entity.to_string(), state.to_string());
    let _ = app.emit("ha", serde_json::json!({ entity: state }));
}

// ------------------------------------------------------------------------------ settings window

pub(crate) fn open_settings(app: &AppHandle, section: Option<String>) {
    flyout::close(app, true);
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        if let Some(s) = section { let _ = app.emit_to("settings", "section", s); }
        return;
    }
    let url = match &section { Some(s) => format!("settings?section={}", encode(s)), None => "settings".into() };
    let app2 = app.clone();
    // Built off the main thread's call stack: window creation from a menu handler can deadlock.
    std::thread::spawn(move || {
        let w = WebviewWindowBuilder::new(&app2, "settings", WebviewUrl::App(url.into()))
            .title("Edge Launcher settings")
            .inner_size(1040.0, 740.0)
            .min_inner_size(720.0, 520.0)
            .transparent(true)
            .effects(tauri::window::EffectsBuilder::new().effect(tauri::window::Effect::Mica).build())
            .visible(false)
            .center()
            .build();
        if let Err(e) = w { app2.state::<Shared>().store.log("error.log", &format!("settings window: {e}")); }
    });
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.:".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

// ------------------------------------------------------------------------------ tray

fn tray_anchor(app: &AppHandle) -> Option<Rect> {
    let r = app.tray_by_id("main").and_then(|t| t.rect().ok().flatten()).map(|r| {
        let p = r.position.to_physical::<i32>(1.0);
        let s = r.size.to_physical::<i32>(1.0);
        Rect { l: p.x, t: p.y, r: p.x + s.width, b: p.y + s.height }
    });
    r.filter(|r| r.r > r.l).or(*app.state::<Shared>().tray_rect.lock().unwrap())
}

/// Where to open when there's no corner or icon to anchor to: the tray icon, else the primary
/// monitor's bottom-right corner.
fn default_anchor(app: &AppHandle) -> Anchor {
    if let Some(r) = tray_anchor(app) { return Anchor::Tray(r); }
    let mons = corners::monitors();
    let m = mons.iter().find(|m| m.primary).or(mons.first());
    Anchor::Free(m.map(|m| corners::zone_of(&m.bounds, "BottomRight")).unwrap_or_default())
}

fn refresh_tray(app: &AppHandle) {
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let (Some(tray), Ok(menu)) = (app2.tray_by_id("main"), menus::main_menu(&app2)) {
            let _ = tray.set_menu(Some(menu));
        }
    });
}

fn build_tray(app: &AppHandle) -> tauri::Result<TrayIcon> {
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().cloned().ok_or(tauri::Error::InvalidIcon(std::io::Error::other("no icon")))?)
        .tooltip("Edge Launcher")
        .menu(&menus::main_menu(app)?)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, e| {
            let app = tray.app_handle();
            let to_rect = |rect: &tauri::Rect| {
                let p = rect.position.to_physical::<i32>(1.0);
                let s = rect.size.to_physical::<i32>(1.0);
                Rect { l: p.x, t: p.y, r: p.x + s.width, b: p.y + s.height }
            };
            match e {
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } => {
                    let r = to_rect(&rect);
                    *app.state::<Shared>().tray_rect.lock().unwrap() = Some(r);
                    let (open, sticky) = { let __s = app.state::<Shared>(); let f = __s.fly.lock().unwrap(); (f.open && !f.closing, f.sticky) };
                    if open && sticky { flyout::close(app, false) } else { flyout::open(app, Anchor::Tray(r), true) }
                }
                TrayIconEvent::Enter { rect, .. } => {
                    let r = to_rect(&rect);
                    *app.state::<Shared>().tray_rect.lock().unwrap() = Some(r);
                    // Hover opening is optional (off by default); a click always opens.
                    if app.state::<Shared>().cfg.lock().unwrap().settings.open_on_tray_hover { flyout::open(app, Anchor::Tray(r), false); }
                }
                _ => {}
            }
        })
        .build(app)
}

// ------------------------------------------------------------------------------ commands

#[tauri::command]
fn boot_info(state: State<Shared>) -> Boot { state.boot.clone() }

#[tauri::command]
fn get_config(state: State<Shared>) -> Config { state.cfg.lock().unwrap().clone() }

#[tauri::command]
fn save_config(app: AppHandle, state: State<Shared>, config: Config) {
    *state.cfg.lock().unwrap() = config.clone();
    after_change(&app, &config);
}

#[tauri::command]
fn look() -> win::SystemLook {
    let mut l = win::system_look();
    // --accent #rrggbb: the settings window in a fixed accent (website screenshots), not this PC's.
    let args: Vec<String> = std::env::args().collect();
    if let Some(a) = arg_after(&args, "--accent").filter(|a| a.len() == 7 && a.starts_with('#')) {
        l.accent_dark = a.clone();
        l.accent_light = a;
    }
    l
}

/// The page's colours decide the glass: tint (AABBGGRR), dark frame, corner shape.
#[tauri::command]
fn set_backdrop(window: tauri::WebviewWindow, dark: bool, tint: u32, acrylic: bool, round: bool) {
    if let Ok(h) = window.hwnd() {
        let hw = win::hwnd(h.0 as isize);
        win::frame(hw, dark, round);
        win::acrylic(hw, acrylic, tint);
    }
}

#[tauri::command]
fn set_size(app: AppHandle, width: f64, height: f64) { flyout::set_size(&app, width, height); }

#[tauri::command]
fn ready(app: AppHandle, generation: u64) { flyout::ready(&app, generation); }

#[tauri::command]
fn closed(app: AppHandle, generation: u64) { flyout::closed(&app, generation); }

#[tauri::command]
fn close_flyout(app: AppHandle, instant: bool) { flyout::close(&app, instant); }

#[tauri::command]
fn hold(app: AppHandle, on: bool) { flyout::hold(&app, on); }

#[tauri::command]
fn set_keep_open(state: State<Shared>, on: bool) -> bool {
    let mut f = state.fly.lock().unwrap();
    f.keep_open = on;
    f.outside_since = None;
    f.keep_open
}

#[tauri::command]
fn keep_open(state: State<Shared>) -> bool { state.fly.lock().unwrap().keep_open }

#[tauri::command]
async fn icon(custom: Option<String>, kind: String, target: String, size: Option<i32>) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || icons::for_item(custom.as_deref(), &kind, &target, size.unwrap_or(64))).await.ok().flatten()
}

#[tauri::command]
fn run_item(app: AppHandle, id: String, admin: bool) { run_item_by_id(&app, &id, admin); }

/// Reads every Home Assistant tile's state; a failure shows as "unavailable" (amber dot).
#[tauri::command]
async fn ha_refresh(app: AppHandle) -> HashMap<String, String> {
    let entities: Vec<String> = {
        let __s = app.state::<Shared>(); let c = __s.cfg.lock().unwrap();
        c.groups.iter().flat_map(|g| g.items.iter()).filter(|i| i.kind == "HomeAssistant").map(|i| i.target.clone()).collect()
    };
    if entities.is_empty() { return HashMap::new(); }
    let states = homeassistant::states(entities).await;
    app.state::<Shared>().ha.lock().unwrap().extend(states.clone());
    let _ = app.emit("ha", &states);
    states
}

#[tauri::command]
fn ha_cached(state: State<Shared>) -> HashMap<String, String> { state.ha.lock().unwrap().clone() }

#[tauri::command]
fn ha_protect(token: String) -> Result<String, String> { homeassistant::protect(&token) }

#[tauri::command]
async fn ha_test() -> Result<String, String> { homeassistant::test().await }

/// Tests an address and token typed in Settings before they are saved.
#[tauri::command]
async fn ha_test_with(url: String, token: String) -> Result<String, String> { homeassistant::test_with(&url, &token).await }

#[tauri::command]
fn ha_credential_path() -> String { homeassistant::credential_path() }

/// Pops a native menu at the pointer (or at x,y in the window's logical coordinates).
fn popup(app: &AppHandle, menu: Option<tauri::menu::Menu<tauri::Wry>>, at: Option<(f64, f64)>) {
    let Some(menu) = menu else { return };
    let Some(w) = app.get_webview_window("flyout") else { return };
    flyout::hold(app, true);
    let _ = match at {
        Some((x, y)) => w.popup_menu_at(&menu, tauri::LogicalPosition::new(x, y)),
        None => w.popup_menu(&menu),
    };
    // TrackPopupMenu returns once the menu has closed; the click (if any) arrives as an event.
    flyout::hold(app, false);
}

#[tauri::command]
fn tile_menu(app: AppHandle, id: String) { let m = menus::tile_menu(&app, &id).ok().flatten(); popup(&app, m, None); }

#[tauri::command]
fn group_menu(app: AppHandle, id: String) { let m = menus::group_menu(&app, &id).ok().flatten(); popup(&app, m, None); }

#[tauri::command]
fn more_menu(app: AppHandle, x: f64, y: f64) { let m = menus::main_menu(&app).ok(); popup(&app, m, Some((x, y))); }

#[tauri::command]
fn settings(app: AppHandle, section: Option<String>) { open_settings(&app, section); }

#[tauri::command]
fn monitors() -> Vec<corners::Monitor> { corners::monitors() }

#[tauri::command]
fn startup_enabled() -> bool { startup::enabled() }

/// Items for files dropped from Explorer: .url files become links, exes take their description.
#[tauri::command]
fn items_from_paths(paths: Vec<String>) -> Vec<Item> { paths.iter().map(|p| item_from_path(p)).collect() }

fn item_from_path(path: &str) -> Item {
    let p = std::path::Path::new(path);
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string());
    if path.to_ascii_lowercase().ends_with(".url") {
        if let Ok(text) = std::fs::read_to_string(p) {
            if let Some(url) = text.lines().find_map(|l| l.strip_prefix("URL=").or_else(|| l.strip_prefix("url="))) {
                let mut it = Item::new(&stem, "Url", url.trim());
                it.icon = Some(path.to_string());
                return it;
            }
        }
    }
    let name = if p.is_dir() { p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or(stem) } else { stem };
    let name = if path.to_ascii_lowercase().ends_with(".exe") {
        fileinfo::description(path).filter(|d| !d.trim().is_empty() && d.chars().count() <= 28).map(|d| d.trim().to_string()).unwrap_or(name)
    } else { name };
    Item::new(&name, "App", path)
}

#[tauri::command]
fn new_id() -> String { config::fresh_id() }

#[tauri::command]
fn open_path(target: String) { actions_open_url(&target); }

#[tauri::command]
fn data_folder(state: State<Shared>) -> String { state.store.folder.display().to_string() }

#[tauri::command]
fn streamdeck_scan(state: State<Shared>) -> Result<Vec<streamdeck::Candidate>, String> {
    let existing: std::collections::HashSet<String> = state.cfg.lock().unwrap().groups.iter()
        .flat_map(|g| g.items.iter()).filter_map(|i| i.source_id.clone()).collect();
    streamdeck::scan_marked(&state.store.icons(), &existing)
}

#[tauri::command]
fn quit(app: AppHandle) { app.exit(0); }

/// Script errors from either window, so a broken page shows up in error.log.
#[tauri::command]
fn log_js(state: State<Shared>, window: tauri::WebviewWindow, message: String) {
    let msg: String = message.chars().take(2000).collect();
    state.store.log("error.log", &format!("[{}] {}", window.label(), msg));
}

// ------------------------------------------------------------------------------ start

fn arg_after(args: &[String], k: &str) -> Option<String> {
    args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned()
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let data = arg_after(&args, "--data").map(|d| std::path::absolute(&d).map(|p| p.display().to_string()).unwrap_or(d));
    let suffix = instance::suffix_for(data.as_deref());
    let inst = match instance::start(&suffix, args.iter().any(|a| a == "--quit")) {
        instance::Start::First(i) => i,
        instance::Start::Signalled => return,
    };

    let store = Store { folder: data.clone().map(Into::into).unwrap_or_else(config::default_folder), is_override: data.is_some() };
    let (mut cfg, problem) = store.load();
    let mons = corners::monitors();
    corners::migrate(&mut cfg.settings, &mons);
    if !store.is_override {
        if startup::is_installed() { startup::migrate_old_name(); }
        if let Some(want) = cfg.settings.start_with_windows {
            // An installed copy also repoints the entry, which may still name an older build folder.
            if startup::enabled() != want || (want && startup::is_installed() && !startup::points_here()) { startup::set(want); }
        } else if startup::enabled() && startup::is_installed() && !startup::points_here() {
            // Not chosen in settings yet (1.0 left it unset): an installed copy takes over the
            // existing sign-in entry, which may still name 1.0 or an old build folder.
            startup::set(true);
        }
    }
    homeassistant::configure(cfg.settings.home_assistant_credential.clone(), cfg.settings.home_assistant_url.clone(), cfg.settings.home_assistant_token.clone());
    let _ = store.save(&cfg);
    // The app version is tauri.conf.json's (build-windows.ps1 -Version overrides it), not Cargo's.
    let context = tauri::generate_context!();
    let version = context.package_info().version.to_string();
    store.log("startup.log", &format!(
        "Edge Launcher {} started from {}; {} items, {} hot corners, style {}, run key {}",
        version,
        std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
        cfg.groups.iter().map(|g| g.items.len()).sum::<usize>(),
        cfg.settings.hot_spots.as_ref().map_or(0, |s| s.len()),
        cfg.settings.style,
        if startup::enabled() { "on" } else { "off" },
    ));

    let mut run = vec![];
    for (i, a) in args.iter().enumerate() { if a == "--run" { if let Some(n) = args.get(i + 1) { run.push(n.clone()); } } }
    let boot = Boot {
        version: version.clone(),
        data_folder: store.folder.display().to_string(),
        is_override: store.is_override,
        installed: startup::is_installed(),
        style_override: arg_after(&args, "--style"),
        theme_override: arg_after(&args, "--theme"),
        problem,
        open: args.iter().any(|a| a == "--open"),
        corner: arg_after(&args, "--corner").and_then(|n| n.parse().ok()),
        bench: arg_after(&args, "--bench").and_then(|n| n.parse().ok()).unwrap_or(0),
        settings: args.iter().position(|a| a == "--settings")
            .map(|i| args.get(i + 1).filter(|s| !s.starts_with("--")).cloned().unwrap_or_else(|| "general".into())),
        run,
    };
    let shared = Shared {
        store,
        cfg: Mutex::new(cfg),
        fly: Mutex::new(Fly::new()),
        menu: Mutex::new(Default::default()),
        update: Mutex::new(None),
        ha: Mutex::new(HashMap::new()),
        boot,
        tray_rect: Mutex::new(None),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(shared)
        .invoke_handler(tauri::generate_handler![
            boot_info, get_config, save_config, look, set_backdrop, set_size, ready, closed, close_flyout, hold, set_keep_open, keep_open,
            icon, run_item, ha_refresh, ha_cached, ha_protect, ha_test, ha_test_with, ha_credential_path, tile_menu, group_menu, more_menu, settings, monitors,
            startup_enabled, items_from_paths, new_id, open_path, data_folder, streamdeck_scan, quit, loaded, log_js,
            update::update_check, update::update_install
        ])
        .on_menu_event(|app, e| menus::handle(app, e.id().as_ref()))
        .on_window_event(|window, e| {
            if window.label() != "flyout" { return; }
            match e {
                WindowEvent::Focused(f) => flyout::focus_changed(window.app_handle(), *f),
                WindowEvent::CloseRequested { api, .. } => api.prevent_close(),
                _ => {}
            }
        })
        .setup(move |app| {
            win::allow_dark_menus();
            let window = app.get_webview_window("flyout").expect("flyout window");
            let hw = win::hwnd(window.hwnd()?.0 as isize);
            app.state::<Shared>().fly.lock().unwrap().hwnd = hw.0 as isize;
            win::tool_window(hw);
            win::frame(hw, true, true);
            win::acrylic(hw, true, 0xC020_2020);
            // Shown once and afterwards only cloaked/uncloaked, so the page keeps rendering.
            win::cloak(hw, true);
            win::show_no_activate(hw);

            build_tray(app.handle())?;
            let h = app.handle().clone();
            let h2 = app.handle().clone();
            inst.listen(
                move || { let a = h.clone(); let _ = h.run_on_main_thread(move || flyout::open(&a, default_anchor(&a), true)); },
                move || h2.exit(0),
            );
            std::mem::forget(inst);
            flyout::watch(app.handle().clone());
            if !app.state::<Shared>().store.is_override { update::start_checks(app.handle().clone()); }
            // Read Home Assistant tiles once now, so the first open already shows their state.
            let h = app.handle().clone();
            tauri::async_runtime::spawn(async move { ha_refresh(h).await; });
            Ok(())
        })
        .build(context)
        .expect("error while starting Edge Launcher")
        .run(|app, e| {
            // Closing the settings window must not end the app; only Exit and --quit do.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = e {
                let _ = app;
                api.prevent_exit();
            }
        });
}

/// The flyout page has laid out its tiles: run the start-up switches.
#[tauri::command]
fn loaded(app: AppHandle, state: State<Shared>) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let mut first = false;
    ONCE.call_once(|| first = true);
    if !first { return; }
    let b = &state.boot;
    let zones = {
        let c = state.cfg.lock().unwrap();
        corners::zones(&c.settings.hot_spots.clone().unwrap_or_default(), &corners::monitors())
    };
    if let Some(sec) = &b.settings { open_settings(&app, Some(sec.clone())); }
    if b.open {
        flyout::open(&app, default_anchor(&app), false);
        state.fly.lock().unwrap().keep_open = true;
    }
    if let Some(z) = b.corner.and_then(|n| zones.get(n).copied()) {
        flyout::open(&app, Anchor::Corner(z), false);
        state.fly.lock().unwrap().keep_open = true;
    }
    if !b.run.is_empty() {
        let names = b.run.clone();
        let app2 = app.clone();
        std::thread::spawn(move || {
            for n in names {
                let item = {
                    let __s = app2.state::<Shared>(); let c = __s.cfg.lock().unwrap();
                    c.groups.iter().flat_map(|g| g.items.iter()).find(|i| i.name.eq_ignore_ascii_case(&n)).cloned()
                };
                if let Some(it) = item { let _ = actions::run_and_place(&it, false, 0); }
            }
        });
    }
    if b.bench > 0 {
        let runs = b.bench;
        let zone = zones.first().copied().unwrap_or_else(|| match default_anchor(&app) { Anchor::Corner(r) | Anchor::Tray(r) | Anchor::Free(r) => r });
        let app2 = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            for _ in 0..runs {
                let a = app2.clone();
                let _ = app2.run_on_main_thread(move || {
                    flyout::open(&a, Anchor::Corner(zone), false);
                    a.state::<Shared>().fly.lock().unwrap().keep_open = true;
                });
                std::thread::sleep(Duration::from_millis(1200));
                let a = app2.clone();
                let _ = app2.run_on_main_thread(move || flyout::close(&a, true));
                std::thread::sleep(Duration::from_millis(700));
            }
            let sh = app2.state::<Shared>();
            let mut t = sh.fly.lock().unwrap().timings.clone();
            t.sort_by(|a, b| a.total_cmp(b));
            if !t.is_empty() {
                let avg = t.iter().sum::<f64>() / t.len() as f64;
                sh.store.log("bench.log", &format!("bench {} opens: min {:.1} median {:.1} max {:.1} avg {:.1} ms (trigger to visible)",
                    t.len(), t[0], t[t.len() / 2], t[t.len() - 1], avg));
            }
            app2.exit(0);
        });
    }
}
