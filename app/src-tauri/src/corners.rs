//! Hot corners: the flyout opens when the cursor rests in a chosen corner of a monitor.
//! Secondary taskbars have no notification area, so this is the trigger on the other displays.
//! Monitors are told apart by their EDID model code (e.g. PHLC154), which survives reboots and
//! rearranging, unlike \\.\DISPLAY2-style names.
use crate::config::{HotSpot, Settings};
use crate::win::Rect;
use serde::Serialize;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, DISPLAY_DEVICEW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindowRect};

// Each spot is a strip along the top or bottom edge at that end, not a square in the corner.
// A side edge that touches another monitor lets the cursor slide past a corner square, but a top
// or bottom edge with nothing beyond it still stops it. Physical pixels.
const ZONE_W: i32 = 40;
const ZONE_H: i32 = 3;

pub const CORNERS: [&str; 4] = ["TopLeft", "TopRight", "BottomLeft", "BottomRight"];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    pub id: String,
    pub label: String,
    pub bounds: Rect,
    pub work: Rect,
    pub primary: bool,
    pub scale: f64,
}

fn maker(code: &str) -> Option<&'static str> {
    Some(match code.get(..3)?.to_ascii_uppercase().as_str() {
        "PHL" => "Philips", "CHD" => "CHiQ", "GSM" => "LG", "SAM" => "Samsung", "DEL" => "Dell", "ACR" => "Acer",
        "AUS" => "ASUS", "BNQ" => "BenQ", "HWP" => "HP", "LEN" => "Lenovo", "AOC" => "AOC", "MSI" => "MSI", "GBT" => "Gigabyte",
        _ => return None,
    })
}

/// Connected monitors with their EDID model code and a readable label, left to right.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let list = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !unsafe { GetMonitorInfoW(h, &mut info as *mut _ as *mut MONITORINFO) }.as_bool() { return BOOL(1); }
        let device = String::from_utf16_lossy(&info.szDevice[..info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len())]);
        let mut dd = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        // With EDD_GET_DEVICE_INTERFACE_NAME the id looks like \\?\DISPLAY#PHLC154#5&...#{guid}
        let id = if unsafe { EnumDisplayDevicesW(PCWSTR(info.szDevice.as_ptr()), 0, &mut dd, 1) }.as_bool() {
            let did = String::from_utf16_lossy(&dd.DeviceID[..dd.DeviceID.iter().position(|&c| c == 0).unwrap_or(dd.DeviceID.len())]);
            did.split('#').nth(1).map(str::to_string).unwrap_or(device.clone())
        } else { device.clone() };
        let mi = info.monitorInfo;
        let b = Rect::from_win(mi.rcMonitor);
        let primary = mi.dwFlags & 1 != 0;
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = unsafe { GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        let label = format!("{} {}×{}{}", maker(&id).unwrap_or(&id), b.r - b.l, b.b - b.t, if primary { " (main)" } else { "" });
        list.push(Monitor { id, label, bounds: b, work: Rect::from_win(mi.rcWork), primary, scale: dx as f64 / 96.0 });
        BOOL(1)
    }
    let mut list: Vec<Monitor> = Vec::new();
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut _ as isize)); }
    list.sort_by_key(|m| (m.bounds.l, m.bounds.t));
    list
}

pub fn zone_of(m: &Rect, corner: &str) -> Rect {
    let (top, left) = (corner.starts_with("Top"), corner.ends_with("Left"));
    let x = if left { m.l } else { m.r - ZONE_W };
    let y = if top { m.t } else { m.b - ZONE_H };
    Rect { l: x, t: y, r: x + ZONE_W, b: y + ZONE_H }
}

/// Turns the old single "bottom right on other monitors / all monitors" setting into spots.
/// A new install starts with every monitor's bottom-right corner on, so a single screen works too.
pub fn migrate(settings: &mut Settings, mons: &[Monitor]) -> bool {
    if settings.hot_spots.is_some() { return false; }
    settings.hot_spots = Some(if settings.hot_corner == "Off" { vec![] } else {
        mons.iter().filter(|m| !m.primary || settings.hot_corner == "All")
            .map(|m| HotSpot { monitor: m.id.clone(), corner: "BottomRight".into() }).collect()
    });
    true
}

/// Zones of the configured spots on connected monitors (for --corner and --bench).
pub fn zones(spots: &[HotSpot], mons: &[Monitor]) -> Vec<Rect> {
    spots.iter().flat_map(|s| mons.iter().filter(|m| m.id == s.monitor).map(|m| zone_of(&m.bounds, &s.corner))).collect()
}

/// Watches the cursor for one spot at a time: a visit must last the dwell time, and opens once.
pub struct Watcher {
    hit: Option<String>,
    since: std::time::Instant,
    armed: bool,
}

impl Watcher {
    pub fn new() -> Self { Watcher { hit: None, since: std::time::Instant::now(), armed: true } }

    /// Returns the zone to open at, when the cursor has rested in a spot long enough.
    pub fn tick(&mut self, spots: &[HotSpot], mons: &[Monitor], dwell_ms: i32, x: i32, y: i32) -> Option<Rect> {
        let mut found = None;
        'outer: for s in spots {
            for m in mons.iter().filter(|m| m.id == s.monitor) {
                let z = zone_of(&m.bounds, &s.corner);
                if z.contains(x, y) { found = Some((format!("{}|{}", m.id, s.corner), z, m.bounds)); break 'outer; }
            }
        }
        let Some((key, zone, bounds)) = found else { self.hit = None; self.armed = true; return None };
        if self.hit.as_deref() != Some(&key) {
            self.hit = Some(key);
            self.since = std::time::Instant::now();
            self.armed = true; // a different spot counts as a fresh visit
            return None;
        }
        if !self.armed || self.since.elapsed().as_millis() < dwell_ms.max(0) as u128 { return None; }
        self.armed = false; // one open per visit to the spot
        if fullscreen_on(&bounds) { return None; }
        Some(zone)
    }
}

/// True when the foreground window covers the whole monitor (games, video, presentations).
fn fullscreen_on(m: &Rect) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == GetShellWindow() || fg == GetDesktopWindow() { return false; }
        let mut cls = [0u16; 32];
        let n = GetClassNameW(fg, &mut cls) as usize;
        let name = String::from_utf16_lossy(&cls[..n]);
        if name == "WorkerW" || name == "Progman" { return false; } // the desktop itself
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() { return false; }
        let _: HWND = fg;
        r.left <= m.l && r.top <= m.t && r.right >= m.r && r.bottom >= m.b
    }
}
