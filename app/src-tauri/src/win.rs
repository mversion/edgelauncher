//! Win32 pieces the WPF version proved out: acrylic that stays on while unfocused, cloaking (so a
//! show never presents a stale or half-laid-out frame), the cursor, and window styles.
use serde::Serialize;
use std::ffi::c_void;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    GWL_EXSTYLE, HWND_TOPMOST, SWP_NOACTIVATE, SW_SHOWNOACTIVATE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Rect { pub l: i32, pub t: i32, pub r: i32, pub b: i32 }

impl Rect {
    pub fn contains(&self, x: i32, y: i32) -> bool { x >= self.l && x < self.r && y >= self.t && y < self.b }
    pub fn inflate(&self, d: i32) -> Rect { Rect { l: self.l - d, t: self.t - d, r: self.r + d, b: self.b + d } }
    pub fn union(&self, o: &Rect) -> Rect { Rect { l: self.l.min(o.l), t: self.t.min(o.t), r: self.r.max(o.r), b: self.b.max(o.b) } }
    pub fn from_win(r: RECT) -> Rect { Rect { l: r.left, t: r.top, r: r.right, b: r.bottom } }
    pub fn center(&self) -> (i32, i32) { ((self.l + self.r) / 2, (self.t + self.b) / 2) }
}

pub fn hwnd(v: isize) -> HWND { HWND(v as *mut c_void) }

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe { let _ = GetCursorPos(&mut p); }
    (p.x, p.y)
}

pub fn window_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    unsafe { let _ = GetWindowRect(hwnd, &mut r); }
    Rect::from_win(r)
}

/// Moves and sizes in physical pixels in one step, topmost, without taking focus.
pub fn place(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    unsafe { let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE); }
}

pub fn show_no_activate(hwnd: HWND) {
    unsafe { let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE); }
}

pub fn foreground() -> isize { unsafe { GetForegroundWindow() }.0 as isize }

pub fn activate(hwnd: HWND) { unsafe { let _ = SetForegroundWindow(hwnd); } }

pub fn cloak(hwnd: HWND, on: bool) {
    let v: i32 = on as i32;
    unsafe { let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &v as *const _ as *const c_void, 4); }
}

/// Keeps the flyout out of Alt+Tab and the taskbar.
pub fn tool_window(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize));
    }
}

/// Dark title/frame colours and round (2) or square (1) corners.
pub fn frame(hwnd: HWND, dark: bool, round: bool) {
    let corner: i32 = if round { 2 } else { 1 };
    let dark: i32 = dark as i32;
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as *const c_void, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const c_void, 4);
    }
}

#[repr(C)]
struct AccentPolicy { state: i32, flags: i32, color: u32, animation: i32 }
#[repr(C)]
struct CompositionData { attribute: i32, data: *mut c_void, size: usize }
type SetWca = unsafe extern "system" fn(HWND, *mut CompositionData) -> BOOL;

/// Acrylic blur behind the window (AABBGGRR tint), or none. Unlike the DWM system backdrop it keeps
/// rendering while the window is unfocused, which matters for a flyout opened by hover.
/// SetWindowCompositionAttribute is undocumented and absent from user32.lib, so it is looked up.
pub fn acrylic(hwnd: HWND, on: bool, tint_abgr: u32) {
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let mut policy = AccentPolicy { state: if on { 4 } else { 0 }, flags: 2, color: tint_abgr, animation: 0 };
    let mut data = CompositionData { attribute: 19, data: &mut policy as *mut _ as *mut c_void, size: size_of::<AccentPolicy>() };
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return };
        if let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) {
            let f: SetWca = std::mem::transmute(f);
            let _ = f(hwnd, &mut data);
        }
    }
}

/// Win32 popup menus follow the app's dark mode only after uxtheme's (unnamed) SetPreferredAppMode.
pub fn allow_dark_menus() {
    use windows::core::w;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    type SetMode = unsafe extern "system" fn(i32) -> i32;
    type Flush = unsafe extern "system" fn();
    unsafe {
        let Ok(ux) = LoadLibraryW(w!("uxtheme.dll")) else { return };
        // ordinal 135: SetPreferredAppMode(AllowDark = 1); 136: FlushMenuThemes
        if let Some(f) = GetProcAddress(ux, windows::core::PCSTR(135 as *const u8)) {
            let f: SetMode = std::mem::transmute(f);
            f(1);
        }
        if let Some(f) = GetProcAddress(ux, windows::core::PCSTR(136 as *const u8)) {
            let f: Flush = std::mem::transmute(f);
            f();
        }
    }
}

// ------------------------------------------------------------------------- system look (registry)

fn reg_dword(path: &str, name: &str) -> Option<u32> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut v: u32 = 0;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut c_void), Some(&mut size))
    };
    r.is_ok().then_some(v)
}

fn reg_binary(path: &str, name: &str) -> Option<Vec<u8>> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
    let mut buf = vec![0u8; 64];
    let mut size = buf.len() as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_BINARY, None, Some(buf.as_mut_ptr() as *mut c_void), Some(&mut size))
    };
    r.is_ok().then(|| { buf.truncate(size as usize); buf })
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SystemLook {
    pub dark: bool,
    pub transparency: bool,
    /// Accent for dark mode (palette light2) and for light mode (dark1), as #rrggbb.
    pub accent_dark: String,
    pub accent_light: String,
}

pub fn system_look() -> SystemLook {
    const P: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let dark = reg_dword(P, "AppsUseLightTheme") == Some(0);
    let transparency = reg_dword(P, "EnableTransparency") != Some(0);
    let pal = reg_binary(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent", "AccentPalette");
    let pick = |i: usize, fallback: &str| match &pal {
        Some(p) if p.len() >= 32 => format!("#{:02x}{:02x}{:02x}", p[i * 4], p[i * 4 + 1], p[i * 4 + 2]),
        _ => fallback.to_string(),
    };
    SystemLook { dark, transparency, accent_dark: pick(1, "#99ebff"), accent_light: pick(4, "#005fb8") }
}
