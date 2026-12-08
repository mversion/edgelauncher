//! Reads the jump lists apps publish for Start and the taskbar (the right-click menu with
//! tasks like "New Chat" and categories like "New Code Session") so a tile can show the same.
//! They live in %APPDATA%\Microsoft\Windows\Recent\CustomDestinations as *.customDestinations-ms:
//! per category a header, then serialized shell links (a CLSID followed by IPersistStream data).
//! Port of JumpLists.cs.
#![allow(dead_code)]

use crate::config::Item;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;
use windows::core::{Interface, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_IsDestListSeparator, PKEY_Title};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, IPersistStream, IStream, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM, STREAM_SEEK_CUR,
};
use windows::Win32::System::Variant::{VT_BOOL, VT_LPWSTR};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_RoamingAppData, IShellLinkW, SHCreateMemStream, SHGetKnownFolderPath, SHLoadIndirectString, ShellExecuteExW,
    ShellLink, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
};

#[derive(Serialize, Clone, Debug)]
pub struct Entry {
    pub title: String,
    /// The link's raw path (SLGP_RAWPATH: env vars not expanded).
    pub path: String,
    pub arguments: String,
    pub working_dir: Option<String>,
    /// The link's own icon (often the app exe itself); the WPF menu used the tile's icon instead.
    pub icon_path: Option<String>,
    pub icon_index: i32,
}

#[derive(Serialize, Clone, Debug)]
pub struct Category {
    /// None = the app's Tasks.
    pub name: Option<String>,
    pub entries: Vec<Entry>,
}

const FOOTER: u32 = 0xBABF_FBAB;

type Cache = HashMap<PathBuf, (SystemTime, Vec<Category>)>;
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

fn folder() -> PathBuf {
    roaming_app_data().join(r"Microsoft\Windows\Recent\CustomDestinations")
}

/// %APPDATA% as Environment.GetFolderPath(ApplicationData) reports it.
pub(crate) fn roaming_app_data() -> PathBuf {
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None) {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            if !s.is_empty() {
                return PathBuf::from(s);
            }
        }
    }
    PathBuf::from(std::env::var("APPDATA").unwrap_or_default())
}

