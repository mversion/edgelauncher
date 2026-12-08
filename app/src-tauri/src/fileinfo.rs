//! An exe's FileDescription ("Microsoft Edge" for msedge.exe), used to name dropped programs.
use std::ffi::c_void;
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};

pub fn description(path: &str) -> Option<String> {
    unsafe {
        let p = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&p, None);
        if size == 0 { return None; }
        let mut buf = vec![0u8; size as usize];
        GetFileVersionInfoW(&p, None, size, buf.as_mut_ptr() as *mut c_void).ok()?;
        // first language/codepage pair
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(buf.as_ptr() as *const c_void, &HSTRING::from(r"\VarFileInfo\Translation"), &mut ptr, &mut len).as_bool() || len < 4 { return None; }
        let lang = *(ptr as *const u16);
        let cp = *(ptr as *const u16).add(1);
        let key = format!(r"\StringFileInfo\{lang:04x}{cp:04x}\FileDescription");
        if !VerQueryValueW(buf.as_ptr() as *const c_void, &HSTRING::from(key), &mut ptr, &mut len).as_bool() || len == 0 { return None; }
        let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
        let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
        Some(String::from_utf16_lossy(&s[..n]))
    }
}
