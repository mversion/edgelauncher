//! Executes launcher items (ActionRunner in the WPF version). Keyboard actions go to the window
//! that had focus before the flyout.
#![allow(dead_code)]

use crate::config::Item;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows::core::{BOOL, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, VkKeyScanW, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VIRTUAL_KEY,
};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow,
    ShowWindow, SW_RESTORE, SW_SHOWNORMAL,
};

fn sleep_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

// ------------------------------------------------------------------------------- toggle state

/// HotkeySwitch / MacroToggle: which of the two runs next, per item id. In memory only (the
/// WPF version's ToggleState was [JsonIgnore]), so every start begins with the first.
fn toggles() -> &'static Mutex<HashMap<String, bool>> {
    static T: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Returns the current state and flips it.
fn flip_toggle(id: &str) -> bool {
    let mut map = toggles().lock().unwrap_or_else(|e| e.into_inner());
    let e = map.entry(id.to_string()).or_insert(false);
    let was = *e;
    *e = !was;
    was
}

// ------------------------------------------------------------------------------- running items

/// Kinds that type into the window that was in front before the flyout opened.
pub fn needs_target_window(item: &Item) -> bool {
    matches!(item.kind.as_str(), "Hotkey" | "HotkeySwitch" | "Text" | "Macro" | "MacroToggle")
}

/// Runs an item. Blocking: call it on a worker thread after the flyout has started closing.
/// `prev_foreground` is the window that was in front before the flyout opened (0 if unknown).
/// An App with a saved Placement is moved into place on a separate thread (see `run_and_place`
/// to wait for that instead). HomeAssistant items return `Err("home assistant")`.
pub fn run(item: &Item, as_admin: bool, prev_foreground: isize) -> Result<(), String> {
    run_inner(item, as_admin, prev_foreground, false)
}

/// As `run`, but waits (up to 15 s) for an App's window to be placed before returning, so items
/// started in sequence (`--run "A" --run "B"`) each place their window before the next starts.
pub fn run_and_place(item: &Item, as_admin: bool, prev_foreground: isize) -> Result<(), String> {
    run_inner(item, as_admin, prev_foreground, true)
}

fn run_inner(item: &Item, as_admin: bool, prev_foreground: isize, wait_placement: bool) -> Result<(), String> {
    match item.kind.as_str() {
        "App" => {
            let before = item.placement.as_ref().map(|_| crate::placement::snapshot());
            launch(item, as_admin)?;
            if let Some(before) = before {
                if wait_placement {
                    crate::placement::place_new_window(item, &before);
                } else {
                    crate::placement::apply_after_launch(item, before);
                }
            }
            Ok(())
        }
        "Url" => {
            let t = item.target.trim();
            let url = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
            shell_execute(&url, None, None, None).map(|_| ())
        }
        "Media" => {
            media(&item.target);
            Ok(())
        }
        "Zoom" => {
            zoom(&item.target);
            Ok(())
        }
        "HomeAssistant" => Err("home assistant".into()),
        "Hotkey" | "HotkeySwitch" | "Text" | "Macro" | "MacroToggle" => {
            restore_focus(prev_foreground);
            match item.kind.as_str() {
                "Hotkey" => {
                    for c in split_chords(&item.target) {
                        chord(c);
                        sleep_ms(40);
                    }
                }
                "HotkeySwitch" => {
                    // Target holds "first; second"; each press alternates.
                    let parts = split_chords(&item.target);
                    let second = flip_toggle(&item.id);
                    if !parts.is_empty() {
                        chord(parts[if second && parts.len() > 1 { 1 } else { 0 }]);
                    }
                }
                "Text" => {
                    type_text(&item.target, item.key_delay_ms);
                    if item.append_enter {
                        tap(0x0D, false);
                    }
                }
                "Macro" => super_macro(&item.target, item.key_delay_ms),
                _ => {
                    // MacroToggle: Target, then Alternate, then Target...
                    let second = flip_toggle(&item.id);
                    let macro_text = match &item.alternate {
                        Some(a) if second && !a.is_empty() => a.as_str(),
                        _ => item.target.as_str(),
                    };
                    super_macro(macro_text, item.key_delay_ms);
                }
            }
            Ok(())
        }
        other => Err(format!("Unknown kind \"{other}\".")),
    }
}

fn split_chords(s: &str) -> Vec<&str> {
    s.split(';').map(str::trim).filter(|c| !c.is_empty()).collect()
}

