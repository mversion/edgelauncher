//! Tile and menu icons: a custom image file, else the shell's large icon for the target
//! (IShellItemImageFactory, the same source the WPF version used).
use base64::Engine;
use std::collections::HashMap;
use std::sync::Mutex;
use windows::core::HSTRING;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY};

fn b64(bytes: &[u8]) -> String { base64::engine::general_purpose::STANDARD.encode(bytes) }

static CACHE: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);

/// Straight (not premultiplied) RGBA pixels of the shell icon for a path or shell: name.
pub fn rgba(path: &str, size: i32) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        // ICONONLY avoids document thumbnails; BIGGERSIZEOK lets the shell pick its best large icon.
        let hbmp = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let mut bm = BITMAP::default();
        GetObjectW(HGDIOBJ(hbmp.0), size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        if w <= 0 || h <= 0 { let _ = DeleteObject(HGDIOBJ(hbmp.0)); return None; }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let hdc = GetDC(None);
        GetDIBits(hdc, hbmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, hdc);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));

        // premultiplied BGRA -> straight RGBA; a bitmap with no alpha at all is opaque
        let any_alpha = px.chunks(4).any(|p| p[3] != 0);
        for p in px.chunks_mut(4) {
            let a = if any_alpha { p[3] } else { 255 };
            let un = |c: u8| if a == 0 || a == 255 { c } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
            let (b, g, r) = (un(p[0]), un(p[1]), un(p[2]));
            p[0] = r; p[1] = g; p[2] = b; p[3] = a;
        }
        Some((px, w as u32, h as u32))
    }
}

fn png_data_url(px: &[u8], w: u32, h: u32) -> Option<String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(px).ok()?;
    }
    Some(format!("data:image/png;base64,{}", b64(&out)))
}

fn shell_url(path: &str, size: i32) -> Option<String> {
    let exists = std::path::Path::new(path).exists() || path.to_ascii_lowercase().starts_with("shell:");
    if !exists { return None; }
    let (px, w, h) = rgba(path, size)?;
    png_data_url(&px, w, h)
}

fn expand(p: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    let src = HSTRING::from(p);
    let mut buf = vec![0u16; 2048];
    let n = unsafe { ExpandEnvironmentStringsW(&src, Some(&mut buf)) } as usize;
    if n == 0 || n > buf.len() { return p.to_string(); }
    String::from_utf16_lossy(&buf[..n - 1])
}

/// An icon as a data URL for the page: the custom file when set (images as they are, other files
/// through the shell), else the App target's shell icon. None means "use the kind's glyph".
pub fn for_item(custom: Option<&str>, kind: &str, target: &str, size: i32) -> Option<String> {
    let key = format!("{}|{kind}|{target}|{size}", custom.unwrap_or(""));
    if let Some(hit) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(&key).cloned())) { return hit; }
    let result = custom.filter(|c| !c.trim().is_empty()).and_then(|c| {
        let path = expand(c.trim().trim_matches('"'));
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let mime = match ext.as_str() { "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "bmp" => "image/bmp", "webp" => "image/webp", _ => "" };
        if !mime.is_empty() {
            std::fs::read(&path).ok().map(|b| format!("data:{mime};base64,{}", b64(&b)))
        } else {
            shell_url(&path, size)
        }
    }).or_else(|| {
        (kind == "App" && !target.trim().is_empty()).then(|| crate::paths::resolve(target).unwrap_or_else(|| expand(target.trim().trim_matches('"'))))
            .and_then(|p| shell_url(&p, size))
    });
    if let Ok(mut c) = CACHE.lock() { c.get_or_insert_with(HashMap::new).insert(key, result.clone()); }
    result
}

/// Forgets cached icons (after an item's target or icon changes).
pub fn clear_cache() {
    if let Ok(mut c) = CACHE.lock() { *c = None; }
}
