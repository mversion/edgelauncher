//! Reads Stream Deck 6/7 profiles (ProfilesV3, falling back to V2) and maps buttons to launcher
//! items. Port of StreamDeckImporter.cs (and the selection rules of ImportWindow.xaml.cs).
#![allow(dead_code)]

use crate::config::Item;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug)]
pub struct Candidate {
    /// "Profile", "Profile · page 2" or "Profile · Folder name": the group it lands in.
    pub group: String,
    pub title: String,
    /// The Stream Deck action UUID (com.elgato.streamdeck.system.open, ...).
    pub uuid: String,
    /// The button's own key image in the Stream Deck profile (or the plugin's default image).
    pub image_path: Option<String>,
    /// What it becomes; None when it can't run without Stream Deck. Name and SourceId are set,
    /// and Icon points at the key image copied into the icons folder.
    pub item: Option<Item>,
    /// Why it can't be imported, when `item` is None.
    pub reason: Option<String>,
    pub already_imported: bool,
    pub can_import: bool,
    /// Ticked by default: runnable and not imported before.
    pub selected: bool,
    /// One line for the list: the reason, "App · already imported" or "App: C:\...".
    pub detail: String,
}

const NAVIGATION_ACTIONS: &[&str] = &[
    "com.elgato.streamdeck.profile.backtoparent",
    "com.elgato.streamdeck.profile.openchild",
    "com.elgato.streamdeck.profile.rotate",
    "com.elgato.streamdeck.page.next",
    "com.elgato.streamdeck.page.previous",
    "com.elgato.streamdeck.page",
    "com.elgato.volume-controller.back-to-profile",
];

fn sd_root() -> PathBuf {
    crate::jumplists::roaming_app_data().join("Elgato").join("StreamDeck")
}

/// Every button of every profile, icons copied into `icons_dir` for the importable ones.
/// `already_imported` is false throughout; use `scan_marked` to mark earlier imports.
pub fn scan(icons_dir: &Path) -> Result<Vec<Candidate>, String> {
    scan_marked(icons_dir, &HashSet::new())
}