/// Remembers the window in front, for keystroke kinds. Call when the flyout opens. Returns 0
/// when the foreground window is one of ours (the flyout itself): keep the previous value
/// then, as the WPF version did (`fg == _hwnd ? _prevForeground : fg`).
pub fn capture_foreground() -> isize {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return 0;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == std::process::id() {
            return 0;
        }
        fg.0 as isize
    }
}

/// Brings back the window that had focus before the flyout, and gives it a moment.
pub fn restore_focus(h: isize) {
    if h == 0 {
        return;
    }
    unsafe {
        if !IsWindow(Some(hwnd(h))).as_bool() {
            return;
        }
        let _ = SetForegroundWindow(hwnd(h));
    }
    sleep_ms(80);
}

/// Explorer with the target's file (or folder) selected.
pub fn open_file_location(target: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let path = crate::paths::resolve_existing(target).ok_or_else(|| format!("\"{}\" wasn't found.", target.trim()))?;
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{path}\""))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ------------------------------------------------------------------------------- launching

fn launch(item: &Item, force_admin: bool) -> Result<(), String> {
    let target = crate::paths::clean(&item.target);
    let args = crate::paths::expand_env(item.arguments.as_deref().unwrap_or(""));
    let dir = match item.working_dir.as_deref() {
        Some(w) if !w.trim().is_empty() => Some(crate::paths::expand_env(w)),
        _ if crate::paths::is_rooted(&target) => Path::new(&target).parent().map(|p| p.to_string_lossy().into_owned()),
        _ => None,
    };
    let verb = (force_admin || item.run_as_admin).then_some("runas");
    shell_execute(&target, Some(&args), dir.as_deref(), verb).map(|_| ())
}

/// ShellExecuteEx as .NET's Process.Start with UseShellExecute does. A cancelled UAC prompt
/// (error 1223) counts as success. Initialises COM (STA) on the calling thread for the call.
fn shell_execute(file: &str, args: Option<&str>, dir: Option<&str>, verb: Option<&str>) -> Result<(), String> {
    struct Com(bool);
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let _com = Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok());

    let file_w = HSTRING::from(file);
    let args_w = args.filter(|a| !a.is_empty()).map(HSTRING::from);
    let dir_w = dir.filter(|d| !d.is_empty()).map(HSTRING::from);
    let verb_w = verb.map(HSTRING::from);
    let p = |s: &Option<HSTRING>| s.as_ref().map(|h| PCWSTR(h.as_ptr())).unwrap_or(PCWSTR::null());

    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: p(&verb_w),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: p(&args_w),
        lpDirectory: p(&dir_w),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => {
            if !info.hProcess.is_invalid() && !info.hProcess.0.is_null() {
                unsafe {
                    let _ = CloseHandle(info.hProcess);
                }
            }
            Ok(())
        }
        Err(e) if e.code() == HRESULT::from_win32(1223) => Ok(()), // UAC prompt cancelled
        Err(e) => Err(e.message().trim().to_string()),
    }
}

// ------------------------------------------------------------------------------- media

fn media(what: &str) {
    let vk = match what {
        "Next" => 0xB0,
        "Previous" => 0xB1,
        "Stop" => 0xB2,
        "VolumeMute" | "Mute" => 0xAD,
        "VolumeDown" => 0xAE,
        "VolumeUp" => 0xAF,
        _ => 0xB3, // play/pause
    };
    tap(vk, true);
}

// ------------------------------------------------------------------------------- Zoom
// Uses Zoom's own default shortcuts on its meeting window.

fn zoom(what: &str) {
    let win = find_zoom_meeting_window();
    if win == 0 {
        return;
    }
    unsafe {
        if IsIconic(hwnd(win)).as_bool() {
            let _ = ShowWindow(hwnd(win), SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd(win));
    }
    sleep_ms(120);
    match what {
        "Mute" => chord("Alt+A"),
        "Video" => chord("Alt+V"),
        "Share" => chord("Alt+S"),
        "Leave" => chord("Alt+Q"),
        _ => {}
    }
}

fn process_ids_named(exe: &str) -> HashSet<u32> {
    let mut ids = HashSet::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return ids };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            if String::from_utf16_lossy(&e.szExeFile[..len]).eq_ignore_ascii_case(exe) {
                ids.insert(e.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    ids
}

/// A visible Zoom window titled "...Meeting...", else the first titled Zoom window.
fn find_zoom_meeting_window() -> isize {
    struct State {
        pids: HashSet<u32>,
        best: isize,
        any: isize,
    }
    unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
        let st = unsafe { &mut *(data.0 as *mut State) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if !st.pids.contains(&pid) || !unsafe { IsWindowVisible(h) }.as_bool() {
            return BOOL(1);
        }
        let mut buf = [0u16; 256];
        let n = unsafe { GetWindowTextW(h, &mut buf) }.clamp(0, 256) as usize;
        let title = String::from_utf16_lossy(&buf[..n]);
        if title.to_lowercase().contains("meeting") {
            st.best = h.0 as isize;
            return BOOL(0);
        }
        if n > 0 && st.any == 0 {
            st.any = h.0 as isize;
        }
        BOOL(1)
    }
    let pids = process_ids_named("Zoom.exe");
    if pids.is_empty() {
        return 0;
    }
    let mut st = State { pids, best: 0, any: 0 };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut st as *mut State as isize));
    }
    if st.best != 0 { st.best } else { st.any }
}

