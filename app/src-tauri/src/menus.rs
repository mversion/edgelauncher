//! Native right-click menus (tile, group, "..." and tray). Native so they are never clipped by the
//! flyout's edges and look like the rest of Windows. Ids are "<area>|<id>|<action>|<arg>".
use crate::config::{Config, Group, Item, PINNED};
use crate::{flyout, jumplists, placement, Shared};
use tauri::menu::{CheckMenuItem, IconMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::image::Image;
use tauri::{AppHandle, Emitter, Manager, Wry};

/// What the last tile menu offered, so a click can be acted on after the menu has closed.
#[derive(Default)]
pub struct MenuCtx {
    pub jump: Vec<jumplists::Entry>,
    pub windows: Vec<placement::WindowChoice>,
}

type R<T> = tauri::Result<T>;

fn item(app: &AppHandle, id: String, text: &str) -> R<MenuItem<Wry>> { MenuItem::with_id(app, id, text.replace('&', "&&"), true, None::<&str>) }
fn disabled(app: &AppHandle, text: &str) -> R<MenuItem<Wry>> { MenuItem::with_id(app, format!("x|{}", text.len()), text.replace('&', "&&"), false, None::<&str>) }
fn check(app: &AppHandle, id: String, text: &str, on: bool) -> R<CheckMenuItem<Wry>> { CheckMenuItem::with_id(app, id, text.replace('&', "&&"), true, on, None::<&str>) }
fn sep(app: &AppHandle) -> R<PredefinedMenuItem<Wry>> { PredefinedMenuItem::separator(app) }

fn find<'a>(cfg: &'a Config, id: &str) -> Option<(&'a Group, &'a Item)> {
    cfg.groups.iter().find_map(|g| g.items.iter().find(|i| i.id == id).map(|i| (g, i)))
}

fn small_icon(item: &Item) -> Option<Image<'static>> {
    let path = item.icon.clone().filter(|s| !s.is_empty()).or_else(|| crate::paths::resolve(&item.target))?;
    let (px, w, h) = crate::icons::rgba(&path, 16)?;
    Some(Image::new_owned(px, w, h))
}

pub fn tile_menu(app: &AppHandle, id: &str) -> R<Option<Menu<Wry>>> {
    let sh = app.state::<Shared>();
    let cfg = sh.cfg.lock().unwrap().clone();
    let Some((group, it)) = find(&cfg, id) else { return Ok(None) };
    let m = Menu::new(app)?;
    let k = |a: &str| format!("tile|{id}|{a}");
    m.append(&item(app, k("open"), "Open")?)?;

    // The app's own jump list (what right-clicking it in Start shows), right under Open: its
    // tasks, then each named category under a small heading.
    let cats = jumplists::for_item(it);
    let mut jump = vec![];
    let icon = if cats.iter().any(|c| !c.entries.is_empty()) { small_icon(it) } else { None };
    for cat in cats.iter().filter(|c| !c.entries.is_empty()) {
        m.append(&sep(app)?)?;
        if let Some(name) = &cat.name { m.append(&disabled(app, name)?)?; }
        for e in &cat.entries {
            let mid = k(&format!("jump|{}", jump.len()));
            match &icon {
                Some(img) => m.append(&IconMenuItem::with_id(app, mid, e.title.replace('&', "&&"), true, Some(img.clone()), None::<&str>)?)?,
                None => m.append(&item(app, mid, &e.title)?)?,
            }
            jump.push(e.clone());
        }
    }
    let mut windows = vec![];
    if it.kind == "App" {
        m.append(&sep(app)?)?;
        m.append(&item(app, k("admin"), "Run as administrator")?)?;
        if let Some(p) = crate::paths::resolve_existing(&it.target) {
            if std::path::Path::new(&p).exists() { m.append(&item(app, k("location"), "Open file location")?)?; }
        }
        // "Window position": save from one of the item's open windows, or clear.
        let sub = Submenu::new(app, "Window position", true)?;
        if let Some(p) = &it.placement {
            sub.append(&disabled(app, &format!("Opens at {}×{} at {},{}", p.width, p.height, p.x, p.y))?)?;
        }
        windows = placement::windows_for(it);
        if windows.is_empty() { sub.append(&disabled(app, "Open it, move it where you want, then save here")?)?; }
        for (i, w) in windows.iter().enumerate() {
            let title: String = if w.title.chars().count() > 40 { w.title.chars().take(40).collect::<String>() + "…" } else { w.title.clone() };
            sub.append(&item(app, k(&format!("place|{i}")), &format!("Save from \"{title}\"  ({}×{} at {},{})", w.width, w.height, w.x, w.y))?)?;
        }
        if it.placement.is_some() {
            sub.append(&sep(app)?)?;
            sub.append(&item(app, k("unplace"), "Clear saved position")?)?;
        }
        m.append(&sub)?;
    }
    m.append(&sep(app)?)?;
    if group.id == PINNED { m.append(&item(app, k("unpin"), "Unpin")?)?; } else { m.append(&item(app, k("pin"), "Pin to top")?)?; }
    let mv = Submenu::new(app, "Move to", true)?;
    for g in cfg.groups.iter().filter(|g| g.id != group.id && g.id != PINNED) {
        mv.append(&item(app, k(&format!("move|{}", g.id)), &g.name)?)?;
    }
    mv.append(&sep(app)?)?;
    mv.append(&item(app, k("movenew"), "New group…")?)?;
    m.append(&mv)?;
    m.append(&item(app, k("edit"), "Edit…")?)?;
    m.append(&item(app, k("remove"), "Remove")?)?;
    *sh.menu.lock().unwrap() = MenuCtx { jump, windows };
    Ok(Some(m))
}