/// As `scan`, with buttons whose ActionID is in `existing_source_ids` (Item.source_id of the
/// current tiles) marked already imported and not ticked.
pub fn scan_marked(icons_dir: &Path, existing_source_ids: &HashSet<String>) -> Result<Vec<Candidate>, String> {
    let mut results = Vec::new();
    let sd = sd_root();
    let mut root = sd.join("ProfilesV3");
    if !root.is_dir() {
        root = sd.join("ProfilesV2");
    }
    if !root.is_dir() {
        return Ok(results);
    }
    let plugin_icons = load_plugin_icons(&sd);

    for profile_dir in subdirs(&root) {
        if !ext_is(&profile_dir, "sdProfile") {
            continue;
        }
        let mut profile_name = profile_dir.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(pm) = read_json(&profile_dir.join("manifest.json")) else { continue };
        if let Some(n) = pm.get("Name").and_then(Value::as_str) {
            profile_name = n.to_string();
        }
        if pm.get("PreconfiguredName").is_some() {
            continue; // plugin-installed stock profiles
        }
        let page_order: Vec<String> = pm
            .pointer("/Pages/Pages")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|p| p.as_str().unwrap_or("").to_string()).collect())
            .unwrap_or_default();

        let pages_dir = profile_dir.join("Profiles");
        if !pages_dir.is_dir() {
            continue;
        }

        let mut page_docs: Vec<(String, PathBuf, Value)> = Vec::new();
        for page_dir in subdirs(&pages_dir) {
            let mf = page_dir.join("manifest.json");
            if !mf.is_file() {
                continue;
            }
            if let Some(doc) = read_json(&mf) {
                let id = page_dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                page_docs.push((id, page_dir, doc));
            }
        }

        // Folder buttons point at a child page by id; use their titles to name those pages.
        let mut folder_names: HashMap<String, String> = HashMap::new();
        for (_, _, doc) in &page_docs {
            for a in actions(doc) {
                if str_of(a, "UUID") == Some("com.elgato.streamdeck.profile.openchild") {
                    if let Some(child) = a.get("Settings").filter(|s| s.is_object()).and_then(|s| str_of(s, "ProfileUUID")) {
                        folder_names.insert(child.to_lowercase(), title_of(a).unwrap_or_else(|| "Folder".into()));
                    }
                }
            }
        }

        for (id, dir, doc) in &page_docs {
            let idx = page_order.iter().position(|p| p.eq_ignore_ascii_case(id));
            let group = if let Some(f) = folder_names.get(&id.to_lowercase()) {
                format!("{profile_name} · {f}")
            } else if page_order.len() > 1 && idx.is_some_and(|i| i > 0) {
                format!("{profile_name} · page {}", idx.unwrap_or(0) + 1)
            } else {
                profile_name.clone()
            };

            for a in actions(doc) {
                let uuid = str_of(a, "UUID").unwrap_or("").to_string();
                if NAVIGATION_ACTIONS.iter().any(|n| n.eq_ignore_ascii_case(&uuid)) {
                    continue;
                }
                let action_id = str_of(a, "ActionID").map(str::to_string).unwrap_or_else(guid);
                let title = title_of(a).or_else(|| str_of(a, "Name").map(str::to_string)).unwrap_or_else(|| uuid.clone());

                let mut image: Option<PathBuf> = a
                    .get("States")
                    .and_then(Value::as_array)
                    .and_then(|s| s.first())
                    .and_then(|s| str_of(s, "Image"))
                    .map(|rel| dir.join(rel.replace('/', "\\")));
                if !image.as_ref().is_some_and(|p| p.is_file()) {
                    image = plugin_icons.get(&uuid.to_lowercase()).cloned();
                }

                let settings = a.get("Settings").filter(|s| s.is_object());
                let (mut item, reason) = map(&uuid, settings);
                let already = existing_source_ids.contains(&action_id);
                if let Some(it) = item.as_mut() {
                    it.source_id = Some(action_id.clone());
                    it.name = title.clone();
                    if !already {
                        // The deck's own key image wins over the shell icon, so the tile looks like the button.
                        it.icon = copy_icon(image.as_deref(), &format!("sd-{}", safe_name(&action_id)), icons_dir);
                    }
                }
                let detail = match &item {
                    None => reason.clone().unwrap_or_default(),
                    Some(it) if already => format!("{} · already imported", it.kind),
                    Some(it) => format!("{}: {}", it.kind, short(&it.target)),
                };
                let can_import = item.is_some();
                results.push(Candidate {
                    group: group.clone(),
                    title,
                    uuid,
                    image_path: image.map(|p| p.display().to_string()),
                    item,
                    reason,
                    already_imported: already,
                    can_import,
                    selected: can_import && !already,
                    detail,
                });
            }
        }
    }
    Ok(results)
}

fn short(s: &str) -> String {
    let s = s.replace('\n', " ");
    if s.chars().count() > 70 {
        format!("{}…", s.chars().take(70).collect::<String>())
    } else {
        s
    }
}

fn guid() -> String {
    let h = crate::config::fresh_id();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn safe_name(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

fn ext_is(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(ext))
}

fn subdirs(p: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(p)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default()
}

fn read_json(p: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(p).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// Each controller's actions, in the order the page lists them.
fn actions(doc: &Value) -> Vec<&Value> {
    let Some(ctrls) = doc.get("Controllers").and_then(Value::as_array) else { return vec![] };
    ctrls
        .iter()
        .filter_map(|c| c.get("Actions").and_then(Value::as_object))
        .flat_map(|m: &Map<String, Value>| m.values())
        .collect()
}

fn str_of<'a>(e: &'a Value, prop: &str) -> Option<&'a str> {
    e.as_object()?.get(prop)?.as_str()
}

fn is_true(s: Option<&Value>, prop: &str) -> bool {
    s.and_then(|s| s.get(prop)).and_then(Value::as_bool) == Some(true)
}

fn title_of(a: &Value) -> Option<String> {
    let t = a.get("States")?.as_array()?.first().and_then(|s| str_of(s, "Title"))?;
    if t.trim().is_empty() {
        return None;
    }
    Some(t.replace('\n', " ").trim().to_string())
}

