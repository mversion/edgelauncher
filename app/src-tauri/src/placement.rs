//! Saves and restores where an item's window sits (WindowPlacer in the WPF version). The
//! launcher moves the window itself rather than relying on app switches, because apps that
//! share a process (two Chrome --app windows through one portable wrapper) apply whichever
//! position their process started with.
#![allow(dead_code)]

use crate::config::{Item, Placement};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
    SetWindowPos, ShowWindow, GWL_EXSTYLE, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE, WS_EX_TOOLWINDOW,
};

/// An open window the user can save a position from (the tile menu's "Window position").
/// Rect is the outer window rect in physical pixels, as GetWindowRect reports it.
#[derive(serde::Serialize, Clone, Debug)]
pub struct WindowChoice {
    pub hwnd: isize,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug)]
struct Win {
    hwnd: isize,
    title: String,
    exe: Option<String>,
    rect: RECT,
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

fn title_of(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.clamp(0, 256) as usize])
}

/// Visible, titled, uncloaked top-level app windows, excluding tool windows and our own.
fn top_level() -> Vec<Win> {
    struct State {
        list: Vec<Win>,
        exes: HashMap<u32, Option<String>>,
        me: u32,
    }
    unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
        let st = unsafe { &mut *(data.0 as *mut State) };
        unsafe {
            if !IsWindowVisible(h).as_bool() {
                return BOOL(1);
            }
            if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
                return BOOL(1);
            }
            let mut cloaked: u32 = 0;
            if DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4).is_ok() && cloaked != 0 {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == st.me {
                return BOOL(1);
            }
            let title = title_of(h);
            let mut r = RECT::default();
            if title.is_empty() || GetWindowRect(h, &mut r).is_err() || r.right - r.left < 100 || r.bottom - r.top < 60 {
                return BOOL(1);
            }
            let exe = st.exes.entry(pid).or_insert_with(|| exe_path(pid)).clone();
            st.list.push(Win { hwnd: h.0 as isize, title, exe, rect: r });
        }
        BOOL(1)
    }
    let mut st = State { list: Vec::new(), exes: HashMap::new(), me: std::process::id() };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut st as *mut State as isize));
    }
    st.list
}

fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..(size as usize).min(buf.len())]))
    }
}

/// Folder whose programs count as "this item's" windows: the target exe's own folder. For a
/// portable wrapper like GoogleChromePortable.exe that covers the real chrome.exe beneath it.
fn app_folder(item: &Item) -> Option<String> {
    if item.kind != "App" {
        return None;
    }
    let path = crate::paths::resolve(&item.target)?;
    if !path.to_lowercase().ends_with(".exe") || !Path::new(&path).is_file() {
        return None;
    }
    let dir = Path::new(&path).parent()?.to_string_lossy().into_owned();
    Some(format!("{}\\", dir.trim_end_matches('\\')).to_lowercase())
}

fn belongs_to(w: &Win, folder: &Option<String>) -> bool {
    match (folder, &w.exe) {
        (Some(f), Some(exe)) => exe.to_lowercase().starts_with(f.as_str()),
        _ => false,
    }
}

fn candidates_for(item: &Item) -> Vec<Win> {
    let folder = app_folder(item);
    let all = top_level();
    let mine: Vec<Win> = all.iter().filter(|w| belongs_to(w, &folder)).cloned().collect();
    if mine.is_empty() {
        if let Some(t) = item.placement.as_ref().and_then(|p| p.title.as_ref()) {
            return all.into_iter().filter(|w| &w.title == t).collect();
        }
    }
    mine
}

/// Open windows that could be this item's, for the "Window position" menu: windows whose exe is
/// in the target exe's folder, else (none of those) windows titled as the saved placement.
pub fn windows_for(item: &Item) -> Vec<WindowChoice> {
    candidates_for(item)
        .into_iter()
        .map(|w| WindowChoice {
            hwnd: w.hwnd,
            title: w.title,
            x: w.rect.left,
            y: w.rect.top,
            width: w.rect.right - w.rect.left,
            height: w.rect.bottom - w.rect.top,
        })
        .collect()
}

/// The window's current outer rect and title, to save as an item's Placement.
pub fn placement_of(h: isize) -> Option<Placement> {
    let w = hwnd(h);
    unsafe {
        if h == 0 || !IsWindow(Some(w)).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(w, &mut r).ok()?;
        let title = title_of(w);
        Some(Placement {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            title: (!title.is_empty()).then_some(title),
        })
    }
}

/// Handles of the windows open now; take it before launching so the new window can be told apart.
pub fn snapshot() -> HashSet<isize> {
    top_level().into_iter().map(|w| w.hwnd).collect()
}

/// Waits (up to 15 s, blocking) for a window that wasn't open before the launch and belongs to
/// the item (by exe folder or saved title), then moves it into place.
pub fn place_new_window(item: &Item, before: &HashSet<isize>) {
    let Some(p) = item.placement.clone() else { return };
    let folder = app_folder(item);
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let found = top_level()
            .into_iter()
            .find(|w| !before.contains(&w.hwnd) && (belongs_to(w, &folder) || Some(&w.title) == p.title.as_ref()));
        if let Some(w) = found {
            move_to(w.hwnd, &p);
            // A move across monitors with different scaling makes the app rescale itself
            // on arrival, so set the size once more after it has settled.
            std::thread::sleep(Duration::from_millis(400));
            move_to(w.hwnd, &p);
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `place_new_window` on its own thread, so the caller doesn't wait for the window.
pub fn apply_after_launch(item: &Item, before: HashSet<isize>) {
    if item.placement.is_none() {
        return;
    }
    let item = item.clone();
    std::thread::spawn(move || place_new_window(&item, &before));
}

fn move_to(h: isize, p: &Placement) {
    let w = hwnd(h);
    unsafe {
        if IsZoomed(w).as_bool() || IsIconic(w).as_bool() {
            let _ = ShowWindow(w, SW_RESTORE);
        }
        let _ = SetWindowPos(w, None, p.x, p.y, p.width, p.height, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}