pub fn group_menu(app: &AppHandle, id: &str) -> R<Option<Menu<Wry>>> {
    let cfg = app.state::<Shared>().cfg.lock().unwrap().clone();
    let Some(idx) = cfg.groups.iter().position(|g| g.id == id) else { return Ok(None) };
    let g = &cfg.groups[idx];
    let k = |a: &str| format!("group|{id}|{a}");
    let m = Menu::new(app)?;
    if g.id != PINNED {
        m.append(&item(app, k("rename"), "Rename")?)?;
        m.append(&item(app, k("collapse"), if g.collapsed { "Expand" } else { "Collapse" })?)?;
        if idx > 1 { m.append(&item(app, k("up"), "Move up")?)?; }
        if idx + 1 < cfg.groups.len() { m.append(&item(app, k("down"), "Move down")?)?; }
        m.append(&sep(app)?)?;
    }
    m.append(&item(app, k("add"), "Add item here…")?)?;
    m.append(&item(app, k("new"), "New group")?)?;
    if g.id != PINNED {
        m.append(&sep(app)?)?;
        m.append(&item(app, k("delete"), "Delete group")?)?;
    }
    Ok(Some(m))
}

pub const STYLES: [&str; 4] = ["Fluent", "Glass", "Material", "Mono"];
pub const THEMES: [&str; 11] = ["System", "Light", "Dark", "Midnight", "Graphite", "Forest", "Plum", "Nord", "Ink", "Paper", "Mint"];
const CORNER_LABELS: [(&str, &str); 4] = [("TopLeft", "Top left"), ("TopRight", "Top right"), ("BottomLeft", "Bottom left"), ("BottomRight", "Bottom right")];

/// The "..." menu, also the tray icon's right-click menu.
pub fn main_menu(app: &AppHandle) -> R<Menu<Wry>> {
    let sh = app.state::<Shared>();
    let cfg = sh.cfg.lock().unwrap().clone();
    let s = &cfg.settings;
    let k = |a: &str| format!("main||{a}");
    let m = Menu::new(app)?;
    if let Some(u) = sh.update.lock().unwrap().clone() {
        m.append(&item(app, k("update"), &format!("Update to version {}", u.version))?)?;
        m.append(&sep(app)?)?;
    }
    m.append(&item(app, k("settings"), "Settings…")?)?;
    m.append(&item(app, k("add"), "Add item…")?)?;
    m.append(&item(app, k("newgroup"), "New group")?)?;
    m.append(&item(app, k("import"), "Import from Stream Deck…")?)?;
    m.append(&sep(app)?)?;
    let cols = Submenu::new(app, "Columns", true)?;
    for c in 4..=8 { cols.append(&check(app, k(&format!("cols|{c}")), &c.to_string(), s.columns == c)?)?; }
    m.append(&cols)?;
    m.append(&check(app, k("labels"), "Show labels", s.show_labels)?)?;
    let style = Submenu::new(app, "Style", true)?;
    for n in STYLES { style.append(&check(app, k(&format!("style|{n}")), n, s.style == n)?)?; }
    m.append(&style)?;
    let theme = Submenu::new(app, "Theme", true)?;
    for (i, n) in THEMES.iter().enumerate() {
        if i == 3 { theme.append(&sep(app)?)?; } // palettes after the three that follow Windows
        theme.append(&check(app, k(&format!("theme|{n}")), n, s.theme == *n)?)?;
    }
    m.append(&theme)?;
    m.append(&check(app, k("acrylic"), "Acrylic background", s.acrylic)?)?;
    // "Hot corners" > one submenu per monitor, left to right > its four corners as toggles
    let hc = Submenu::new(app, "Hot corners", true)?;
    let spots = s.hot_spots.clone().unwrap_or_default();
    for mon in crate::corners::monitors() {
        let n = spots.iter().filter(|x| x.monitor == mon.id).count();
        let label = if n > 0 { format!("{}  ·  {n} on", mon.label) } else { mon.label.clone() };
        let sub = Submenu::new(app, label, true)?;
        for (c, l) in CORNER_LABELS {
            let on = spots.iter().any(|x| x.monitor == mon.id && x.corner == c);
            sub.append(&check(app, k(&format!("corner|{}|{c}", mon.id)), l, on)?)?;
        }
        hc.append(&sub)?;
    }
    m.append(&hc)?;
    m.append(&check(app, k("trayhover"), "Open when hovering the tray icon", s.open_on_tray_hover)?)?;
    m.append(&sep(app)?)?;
    let startup = s.start_with_windows.unwrap_or_else(crate::startup::enabled);
    m.append(&check(app, k("startup"), "Start with Windows", startup)?)?;
    m.append(&item(app, k("folder"), "Open settings folder")?)?;
    m.append(&item(app, k("about"), &format!("About Edge Launcher {}…", app.package_info().version))?)?;
    m.append(&item(app, k("exit"), "Exit")?)?;
    Ok(m)
}