fn int_of(s: Option<&Value>, prop: &str) -> Option<i64> {
    s?.get(prop)?.as_i64()
}

fn item(kind: &str, target: &str) -> Item {
    Item::new("", kind, target)
}

fn non_empty(s: Option<&str>) -> Option<String> {
    s.filter(|v| !v.is_empty()).map(str::to_string)
}

fn map(uuid: &str, s: Option<&Value>) -> (Option<Item>, Option<String>) {
    let st = |p: &str| s.and_then(|s| str_of(s, p));
    let ok = |it: Item| (Some(it), None);
    match uuid {
        "com.elgato.streamdeck.system.open" => {
            let (path, args) = split_command(st("path").unwrap_or(""));
            if path.is_empty() {
                return (None, Some("No path set".into()));
            }
            let mut it = item("App", &path);
            it.arguments = args;
            ok(it)
        }
        "com.elgato.streamdeck.system.website" => {
            let url = st("path").unwrap_or("");
            if url.is_empty() {
                return (None, Some("No URL set".into()));
            }
            ok(item("Url", url))
        }
        "com.elgato.streamdeck.system.text" => {
            let mut it = item("Text", st("pastedText").unwrap_or(""));
            it.append_enter = is_true(s, "isSendingEnter");
            ok(it)
        }
        "com.elgato.streamdeck.system.hotkey" | "com.elgato.streamdeck.system.hotkeyswitch" => {
            let chords = s.map(hotkeys).unwrap_or_default();
            if chords.is_empty() {
                return (None, Some("No hotkey set".into()));
            }
            ok(item(if uuid.ends_with("switch") { "HotkeySwitch" } else { "Hotkey" }, &chords.join("; ")))
        }
        "com.elgato.streamdeck.system.multimedia" => {
            let idx = int_of(s, "actionIdx").and_then(|v| i32::try_from(v).ok()).unwrap_or(0);
            const MAP: [&str; 7] = ["PlayPause", "Next", "Previous", "Stop", "VolumeUp", "VolumeDown", "Mute"];
            ok(item("Media", MAP[idx.clamp(0, MAP.len() as i32 - 1) as usize]))
        }
        "com.barraider.advancedlauncher" => {
            let app = st("application").unwrap_or("");
            if app.is_empty() {
                return (None, Some("No application set".into()));
            }
            let mut it = item("App", &app.replace('/', "\\"));
            it.arguments = non_empty(st("appArguments"));
            it.working_dir = non_empty(st("appStartIn"));
            it.run_as_admin = is_true(s, "runAsAdmin");
            ok(it)
        }
        "com.barraider.supermacro" => {
            let mut it = item("Macro", st("inputText").unwrap_or(""));
            it.key_delay_ms = delay(s);
            ok(it)
        }
        "com.barraider.supermacrotoggle" => {
            let mut it = item("MacroToggle", st("inputText").unwrap_or(""));
            it.alternate = st("secondaryText").map(str::to_string);
            it.key_delay_ms = delay(s);
            ok(it)
        }
        "com.elgato.volume-controller.auto-detection.volume-up" => ok(item("Media", "VolumeUp")),
        "com.elgato.volume-controller.auto-detection.volume-down" => ok(item("Media", "VolumeDown")),
        "com.elgato.volume-controller.auto-detection.mute" => ok(item("Media", "Mute")),
        "com.lostdomain.zoom.mutetoggle" => ok(item("Zoom", "Mute")),
        "com.lostdomain.zoom.videotoggle" => ok(item("Zoom", "Video")),
        "com.lostdomain.zoom.sharetoggle" => ok(item("Zoom", "Share")),
        "com.lostdomain.zoom.leave" => ok(item("Zoom", "Leave")),
        "com.lostdomain.zoom.focus" => ok(item("Zoom", "Focus")),
        _ if uuid.starts_with("com.elgato.volume-controller") => (None, Some("Per-app volume needs Stream Deck".into())),
        _ => (None, Some("Plugin action, needs Stream Deck to run".into())),
    }
}