// ------------------------------------------------------------------------------- keyboard primitives

const EXTENDED_KEYS: [u16; 17] = [0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E, 0x5B, 0x5C, 0x5D, 0x6F, 0x90, 0xA3, 0xA5];

fn key(vk: u16, up: bool, extended: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if extended || EXTENDED_KEYS.contains(&vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn unicode(c: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: c, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn send(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    unsafe {
        SendInput(inputs, size_of::<INPUT>() as i32);
    }
}

fn tap(vk: u16, extended: bool) {
    send(&[key(vk, false, extended), key(vk, true, extended)]);
}

/// Presses the keys in order, then releases them in reverse.
fn combo(keys: &[u16]) {
    let mut list: Vec<INPUT> = keys.iter().map(|&k| key(k, false, false)).collect();
    list.extend(keys.iter().rev().map(|&k| key(k, true, false)));
    send(&list);
}

/// Presses a chord such as "Ctrl+Shift+Esc" or "Win+Ctrl+Right".
pub fn chord(chord: &str) {
    let keys: Vec<u16> = chord.split('+').map(key_from_name).filter(|&k| k != 0).collect();
    if !keys.is_empty() {
        combo(&keys);
    }
}

/// Types text as one SendInput batch (a per-key delay would be far too slow), then waits the
/// key delay. Newlines are sent as Enter.
fn type_text(text: &str, delay: i32) {
    let text = text.replace("\r\n", "\n");
    let mut list = Vec::new();
    for c in text.encode_utf16() {
        if c == '\n' as u16 {
            list.push(key(0x0D, false, false));
            list.push(key(0x0D, true, false));
            continue;
        }
        list.push(unicode(c, false));
        list.push(unicode(c, true));
    }
    send(&list);
    sleep_ms(delay.max(1) as u64);
}

/// BarRaider Super Macro: {{Key}}, {{Mod}{Key}}, {{pause:ms}}, plain text, newline = Enter.
fn super_macro(macro_text: &str, delay: i32) {
    let mut pos = 0;
    for (start, end, body) in macro_tokens(macro_text) {
        if start > pos {
            type_text(&macro_text[pos..start], delay);
        }
        pos = end;
        // body is e.g. "Ctrl}{c", "pause:400" or "Enter"
        if body.len() >= 6 && body[..6].eq_ignore_ascii_case("pause:") {
            if let Ok(ms) = body[6..].trim().parse::<i64>() {
                if ms > 0 {
                    sleep_ms(ms as u64);
                }
            }
            continue;
        }
        let keys: Vec<u16> = body.split("}{").map(key_from_name).filter(|&k| k != 0).collect();
        if !keys.is_empty() {
            combo(&keys);
        }
        sleep_ms(delay.max(0) as u64);
    }
    if pos < macro_text.len() {
        type_text(&macro_text[pos..], delay);
    }
}

/// Matches of `\{\{(.*?)\}\}` (no newline inside, like .NET's `.`): (start, end, inner text).
fn macro_tokens(s: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = s[i..].find("{{") {
        let start = i + off;
        let inner = start + 2;
        match s[inner..].find("}}") {
            Some(len) if !s[inner..inner + len].contains('\n') => {
                out.push((start, inner + len + 2, &s[inner..inner + len]));
                i = inner + len + 2;
            }
            Some(_) => i = start + 1, // '{' is one byte, so start + 1 is a char boundary
            None => break,
        }
    }
    out
}

/// Virtual-key code for a key name ("Ctrl", "F5", "PageUp", "a", "OemPlus", "NumPad3"...); 0 if unknown.
pub fn key_from_name(name: &str) -> u16 {
    let n = name.trim();
    let mut chars = n.chars();
    if let (Some(c), None) = (chars.next(), chars.clone().next()) {
        if c.is_ascii_alphanumeric() {
            return c.to_ascii_uppercase() as u16;
        }
        let mut buf = [0u16; 2];
        if c.encode_utf16(&mut buf).len() != 1 {
            return 0;
        }
        let scan = unsafe { VkKeyScanW(buf[0]) };
        return if scan == -1 { 0 } else { (scan as u16) & 0xFF };
    }
    if n.is_empty() {
        return 0;
    }
    let lower = n.to_lowercase();
    let vk = match lower.as_str() {
        "ctrl" | "control" | "lctrl" => 0x11,
        "rctrl" => 0xA3,
        "shift" | "lshift" => 0x10,
        "rshift" => 0xA1,
        "alt" | "lalt" | "option" => 0x12,
        "ralt" => 0xA5,
        "win" | "lwin" | "cmd" | "meta" => 0x5B,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "space" => 0x20,
        "backspace" | "back" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "left" | "arrowleft" => 0x25,
        "up" | "arrowup" => 0x26,
        "right" | "arrowright" => 0x27,
        "down" | "arrowdown" => 0x28,
        "add" | "plus" => 0x6B,
        "subtract" | "minus" => 0x6D,
        "multiply" => 0x6A,
        "divide" => 0x6F,
        "printscreen" | "prtsc" => 0x2C,
        "capslock" => 0x14,
        "apps" | "menu" => 0x5D,
        _ => 0,
    };
    if vk != 0 {
        return vk;
    }
    if let Some(num) = lower.strip_prefix('f') {
        if let Ok(f) = num.parse::<u16>() {
            if (1..=24).contains(&f) {
                return 0x6F + f;
            }
        }
    }
    wpf_key(&lower)
}

/// The WPF `Key` enum names the C# fell back to (Enum.TryParse<Key> + KeyInterop), lowercased.
fn wpf_key(lower: &str) -> u16 {
    if let Some(d) = lower.strip_prefix("numpad") {
        if let Ok(x) = d.parse::<u16>() {
            if x <= 9 {
                return 0x60 + x;
            }
        }
    }
    if lower.len() == 2 && lower.starts_with('d') {
        if let Some(c) = lower.chars().nth(1).filter(|c| c.is_ascii_digit()) {
            return c as u16;
        }
    }
    match lower {
        "cancel" => 0x03,
        "clear" => 0x0C,
        "pause" => 0x13,
        "capital" => 0x14,
        "kanamode" | "hangulmode" => 0x15,
        "junjamode" => 0x17,
        "finalmode" => 0x18,
        "hanjamode" | "kanjimode" => 0x19,
        "imeconvert" => 0x1C,
        "imenonconvert" => 0x1D,
        "imeaccept" => 0x1E,
        "imemodechange" => 0x1F,
        "prior" => 0x21,
        "next" => 0x22,
        "select" => 0x29,
        "print" => 0x2A,
        "execute" => 0x2B,
        "snapshot" => 0x2C,
        "help" => 0x2F,
        "rwin" => 0x5C,
        "sleep" => 0x5F,
        "separator" => 0x6C,
        "decimal" => 0x6E,
        "numlock" => 0x90,
        "scroll" => 0x91,
        "leftshift" => 0xA0,
        "rightshift" => 0xA1,
        "leftctrl" => 0xA2,
        "rightctrl" => 0xA3,
        "leftalt" => 0xA4,
        "rightalt" => 0xA5,
        "browserback" => 0xA6,
        "browserforward" => 0xA7,
        "browserrefresh" => 0xA8,
        "browserstop" => 0xA9,
        "browsersearch" => 0xAA,
        "browserfavorites" => 0xAB,
        "browserhome" => 0xAC,
        "volumemute" => 0xAD,
        "volumedown" => 0xAE,
        "volumeup" => 0xAF,
        "medianexttrack" => 0xB0,
        "mediaprevioustrack" => 0xB1,
        "mediastop" => 0xB2,
        "mediaplaypause" => 0xB3,
        "launchmail" => 0xB4,
        "selectmedia" => 0xB5,
        "launchapplication1" => 0xB6,
        "launchapplication2" => 0xB7,
        "oem1" | "oemsemicolon" => 0xBA,
        "oemplus" => 0xBB,
        "oemcomma" => 0xBC,
        "oemminus" => 0xBD,
        "oemperiod" => 0xBE,
        "oem2" | "oemquestion" => 0xBF,
        "oem3" | "oemtilde" => 0xC0,
        "abntc1" => 0xC1,
        "abntc2" => 0xC2,
        "oem4" | "oemopenbrackets" => 0xDB,
        "oem5" | "oempipe" => 0xDC,
        "oem6" | "oemclosebrackets" => 0xDD,
        "oem7" | "oemquotes" => 0xDE,
        "oem8" => 0xDF,
        "oem102" | "oembackslash" => 0xE2,
        "imeprocessed" => 0xE5,
        "oemattn" => 0xF0,
        "oemfinish" => 0xF1,
        "oemcopy" => 0xF2,
        "oemauto" => 0xF3,
        "oemenlw" => 0xF4,
        "oembacktab" => 0xF5,
        "attn" => 0xF6,
        "crsel" => 0xF7,
        "exsel" => 0xF8,
        "eraseeof" => 0xF9,
        "play" => 0xFA,
        "zoom" => 0xFB,
        "noname" => 0xFC,
        "pa1" => 0xFD,
        "oemclear" => 0xFE,
        _ => 0,
    }
}

/// WPF Key name for a virtual key, as KeyInterop.KeyFromVirtualKey(vk).ToString() gave it.
fn wpf_key_name(vk: i32) -> String {
    let s = match vk {
        0x03 => "Cancel",
        0x0C => "Clear",
        0x10 | 0xA0 => "LeftShift",
        0x11 | 0xA2 => "LeftCtrl",
        0x12 | 0xA4 => "LeftAlt",
        0x13 => "Pause",
        0x14 => "Capital",
        0x29 => "Select",
        0x2A => "Print",
        0x2B => "Execute",
        0x2C => "Snapshot",
        0x2F => "Help",
        0x5B => "LWin",
        0x5C => "RWin",
        0x5D => "Apps",
        0x5F => "Sleep",
        0x6A => "Multiply",
        0x6B => "Add",
        0x6C => "Separator",
        0x6D => "Subtract",
        0x6E => "Decimal",
        0x6F => "Divide",
        0x90 => "NumLock",
        0x91 => "Scroll",
        0xA1 => "RightShift",
        0xA3 => "RightCtrl",
        0xA5 => "RightAlt",
        0xA6 => "BrowserBack",
        0xA7 => "BrowserForward",
        0xA8 => "BrowserRefresh",
        0xA9 => "BrowserStop",
        0xAA => "BrowserSearch",
        0xAB => "BrowserFavorites",
        0xAC => "BrowserHome",
        0xAD => "VolumeMute",
        0xAE => "VolumeDown",
        0xAF => "VolumeUp",
        0xB0 => "MediaNextTrack",
        0xB1 => "MediaPreviousTrack",
        0xB2 => "MediaStop",
        0xB3 => "MediaPlayPause",
        0xB4 => "LaunchMail",
        0xB5 => "SelectMedia",
        0xB6 => "LaunchApplication1",
        0xB7 => "LaunchApplication2",
        0xBA => "Oem1",
        0xBB => "OemPlus",
        0xBC => "OemComma",
        0xBD => "OemMinus",
        0xBE => "OemPeriod",
        0xBF => "OemQuestion",
        0xC0 => "OemTilde",
        0xDB => "OemOpenBrackets",
        0xDC => "Oem5",
        0xDD => "Oem6",
        0xDE => "OemQuotes",
        0xDF => "Oem8",
        0xE2 => "OemBackslash",
        0x60..=0x69 => return format!("NumPad{}", vk - 0x60),
        _ => "None",
    };
    s.to_string()
}

/// Formats a Stream Deck hotkey record ("VKeyCode" + modifier flags) as "Ctrl+Alt+X".
pub fn format_chord(vk: i32, ctrl: bool, shift: bool, alt: bool, win: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if win {
        parts.push("Win".into());
    }
    if ctrl {
        parts.push("Ctrl".into());
    }
    if alt {
        parts.push("Alt".into());
    }
    if shift {
        parts.push("Shift".into());
    }
    parts.push(match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x08 => "Backspace".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x2D => "Insert".into(),
        _ => wpf_key_name(vk),
    });
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        let t = macro_tokens("ab{{Ctrl}{c}}x{{pause:5}}{{bad\n}}{{Enter}}");
        let bodies: Vec<&str> = t.iter().map(|x| x.2).collect();
        assert_eq!(bodies, vec!["Ctrl}{c", "pause:5", "Enter"]);
        assert_eq!(t[0].0, 2);
    }

    #[test]
    fn keys() {
        assert_eq!(key_from_name(" a "), 0x41);
        assert_eq!(key_from_name("F12"), 0x7B);
        assert_eq!(key_from_name("OemPlus"), 0xBB);
        assert_eq!(key_from_name("NumPad3"), 0x63);
        assert_eq!(key_from_name("D7"), 0x37);
        assert_eq!(key_from_name(""), 0);
        assert_eq!(format_chord(0x41, true, true, false, true), "Win+Ctrl+Shift+A");
        assert_eq!(key_from_name(&format_chord(0xBC, false, false, false, false)), 0xBC);
    }
}