/// The jump list belonging to a tile's target, or an empty list. Blocking; initialises COM
/// (apartment-threaded) on the calling thread.
pub fn for_item(item: &Item) -> Vec<Category> {
    let dir = folder();
    if item.kind != "App" || !dir.is_dir() {
        return vec![];
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let Some(matches) = matcher(item) else { return vec![] };
    let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
    for e in rd.flatten() {
        let file = e.path();
        let is_list = file
            .extension()
            .map(|x| x.to_string_lossy().eq_ignore_ascii_case("customDestinations-ms"))
            .unwrap_or(false);
        if !is_list || !file.is_file() {
            continue;
        }
        let cats = read(&file);
        if cats.iter().flat_map(|c| c.entries.iter()).any(|e| matches(&e.path)) {
            return cats;
        }
    }
    vec![]
}

/// Which link paths count as this app. Jump list entries point back at the app's exe; for a
/// packaged app (shell:AppsFolder\Name_publisher!App) that exe sits in a versioned
/// WindowsApps folder, so match on the package's name and publisher id instead.
fn matcher(item: &Item) -> Option<Box<dyn Fn(&str) -> bool>> {
    let target = item.target.trim().trim_matches('"');
    const APPS: &str = r"shell:appsfolder\";
    if target.len() > APPS.len() && target.is_char_boundary(APPS.len()) && target[..APPS.len()].eq_ignore_ascii_case(APPS) {
        let family = target[APPS.len()..].split('!').next().unwrap_or(""); // Claude_pzs8sxrjxfjjc
        let us = family.rfind('_')?;
        if us == 0 {
            return None;
        }
        let name = format!(r"\windowsapps\{}_", family[..us].to_lowercase());
        let publisher = format!(r"__{}\", family[us + 1..].to_lowercase());
        return Some(Box::new(move |p: &str| {
            let p = p.to_lowercase();
            p.contains(&name) && p.contains(&publisher)
        }));
    }
    let mut exe = crate::paths::resolve(target).unwrap_or_default();
    if exe.to_lowercase().ends_with(".lnk") && Path::new(&exe).is_file() {
        if let Some(t) = resolve_shortcut(&exe) {
            exe = t;
        }
    }
    if !exe.to_lowercase().ends_with(".exe") {
        return None;
    }
    let exe = exe.to_lowercase();
    Some(Box::new(move |p: &str| expand_env(p).to_lowercase() == exe))
}

fn read(file: &Path) -> Vec<Category> {
    let stamp = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    if let (Some(stamp), Ok(guard)) = (stamp, CACHE.lock()) {
        if let Some((s, cats)) = guard.as_ref().and_then(|c| c.get(file)) {
            if *s == stamp {
                return cats.clone();
            }
        }
    }
    // unreadable or a newer format: treat as no jump list
    let cats = std::fs::read(file).ok().and_then(|d| parse(&d)).unwrap_or_default();
    if let (Some(stamp), Ok(mut guard)) = (stamp, CACHE.lock()) {
        guard.get_or_insert_with(HashMap::new).insert(file.to_path_buf(), (stamp, cats.clone()));
    }
    cats
}

fn i32_at(d: &[u8], pos: usize) -> Option<i32> {
    d.get(pos..pos + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn u32_at(d: &[u8], pos: usize) -> Option<u32> {
    i32_at(d, pos).map(|v| v as u32)
}

/// None where the C# threw (truncated data): the whole file then counts as no jump list.
fn parse(data: &[u8]) -> Option<Vec<Category>> {
    let mut cats = Vec::new();
    let mut pos = 12usize; // version, category count, reserved
    let count = i32_at(data, 4)?;
    let mut c = 0;
    while c < count && pos + 4 <= data.len() {
        c += 1;
        let kind = i32_at(data, pos)?;
        pos += 4;
        let mut name: Option<String> = None;
        if kind == 0 {
            let b = data.get(pos..pos + 2)?;
            let len = u16::from_le_bytes([b[0], b[1]]) as usize;
            pos += 2;
            let raw = data.get(pos..pos + len * 2)?;
            let units: Vec<u16> = raw.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
            name = Some(String::from_utf16_lossy(&units));
            pos += len * 2;
        } else if kind == 1 {
            pos += 4; // a known category (Frequent/Recent): Windows fills it, no entries here
            if u32_at(data, pos)? == FOOTER {
                pos += 4;
            }
            continue;
        }
        let n = i32_at(data, pos)?;
        pos += 4;
        let mut entries = Vec::new();
        for _ in 0..n.max(0) {
            let g = data.get(pos..pos + 16)?;
            let clsid = GUID::from_values(
                u32::from_le_bytes([g[0], g[1], g[2], g[3]]),
                u16::from_le_bytes([g[4], g[5]]),
                u16::from_le_bytes([g[6], g[7]]),
                [g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]],
            );
            pos += 16;
            let (entry, used) = load_link(&clsid, &data[pos..]);
            if used == 0 {
                return Some(sorted(cats)); // can't tell where the next one starts
            }
            pos += used;
            if let Some(e) = entry {
                entries.push(e);
            }
        }
        if pos + 4 <= data.len() && u32_at(data, pos) == Some(FOOTER) {
            pos += 4;
        }
        let name = match name {
            Some(n) if n.starts_with('@') => Some(resolve_resource(&n)),
            other => other,
        };
        cats.push(Category { name, entries });
    }
    Some(sorted(cats))
}

/// Start lists the tasks first, then the named categories.
fn sorted(mut cats: Vec<Category>) -> Vec<Category> {
    cats.sort_by_key(|c| if c.name.is_none() { 0 } else { 1 });
    cats
}

fn wstr(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Loads one serialized link; `used` is how many bytes its IPersistStream data took (0 = unknown).
fn load_link(clsid: &GUID, data: &[u8]) -> (Option<Entry>, usize) {
    unsafe {
        let Some(stream): Option<IStream> = SHCreateMemStream(Some(data)) else { return (None, 0) };
        let Ok(obj) = CoCreateInstance::<_, windows::core::IUnknown>(clsid, None, CLSCTX_INPROC_SERVER) else { return (None, 0) };
        let Ok(persist) = obj.cast::<IPersistStream>() else { return (None, 0) };
        if persist.Load(&stream).is_err() {
            return (None, 0);
        }
        let mut pos = 0u64;
        if stream.Seek(0, STREAM_SEEK_CUR, Some(&mut pos)).is_err() || pos == 0 {
            return (None, 0);
        }
        let used = pos as usize;
        let Ok(link) = obj.cast::<IShellLinkW>() else { return (None, used) };
        let mut buf = vec![0u16; 1024];
        let _ = link.GetPath(&mut buf, std::ptr::null_mut(), 0x4 /* SLGP_RAWPATH */);
        let path = wstr(&buf);
        let mut abuf = vec![0u16; 4096];
        let _ = link.GetArguments(&mut abuf);
        let args = wstr(&abuf);
        buf.iter_mut().for_each(|c| *c = 0);
        let _ = link.GetWorkingDirectory(&mut buf);
        let wd = wstr(&buf);
        buf.iter_mut().for_each(|c| *c = 0);
        let mut icon_index = 0i32;
        let _ = link.GetIconLocation(&mut buf, &mut icon_index);
        let icon = wstr(&buf);

        let mut title: Option<String> = None;
        if let Ok(props) = obj.cast::<IPropertyStore>() {
            if read_bool(&props, &PKEY_AppUserModel_IsDestListSeparator) {
                return (None, used); // a divider line
            }
            title = read_string(&props, &PKEY_Title);
        }
        let Some(title) = title.filter(|t| !t.is_empty()) else { return (None, used) };
        let title = if title.starts_with('@') { resolve_resource(&title) } else { title };
        (
            Some(Entry {
                title,
                path,
                arguments: args,
                working_dir: Some(wd).filter(|s| !s.is_empty()),
                icon_path: Some(icon).filter(|s| !s.is_empty()),
                icon_index,
            }),
            used,
        )
    }
}

unsafe fn read_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    let Ok(mut pv) = (unsafe { store.GetValue(key) }) else { return None };
    let inner = unsafe { &pv.Anonymous.Anonymous };
    let out = if inner.vt == VT_LPWSTR {
        let p: PWSTR = unsafe { inner.Anonymous.pwszVal };
        if p.is_null() { None } else { unsafe { p.to_string() }.ok() }
    } else {
        None
    };
    let _ = unsafe { PropVariantClear(&mut pv) };
    out
}

unsafe fn read_bool(store: &IPropertyStore, key: &PROPERTYKEY) -> bool {
    let Ok(mut pv) = (unsafe { store.GetValue(key) }) else { return false };
    let inner = unsafe { &pv.Anonymous.Anonymous };
    let out = inner.vt == VT_BOOL && unsafe { inner.Anonymous.boolVal.0 } != 0;
    let _ = unsafe { PropVariantClear(&mut pv) };
    out
}

/// "@{Package?ms-resource://...}" or "@C:\x.dll,-123" to the display text; the input when it fails.
fn resolve_resource(s: &str) -> String {
    let mut buf = vec![0u16; 512];
    match unsafe { SHLoadIndirectString(&HSTRING::from(s), &mut buf, None) } {
        Ok(()) => wstr(&buf),
        Err(_) => s.to_string(),
    }
}

fn resolve_shortcut(lnk: &str) -> Option<String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(lnk), STGM(0)).ok()?;
        let mut buf = vec![0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let s = wstr(&buf);
        if s.is_empty() { None } else { Some(s) }
    }
}

/// Runs an entry. A packaged app's exe can't be started directly, so a protocol link in its
/// arguments is opened instead. Initialises COM on the calling thread.
pub fn launch(entry: &Entry) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let packaged = entry.path.to_lowercase().contains(r"\windowsapps\");
    let uri = uri_arg(&entry.arguments);
    if packaged {
        if let Some(u) = &uri {
            return shell_open(u, None, None);
        }
    }
    let dir = entry.working_dir.as_deref().map(expand_env);
    match shell_open(&expand_env(&entry.path), Some(&entry.arguments), dir.as_deref()) {
        Ok(()) => Ok(()),
        Err(e) => match &uri {
            Some(u) => shell_open(u, None, None),
            None => Err(e),
        },
    }
}

/// The arguments as a non-file absolute URI (claude://..., ms-settings:...), like
/// Uri.TryCreate(args.Trim().Trim('"'), UriKind.Absolute) && !uri.IsFile in the C#.
fn uri_arg(args: &str) -> Option<String> {
    let s = args.trim().trim_matches('"').trim();
    let colon = s.find(':')?;
    let scheme = &s[..colon];
    // one letter is a drive (C:\...), which .NET reads as a file URI
    if scheme.len() < 2 || !scheme.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    if !scheme.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
        return None;
    }
    if scheme.eq_ignore_ascii_case("file") || s.len() == colon + 1 {
        return None;
    }
    Some(s.to_string())
}