fn delay(s: Option<&Value>) -> i32 {
    int_of(s, "delay").and_then(|v| i32::try_from(v).ok()).unwrap_or(10)
}

fn hotkeys(s: &Value) -> Vec<String> {
    let Some(hk) = s.get("Hotkeys").and_then(Value::as_array) else { return vec![] };
    hk.iter()
        .filter_map(|h| {
            let vk = h.get("VKeyCode").and_then(Value::as_i64).unwrap_or(-1);
            if vk <= 0 {
                return None;
            }
            let b = |p: &str| h.get(p).and_then(Value::as_bool) == Some(true);
            Some(crate::actions::format_chord(vk as i32, b("KeyCtrl"), b("KeyShift"), b("KeyOption"), b("KeyCmd")))
        })
        .collect()
}

/// Splits "\"C:\\x y\\app.exe\" --flag" into path and arguments.
pub fn split_command(raw: &str) -> (String, Option<String>) {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            let args = rest[end + 1..].trim();
            return (rest[..end].to_string(), if args.is_empty() { None } else { Some(args.to_string()) });
        }
    }
    (raw.to_string(), None)
}

/// Default key images declared by installed plugins, keyed by lower-case action UUID.
fn load_plugin_icons(sd: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    for dir in subdirs(&sd.join("Plugins")) {
        let Some(doc) = read_json(&dir.join("manifest.json")) else { continue };
        let Some(acts) = doc.get("Actions").and_then(Value::as_array) else { continue };
        for a in acts {
            let Some(uuid) = str_of(a, "UUID") else { continue };
            let img = a
                .get("States")
                .and_then(Value::as_array)
                .and_then(|s| s.first())
                .and_then(|s| str_of(s, "Image"))
                .or_else(|| str_of(a, "Icon"));
            let Some(img) = img else { continue };
            for cand in [format!("{img}@2x.png"), format!("{img}.png"), img.to_string()] {
                let p = dir.join(cand.replace('/', "\\"));
                if p.is_file() {
                    map.insert(uuid.to_lowercase(), p);
                    break;
                }
            }
        }
    }
    map
}

/// Copies the button image into our own folder so the item survives profile edits.
pub fn copy_icon(source: Option<&Path>, id: &str, icons_dir: &Path) -> Option<String> {
    let source = source.filter(|p| p.is_file())?;
    std::fs::create_dir_all(icons_dir).ok()?;
    let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let dest = icons_dir.join(format!("{id}{ext}"));
    std::fs::copy(source, &dest).ok()?;
    Some(dest.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_chords() {
        assert_eq!(split_command(r#""C:\x y\app.exe" --flag"#), (r"C:\x y\app.exe".to_string(), Some("--flag".to_string())));
        assert_eq!(split_command(r#" "C:\a.exe" "#), (r"C:\a.exe".to_string(), None));
        assert_eq!(split_command(r"C:\a.exe -x"), (r"C:\a.exe -x".to_string(), None));
    }

    /// Scans the real Stream Deck profiles; icons go to a scratch folder, not the app's.
    #[test]
    #[ignore]
    fn scan_real() {
        let icons = std::env::temp_dir().join("traylauncher-sd-test");
        let store = crate::config::Store { folder: crate::config::default_folder(), is_override: true };
        let (cfg, _) = store.load();
        let existing: HashSet<String> = cfg.groups.iter().flat_map(|g| g.items.iter()).filter_map(|i| i.source_id.clone()).collect();
        let list = scan_marked(&icons, &existing).unwrap();
        let runnable = list.iter().filter(|c| c.can_import).count();
        let already = list.iter().filter(|c| c.already_imported).count();
        let icons_n = list.iter().filter(|c| c.item.as_ref().and_then(|i| i.icon.as_ref()).is_some()).count();
        for c in &list {
            println!("{} | {} | {} | {}", c.group, c.title, c.uuid, c.item.as_ref().map(|i| i.kind.as_str()).or(c.reason.as_deref()).unwrap_or(""));
        }
        println!("{} buttons, {} runnable, {} already imported, {} icons copied", list.len(), runnable, already, icons_n);
        let _ = std::fs::remove_dir_all(&icons);
    }
}
