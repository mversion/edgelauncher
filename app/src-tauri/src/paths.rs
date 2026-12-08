//! Turns an item's Target into a full path, as IconLoader.ResolvePath did in the WPF version:
//! expands %vars%, strips quotes, and resolves bare exe names (notepad.exe, wt.exe) through PATH
//! and the App Paths registry keys. Used for icons, jump lists, window placement and
//! "Open file location".
#![allow(dead_code)]

use std::path::Path;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

/// Expands `%NAME%` like .NET's Environment.ExpandEnvironmentVariables: unknown names are left
/// as they are (`%NOPE%` stays `%NOPE%`), and the closing `%` of an unknown name may open the next.
pub fn expand_env(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            None => {
                out.push_str(&rest[start..]);
                return out;
            }
            Some(end) => {
                let name = &after[..end];
                match (!name.is_empty()).then(|| std::env::var_os(name)).flatten() {
                    Some(v) => {
                        out.push_str(&v.to_string_lossy());
                        rest = &after[end + 1..];
                    }
                    None => {
                        // keep "%name" and let the second '%' start a new name
                        out.push('%');
                        out.push_str(name);
                        rest = &after[end..];
                    }
                }
            }
        }
    }
    out.push_str(rest);
    out
}

/// .NET's Path.IsPathRooted on Windows: `\x`, `/x`, `\\server` or a drive letter (`C:`).
pub fn is_rooted(p: &str) -> bool {
    let b = p.as_bytes();
    match b.first() {
        Some(b'\\') | Some(b'/') => true,
        Some(c) if c.is_ascii_alphabetic() => b.get(1) == Some(&b':'),
        _ => false,
    }
}

/// Target with whitespace and quotes trimmed and %vars% expanded, as launching uses it.
pub fn clean(target: &str) -> String {
    expand_env(target.trim().trim_matches('"'))
}

/// Full path for a Target. Rooted paths and URLs (`://`) come back expanded; bare names are
/// looked up in each PATH folder, then App Paths (HKCU, then HKLM). When nothing matches, the
/// expanded name itself comes back (as the C# did), so `shell:AppsFolder\...` targets pass
/// through. None only for an empty target. Callers that need a real file check it exists.
pub fn resolve(target: &str) -> Option<String> {
    let p = clean(target);
    if p.trim().is_empty() {
        return None;
    }
    if is_rooted(&p) || p.contains("://") {
        return Some(p);
    }
    let path_var = std::env::var_os("PATH").map(|v| v.to_string_lossy().into_owned()).unwrap_or_default();
    let dirs: Vec<&str> = path_var.split(';').filter(|d| !d.is_empty()).collect();
    for dir in &dirs {
        let c = Path::new(dir).join(&p);
        if c.is_file() {
            return Some(c.to_string_lossy().into_owned());
        }
    }
    if let Some(v) = app_path(HKEY_CURRENT_USER, &p).or_else(|| app_path(HKEY_LOCAL_MACHINE, &p)) {
        return Some(v);
    }
    // Addition over the C#: a name without an extension ("notepad") also tries PATHEXT, the
    // way ShellExecute finds it when launching.
    if Path::new(&p).extension().is_none() {
        let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        for dir in &dirs {
            for ext in exts.split(';').filter(|e| !e.is_empty()) {
                let c = Path::new(dir).join(format!("{p}{}", ext.to_lowercase()));
                if c.is_file() {
                    return Some(c.to_string_lossy().into_owned());
                }
            }
        }
        let name = format!("{p}.exe");
        if let Some(v) = app_path(HKEY_CURRENT_USER, &name).or_else(|| app_path(HKEY_LOCAL_MACHINE, &name)) {
            return Some(v);
        }
    }
    Some(p)
}

/// `resolve`, but only when the result is an existing file or folder (the "Open file location"
/// menu entry is shown only then).
pub fn resolve_existing(target: &str) -> Option<String> {
    resolve(target).filter(|p| Path::new(p).exists())
}

/// Default value of `Software\Microsoft\Windows\CurrentVersion\App Paths\<name>` (REG_SZ or
/// REG_EXPAND_SZ, expanded), with surrounding quotes removed.
fn app_path(root: HKEY, name: &str) -> Option<String> {
    let sub = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{name}"));
    unsafe {
        let mut size: u32 = 0;
        let r = RegGetValueW(root, &sub, PCWSTR::null(), RRF_RT_REG_SZ, None, None, Some(&mut size));
        if r != ERROR_SUCCESS || size < 2 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        let mut size2 = (buf.len() * 2) as u32;
        let r = RegGetValueW(root, &sub, PCWSTR::null(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size2));
        if r != ERROR_SUCCESS {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let v = String::from_utf16_lossy(&buf[..len]);
        let v = v.trim().trim_matches('"').to_string();
        (!v.is_empty()).then_some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand() {
        let windir = std::env::var("windir").unwrap_or_default();
        assert_eq!(expand_env(r"%WINDIR%\notepad.exe"), format!(r"{windir}\notepad.exe"));
        assert_eq!(expand_env("%NOPE_X%windir%"), "%NOPE_X".to_string() + &windir);
        assert_eq!(expand_env("100%"), "100%");
        assert!(is_rooted(r"C:\x") && is_rooted(r"\\srv\x") && !is_rooted("wt.exe"));
    }

    #[test]
    fn resolves() {
        let n = resolve("notepad.exe").unwrap_or_default();
        assert!(Path::new(&n).is_file(), "{n}");
        assert!(resolve(r#""%windir%\explorer.exe""#).unwrap_or_default().to_lowercase().ends_with(r"\explorer.exe"));
        assert_eq!(resolve("  "), None);
    }
}
