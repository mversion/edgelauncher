//! The tiles and settings, in the same `config.json` the WPF version (1.0) wrote, so an upgrade
//! keeps everything. Keys are PascalCase; fields this version doesn't know are kept (`extra`).
//!
//! The data folder is %USERPROFILE%\.edgelauncher, not AppData: a program started from a Store
//! app (Claude is one) gets a private copy of AppData, so settings saved there by one copy were
//! invisible to a copy started normally. The user profile root isn't redirected. Up to 2.0.1 the
//! app was called TrayLauncher and used %USERPROFILE%\.traylauncher; the first start copies it.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub const PINNED: &str = "pinned";

fn t() -> bool { true }
fn five() -> i32 { 5 }
fn ten() -> i32 { 10 }
fn d350() -> i32 { 350 }
fn d200() -> i32 { 200 }
fn system() -> String { "System".into() }
fn fluent() -> String { "Fluent".into() }
fn all() -> String { "All".into() }
fn new_id() -> String {
    // 32 hex chars like .NET's Guid "N" format
    use std::time::{SystemTime, UNIX_EPOCH};
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let c = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as u128;
    let r = std::process::id() as u128;
    let mut x = n ^ (r << 64) ^ (c << 96) ^ c.wrapping_mul(0x9e3779b97f4a7c15);
    // splitmix-style scramble so consecutive ids don't look alike
    x = (x ^ (x >> 33)).wrapping_mul(0xff51afd7ed558ccd_c4ceb9fe1a85ec53);
    x ^= x >> 29;
    format!("{x:032x}")
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "PascalCase")]
pub struct Config {
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct Settings {
    #[serde(default = "five")]
    pub columns: i32,
    #[serde(default = "t")]
    pub show_labels: bool,
    /// System, Light, Dark or a named palette (Midnight, Graphite, ...).
    #[serde(default = "system")]
    pub theme: String,
    /// Fluent, Glass, Material or Mono: shape and motion, separate from colours.
    #[serde(default = "fluent")]
    pub style: String,
    #[serde(default = "t")]
    pub acrylic: bool,
    /// Saved here and re-applied at every start, not only written to the registry once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_with_windows: Option<bool>,
    #[serde(default = "d350")]
    pub close_delay_ms: i32,
    /// Superseded by `hot_spots`; only read once to migrate configs from before hot spots.
    #[serde(default = "all")]
    pub hot_corner: String,
    #[serde(default)]
    pub open_on_tray_hover: bool,
    /// PowerShell Export-Clixml credential: user name = Home Assistant address, password = token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_assistant_credential: Option<String>,
    /// Home Assistant address, when set in Settings instead of a credential file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_assistant_url: Option<String>,
    /// Long-lived token, encrypted for this Windows user (DPAPI), base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_assistant_token: Option<String>,
    /// Corners that open the flyout. None until migrated from `hot_corner`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hot_spots: Option<Vec<HotSpot>>,
    #[serde(default = "d200")]
    pub hot_corner_delay_ms: i32,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self { serde_json::from_str("{}").unwrap() }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct HotSpot {
    /// Monitor model code from its EDID (e.g. PHLC154), stable across reboots and rearranging.
    pub monitor: String,
    /// TopLeft, TopRight, BottomLeft or BottomRight.
    pub corner: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct Group {
    #[serde(default = "new_id")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct Item {
    #[serde(default = "new_id")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// App, Url, Hotkey, HotkeySwitch, Text, Macro, MacroToggle, Media, Zoom, HomeAssistant.
    #[serde(default = "app_kind")]
    pub kind: String,
    #[serde(default)]
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    /// Second chord / second macro for HotkeySwitch and MacroToggle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternate: Option<String>,
    #[serde(default)]
    pub run_as_admin: bool,
    #[serde(default)]
    pub append_enter: bool,
    #[serde(default = "ten")]
    pub key_delay_ms: i32,
    /// Custom icon file (png/ico/exe). Falls back to the target's shell icon, then a glyph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Group the item returns to when unpinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_group: Option<String>,
    /// Stream Deck ActionID, used to skip duplicates on re-import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    /// Where to put the window this item opens; applied after starting it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
fn app_kind() -> String { "App".into() }

impl Item {
    pub fn new(name: &str, kind: &str, target: &str) -> Item {
        let mut it: Item = serde_json::from_str("{}").unwrap();
        it.name = name.into();
        it.kind = kind.into();
        it.target = target.into();
        it
    }
}

/// Outer window rect in physical screen pixels, as GetWindowRect reports it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "PascalCase")]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Title when saved; also used to recognise the window if its process can't be matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

// ------------------------------------------------------------------------------- the data folder

pub fn default_folder() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into())).join(".edgelauncher")
}

/// Earlier data folders, newest first: TrayLauncher 1.0.x and 2.0.x (%USERPROFILE%\.traylauncher),
/// and TrayLauncher up to 2026-10-30 (AppData). Kept as they were, as a backup.
fn legacy_folders() -> Vec<PathBuf> {
    vec![
        PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into())).join(".traylauncher"),
        PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("TrayLauncher"),
    ]
}

