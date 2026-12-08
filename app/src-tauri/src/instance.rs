//! One copy per data folder: a named mutex, plus events that make the running copy quit (the
//! installer uses it) or open (launching again). Up to 2.0.1 the app was TrayLauncher, with the
//! same objects under that name; the new copy tells a TrayLauncher still running to quit.
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_ABANDONED_0, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE};

pub enum Start {
    /// This is the copy that runs.
    First(Instance),
    /// Another copy runs and has been told to open (or quit); exit now.
    Signalled,
}

pub struct Instance {
    _mutex: isize,
    quit: isize,
    open: isize,
}

/// A short stable suffix for a --data folder, so a demo copy runs beside the real one.
pub fn suffix_for(folder: Option<&str>) -> String {
    let Some(f) = folder else { return String::new() };
    let mut h: u64 = 0xcbf29ce484222325;
    for b in f.to_lowercase().bytes() { h = (h ^ b as u64).wrapping_mul(0x100000001b3); }
    format!(".{:08X}", h as u32)
}

pub fn start(suffix: &str, quit_requested: bool) -> Start {
    unsafe {
        let mutex = CreateMutexW(None, true, &HSTRING::from(format!(r"Local\EdgeLauncher.SingleInstance{suffix}"))).unwrap_or_default();
        let existed = GetLastError() == ERROR_ALREADY_EXISTS;
        let quit_name = HSTRING::from(format!(r"Local\EdgeLauncher.Quit{suffix}"));
        let open_name = HSTRING::from(format!(r"Local\EdgeLauncher.Open{suffix}"));
        let signal = |name: &HSTRING| {
            if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, name) { let _ = SetEvent(e); let _ = CloseHandle(e); }
        };
        let mut first = !existed;
        if existed && quit_requested {
            signal(&quit_name); // the installer uses this to close the running copy
            return Start::Signalled;
        }
        if existed {
            // A copy that is just closing (an update or reinstall) lets go within a moment;
            // otherwise it stays, and opening it is what launching again should do.
            let w = WaitForSingleObject(mutex, 2500);
            first = w == WAIT_OBJECT_0 || w == WAIT_ABANDONED_0;
            if !first {
                signal(&open_name);
                return Start::Signalled;
            }
        }
        if quit_requested { return Start::Signalled; }
        let _ = first;
        // A TrayLauncher (the old name) on the same data would show a second flyout.
        signal(&HSTRING::from(format!(r"Local\TrayLauncher.Quit{suffix}")));
        let quit = CreateEventW(None, false, false, &quit_name).unwrap_or_default();
        let open = CreateEventW(None, false, false, &open_name).unwrap_or_default();
        Start::First(Instance { _mutex: mutex.0 as isize, quit: quit.0 as isize, open: open.0 as isize })
    }
}

impl Instance {
    /// Calls `on_open` / `on_quit` (on a background thread) each time another copy signals.
    pub fn listen(&self, on_open: impl Fn() + Send + 'static, on_quit: impl Fn() + Send + 'static) {
        let (q, o) = (self.quit, self.open);
        std::thread::spawn(move || loop {
            let handles = [HANDLE(q as *mut _), HANDLE(o as *mut _)];
            let r = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
            if r == WAIT_OBJECT_0 { on_quit(); } else if r.0 == WAIT_OBJECT_0.0 + 1 { on_open(); } else { break; }
        });
    }
}
