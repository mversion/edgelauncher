//! "Start with Windows": the HKCU Run entry. Up to 2.0.1 the app was TrayLauncher and the entry
//! was named that (1.0 and 2.0 alike); an installed copy moves it to the new name.
use std::ffi::c_void;
use windows::core::HSTRING;
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Edge Launcher";
const OLD_NAME: &str = "TrayLauncher";

fn exe() -> String { std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default() }

fn value_of(name: &str) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut c_void), Some(&mut size))
    };
    if r.is_err() { return None; }
    let n = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n]))
}

fn value() -> Option<String> { value_of(NAME) }

pub fn enabled() -> bool { value().is_some() }

/// True when the Run entry starts this exe, not an older copy somewhere else.
pub fn points_here() -> bool {
    value().map(|v| v.trim_matches('"').eq_ignore_ascii_case(&exe())).unwrap_or(false)
}

pub fn set(on: bool) {
    unsafe {
        if on {
            let v: Vec<u16> = format!("\"{}\"", exe()).encode_utf16().chain(Some(0)).collect();
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &HSTRING::from(NAME), REG_SZ.0, Some(v.as_ptr() as *const c_void), (v.len() * 2) as u32);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &HSTRING::from(NAME));
        }
    }
}

/// A TrayLauncher entry left from before the rename becomes this one's (pointing here).
pub fn migrate_old_name() {
    if value_of(OLD_NAME).is_none() { return; }
    unsafe { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &HSTRING::from(OLD_NAME)); }
    set(true);
}

/// An installed copy has the NSIS uninstaller beside it; one run from a build folder doesn't.
pub fn is_installed() -> bool {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("uninstall.exe").exists())).unwrap_or(false)
}