pub struct Store {
    pub folder: PathBuf,
    /// Set by --data: a separate copy on other tiles (demo, screenshots), no migration, no Run key.
    pub is_override: bool,
}

impl Store {
    pub fn file(&self) -> PathBuf { self.folder.join("config.json") }
    pub fn icons(&self) -> PathBuf { self.folder.join("icons") }

    /// First run on the new folder: bring everything over from the newest earlier folder.
    fn migrate_legacy(&self) {
        if self.is_override || self.file().exists() { return; }
        let Some(legacy) = legacy_folders().into_iter().find(|f| f.join("config.json").exists()) else { return };
        copy_tree(&legacy, &self.folder);
    }

    /// A path saved under an earlier data folder (imported icons, the Home Assistant credential
    /// file), pointed at its copy here.
    fn rebase(&self, path: &str) -> Option<String> {
        let lower = path.to_lowercase();
        legacy_folders().iter().find_map(|f| {
            let prefix = format!("{}\\", f.display()).to_lowercase();
            lower.starts_with(&prefix).then(|| self.folder.join(&path[prefix.len()..]).display().to_string())
        })
    }

    pub fn load(&self) -> (Config, Option<String>) {
        self.migrate_legacy();
        let mut problem = None;
        let mut cfg = if self.file().exists() {
            match std::fs::read_to_string(self.file()).map_err(|e| e.to_string()).and_then(|s| {
                serde_json::from_str::<Config>(s.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
            }) {
                Ok(c) => c,
                Err(e) => {
                    // Keep the broken file for inspection rather than silently overwriting it.
                    let _ = std::fs::copy(self.file(), self.folder.join("config.json.broken"));
                    problem = Some(format!("config.json could not be read and was saved as config.json.broken.\n\n{e}"));
                    default_config()
                }
            }
        } else {
            default_config()
        };
        if !cfg.groups.iter().any(|g| g.id == PINNED) {
            cfg.groups.insert(0, Group { id: PINNED.into(), name: "Pinned".into(), collapsed: false, items: vec![], extra: Map::new() });
        }
        // Imported icons and the credential file may be saved under an earlier folder; point
        // them at the copies here.
        if !self.is_override {
            for it in cfg.groups.iter_mut().flat_map(|g| g.items.iter_mut()) {
                if let Some(p) = it.icon.as_deref().and_then(|i| self.rebase(i)) { it.icon = Some(p); }
            }
            if let Some(p) = cfg.settings.home_assistant_credential.as_deref().and_then(|c| self.rebase(c)) {
                cfg.settings.home_assistant_credential = Some(p);
            }
        }
        (cfg, problem)
    }

    pub fn save(&self, cfg: &Config) -> Result<(), String> {
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let tmp = self.folder.join("config.json.tmp");
        let mut text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
        text = text.replace("\n", "\r\n");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.file()).map_err(|e| e.to_string())
    }

    pub fn log(&self, file: &str, line: &str) {
        use std::io::Write;
        let _ = std::fs::create_dir_all(&self.folder);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.folder.join(file)) {
            let _ = writeln!(f, "{} {line}", now_text());
        }
    }
}

/// Copies a folder and its subfolders, keeping files that are already there.
fn copy_tree(from: &Path, to: &Path) {
    let _ = std::fs::create_dir_all(to);
    if let Ok(entries) = std::fs::read_dir(from) {
        for e in entries.flatten() {
            let (p, dest) = (e.path(), to.join(e.file_name()));
            if p.is_dir() { copy_tree(&p, &dest); } else if !dest.exists() { let _ = std::fs::copy(&p, dest); }
        }
    }
}

/// Local time as yyyy-MM-ddTHH:mm:ss, like the WPF logs.
pub fn now_text() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn default_config() -> Config {
    let win = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let group = |id: &str, name: &str, items: Vec<Item>| Group { id: id.into(), name: name.into(), collapsed: false, items, extra: Map::new() };
    let apps = vec![
        Item::new("Explorer", "App", &format!("{win}\\explorer.exe")),
        Item::new("Terminal", "App", "wt.exe"),
        Item::new("Task Manager", "App", "taskmgr.exe"),
        Item::new("Notepad", "App", "notepad.exe"),
    ];
    let media = [("Play / pause", "PlayPause"), ("Next", "Next"), ("Volume down", "VolumeDown"), ("Volume up", "VolumeUp"), ("Mute", "Mute")]
        .iter().map(|(n, t)| Item::new(n, "Media", t)).collect();
    Config {
        settings: Settings::default(),
        groups: vec![group(PINNED, "Pinned", vec![]), group(&new_id(), "Apps", apps), group(&new_id(), "Media", media)],
        extra: Map::new(),
    }
}

pub fn fresh_id() -> String { new_id() }