// ------------------------------------------------------------------------------ acting on clicks

fn confirm(app: &AppHandle, text: String, then: impl FnOnce(&AppHandle) + Send + 'static) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    let app = app.clone();
    std::thread::spawn(move || {
        flyout::hold(&app, true);
        let ok = app.dialog().message(text).title("Edge Launcher").kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancel).blocking_show();
        flyout::hold(&app, false);
        if ok { then(&app); }
    });
}

pub fn handle(app: &AppHandle, id: &str) {
    let parts: Vec<&str> = id.split('|').collect();
    let (area, target, action) = (parts.first().copied().unwrap_or(""), parts.get(1).copied().unwrap_or(""), parts.get(2).copied().unwrap_or(""));
    let arg = parts.get(3).copied().unwrap_or("");
    let arg2 = parts.get(4).copied().unwrap_or("");
    let sh = app.state::<Shared>();
    match (area, action) {
        ("tile", "open") => crate::run_item_by_id(app, target, false),
        ("tile", "admin") => crate::run_item_by_id(app, target, true),
        ("tile", "jump") => {
            let entry = arg.parse::<usize>().ok().and_then(|i| sh.menu.lock().unwrap().jump.get(i).cloned());
            flyout::close(app, true);
            if let Some(e) = entry {
                let app = app.clone();
                std::thread::spawn(move || {
                    if let Err(err) = jumplists::launch(&e) { crate::error_box(&app, &format!("Couldn't open \"{}\".\n\n{err}", e.title)); }
                });
            }
        }
        ("tile", "location") => {
            let target_path = crate::find_item(app, target).map(|i| i.target);
            flyout::close(app, true);
            if let Some(t) = target_path { let _ = crate::actions::open_file_location(&t); }
        }
        ("tile", "place") => {
            let choice = arg.parse::<usize>().ok().and_then(|i| sh.menu.lock().unwrap().windows.get(i).cloned());
            if let Some(p) = choice.and_then(|w| placement::placement_of(w.hwnd)) {
                crate::mutate(app, |c| { if let Some(it) = item_mut(c, target) { it.placement = Some(p); } });
            }
        }
        ("tile", "unplace") => crate::mutate(app, |c| { if let Some(it) = item_mut(c, target) { it.placement = None; } }),
        ("tile", "pin") => crate::mutate(app, |c| pin(c, target)),
        ("tile", "unpin") => crate::mutate(app, |c| unpin(c, target)),
        ("tile", "move") => crate::mutate(app, |c| { if let Some(mut it) = take(c, target) { it.home_group = None; if let Some(g) = c.groups.iter_mut().find(|g| g.id == arg) { g.items.push(it); } } }),
        ("tile", "movenew") => {
            let gid = crate::config::fresh_id();
            let g2 = gid.clone();
            crate::mutate(app, |c| {
                if let Some(mut it) = take(c, target) {
                    it.home_group = None;
                    c.groups.push(Group { id: g2, name: "New group".into(), collapsed: false, items: vec![it], extra: Default::default() });
                }
            });
            let _ = app.emit_to("flyout", "rename-group", gid);
        }
        ("tile", "edit") => crate::open_settings(app, Some(format!("tile:{target}"))),
        ("tile", "remove") => crate::mutate(app, |c| { take(c, target); }),

        ("group", "rename") => { let _ = app.emit_to("flyout", "rename-group", target.to_string()); }
        ("group", "collapse") => crate::mutate(app, |c| { if let Some(g) = c.groups.iter_mut().find(|g| g.id == target) { g.collapsed = !g.collapsed; } }),
        ("group", "up") | ("group", "down") => crate::mutate(app, |c| {
            if let Some(i) = c.groups.iter().position(|g| g.id == target) {
                let j = if action == "up" { i.saturating_sub(1) } else { i + 1 };
                if j >= 1 && j < c.groups.len() { c.groups.swap(i, j); }
            }
        }),
        ("group", "add") => crate::open_settings(app, Some(format!("add:{}", if target == PINNED { "" } else { target }))),
        ("group", "new") | ("main", "newgroup") => new_group(app),
        ("group", "delete") => {
            let (name, n) = { let c = sh.cfg.lock().unwrap(); c.groups.iter().find(|g| g.id == target).map(|g| (g.name.clone(), g.items.len())).unwrap_or_default() };
            let t = target.to_string();
            let del = move |app: &AppHandle| crate::mutate(app, |c| c.groups.retain(|g| g.id != t));
            if n > 0 { confirm(app, format!("Delete \"{name}\" and its {n} item(s)?"), del); } else { del(app); }
        }

        ("main", "update") => {
            flyout::close(app, true);
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = crate::update::update_install(app.clone()).await { crate::error_box(&app, &format!("The update didn't install.\n\n{e}")); }
            });
        }
        ("main", "settings") => crate::open_settings(app, None),
        ("main", "add") => crate::open_settings(app, Some("add:".into())),
        ("main", "import") => crate::open_settings(app, Some("import".into())),
        ("main", "cols") => crate::mutate(app, |c| c.settings.columns = arg.parse().unwrap_or(5)),
        ("main", "labels") => crate::mutate(app, |c| c.settings.show_labels = !c.settings.show_labels),
        ("main", "style") => crate::mutate(app, |c| c.settings.style = arg.into()),
        ("main", "theme") => crate::mutate(app, |c| c.settings.theme = arg.into()),
        ("main", "acrylic") => crate::mutate(app, |c| c.settings.acrylic = !c.settings.acrylic),
        ("main", "corner") => crate::mutate(app, |c| {
            let spots = c.settings.hot_spots.get_or_insert_with(Vec::new);
            let before = spots.len();
            spots.retain(|s| !(s.monitor == arg && s.corner == arg2));
            if spots.len() == before { spots.push(crate::config::HotSpot { monitor: arg.into(), corner: arg2.into() }); }
        }),
        ("main", "trayhover") => crate::mutate(app, |c| c.settings.open_on_tray_hover = !c.settings.open_on_tray_hover),
        ("main", "startup") => crate::mutate(app, |c| {
            let now = c.settings.start_with_windows.unwrap_or_else(crate::startup::enabled);
            c.settings.start_with_windows = Some(!now);
        }),
        ("main", "folder") => {
            flyout::close(app, true);
            let f = sh.store.folder.clone();
            let _ = std::fs::create_dir_all(&f);
            crate::actions_open_url(&f.display().to_string());
        }
        ("main", "about") => { flyout::close(app, true); crate::actions_open_url("https://mversion.com/apps/edgelauncher/"); }
        ("main", "exit") => app.exit(0),
        _ => {}
    }
}

