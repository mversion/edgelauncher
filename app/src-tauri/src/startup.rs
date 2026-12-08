//! "Start with Windows": the HKCU Run entry, named TrayLauncher as in the WPF version, so an
//! upgrade repoints the same entry instead of adding a second one.
use std::ffi::c_void;
use windows::core::HSTRING;
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "TrayLauncher";

fn exe() -> String { std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default() }

fn value() -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), &HSTRING::from(NAME), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut c_void), Some(&mut size))
    };
    if r.is_err() { return None; }
    let n = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n]))
}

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

/// An installed copy has the NSIS uninstaller beside it; one run from a build folder doesn't.
pub fn is_installed() -> bool {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("uninstall.exe").exists())).unwrap_or(false)
}