/// Process.Start with UseShellExecute = true (no error dialog; the error comes back instead).
fn shell_open(file: &str, args: Option<&str>, dir: Option<&str>) -> Result<(), String> {
    let file_h = HSTRING::from(file);
    let args_h = args.filter(|a| !a.is_empty()).map(HSTRING::from);
    let dir_h = dir.filter(|d| !d.is_empty() && Path::new(d).is_dir()).map(HSTRING::from);
    let pc = |h: &Option<HSTRING>| h.as_ref().map(|h| PCWSTR(h.as_ptr())).unwrap_or(PCWSTR::null());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file_h.as_ptr()),
        lpParameters: pc(&args_h),
        lpDirectory: pc(&dir_h),
        nShow: 1, // SW_SHOWNORMAL
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(|e| e.message())
}

/// Environment.ExpandEnvironmentVariables: %NAME% replaced when set, left as written otherwise.
pub(crate) fn expand_env(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => {
                        out.push_str(&v);
                        rest = &after[end + 1..];
                    }
                    _ => {
                        // not a variable: keep the first % and look again from the second
                        out.push('%');
                        rest = after;
                    }
                }
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_detection() {
        assert_eq!(uri_arg("claude://new").as_deref(), Some("claude://new"));
        assert_eq!(uri_arg("\"ms-settings:display\"").as_deref(), Some("ms-settings:display"));
        assert_eq!(uri_arg(r"C:\x\y.txt"), None);
        assert_eq!(uri_arg("--new-window"), None);
        assert_eq!(uri_arg("file:///c:/x"), None);
    }

    #[test]
    fn env_expansion() {
        std::env::set_var("TL_TEST_X", "abc");
        assert_eq!(expand_env("%TL_TEST_X%\\y"), "abc\\y");
        assert_eq!(expand_env("100% %NOPE_NOT_SET% %TL_TEST_X%"), "100% %NOPE_NOT_SET% abc");
    }

    /// Prints the jump list of every App tile in the real config, as --dump-jumplist would.
    #[test]
    #[ignore]
    fn dump_real() {
        let store = crate::config::Store { folder: crate::config::default_folder(), is_override: true };
        let (cfg, _) = store.load();
        for it in cfg.groups.iter().flat_map(|g| g.items.iter()) {
            let cats = for_item(it);
            if cats.is_empty() {
                continue;
            }
            println!("== {} ({})", it.name, it.target);
            for c in &cats {
                println!("[{}]", c.name.as_deref().unwrap_or("Tasks"));
                for x in &c.entries {
                    println!("  {} | {} | {} | wd={:?} icon={:?},{}", x.title, x.path, x.arguments, x.working_dir, x.icon_path, x.icon_index);
                }
            }
        }
    }
}