fn item_mut<'a>(c: &'a mut Config, id: &str) -> Option<&'a mut Item> {
    c.groups.iter_mut().flat_map(|g| g.items.iter_mut()).find(|i| i.id == id)
}

fn take(c: &mut Config, id: &str) -> Option<Item> {
    for g in c.groups.iter_mut() {
        if let Some(i) = g.items.iter().position(|x| x.id == id) { return Some(g.items.remove(i)); }
    }
    None
}

fn pin(c: &mut Config, id: &str) {
    let from = c.groups.iter().find(|g| g.items.iter().any(|i| i.id == id)).map(|g| g.id.clone());
    if let (Some(from), Some(mut it)) = (from, take(c, id)) {
        it.home_group = Some(from);
        if let Some(p) = c.groups.iter_mut().find(|g| g.id == PINNED) { p.items.push(it); }
    }
}

fn unpin(c: &mut Config, id: &str) {
    let Some(mut it) = take(c, id) else { return };
    let home = it.home_group.take();
    let idx = c.groups.iter().position(|g| Some(&g.id) == home.as_ref() && g.id != PINNED)
        .or_else(|| c.groups.iter().position(|g| g.id != PINNED));
    match idx {
        Some(i) => c.groups[i].items.insert(0, it),
        None => c.groups.push(Group { id: crate::config::fresh_id(), name: "Apps".into(), collapsed: false, items: vec![it], extra: Default::default() }),
    }
}

fn new_group(app: &AppHandle) {
    let gid = crate::config::fresh_id();
    let g2 = gid.clone();
    crate::mutate(app, |c| c.groups.push(Group { id: g2, name: "New group".into(), collapsed: false, items: vec![], extra: Default::default() }));
    let _ = app.emit_to("flyout", "rename-group", gid);
}
