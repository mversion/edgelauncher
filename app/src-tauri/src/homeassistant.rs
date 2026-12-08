//! Reads and switches Home Assistant entities. Port of HomeAssistant.cs.
//!
//! Signs in with either the address and token saved in Settings (token DPAPI-encrypted for the
//! current Windows user, base64), or a PowerShell Export-Clixml credential file
//! (Settings.HomeAssistantCredential, default home-assistant.xml in the data folder) whose user
//! name is the Home Assistant address and whose password is a long-lived token. Make one with:
//! Get-Credential | Export-Clixml "$env:USERPROFILE\.edgelauncher\home-assistant.xml"
//! When both are set, the Settings address and token win.
#![allow(dead_code)]

use base64::Engine;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

#[derive(Default)]
struct Conf {
    credential_file: Option<String>,
    url: Option<String>,
    token_protected: Option<String>,
    /// (address without trailing slash, token), read once per configure().
    cached: Option<(String, String)>,
}

static CONF: Mutex<Conf> = Mutex::new(Conf { credential_file: None, url: None, token_protected: None, cached: None });

fn http() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().timeout(Duration::from_secs(10)).build().unwrap_or_default())
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Set from the settings at startup and whenever they change.
pub fn configure(credential_path: Option<String>, url: Option<String>, token_protected: Option<String>) {
    if let Ok(mut c) = CONF.lock() {
        c.credential_file = non_empty(credential_path).map(|p| crate::jumplists::expand_env(&p));
        c.url = non_empty(url);
        c.token_protected = non_empty(token_protected);
        c.cached = None;
    }
}

/// The credential file in use (configured, or home-assistant.xml in the data folder).
pub fn credential_path() -> String {
    let configured = CONF.lock().ok().and_then(|c| c.credential_file.clone());
    configured.unwrap_or_else(|| crate::config::default_folder().join("home-assistant.xml").display().to_string())
}

fn credential() -> Result<(String, String), String> {
    let (url, token) = {
        let c = CONF.lock().map_err(|_| "Home Assistant settings are unavailable.".to_string())?;
        if let Some(hit) = &c.cached {
            return Ok(hit.clone());
        }
        (c.url.clone(), c.token_protected.clone())
    };
    let cred = match (url, token) {
        (Some(url), Some(token)) => {
            let blob = base64::engine::general_purpose::STANDARD
                .decode(token.as_bytes())
                .map_err(|_| "The saved Home Assistant token is damaged; enter it again in Settings.".to_string())?;
            let plain = unprotect(&blob)?;
            let token = String::from_utf8(plain).map_err(|_| "The saved Home Assistant token is damaged; enter it again in Settings.".to_string())?;
            (url.trim_end_matches('/').to_string(), token)
        }
        _ => read_credential_file(&credential_path())?,
    };
    if let Ok(mut c) = CONF.lock() {
        c.cached = Some(cred.clone());
    }
    Ok(cred)
}

fn read_credential_file(path: &str) -> Result<(String, String), String> {
    if !std::path::Path::new(path).is_file() {
        return Err(format!("No Home Assistant sign-in at {path}."));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Couldn't read {path}: {e}"))?;
    let text = decode_text(&bytes);
    let bad = || format!("{path} isn't a PowerShell credential file (Get-Credential | Export-Clixml).");
    let url = clixml_value(&text, "S", "UserName").ok_or_else(bad)?;
    let hex = clixml_value(&text, "SS", "Password").ok_or_else(bad)?;
    // ConvertFrom-SecureString's format: hex of the DPAPI-protected UTF-16 text, current user.
    let protected = from_hex(hex.trim()).ok_or_else(bad)?;
    let plain = unprotect(&protected)?;
    let units: Vec<u16> = plain.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
    let token = String::from_utf16_lossy(&units);
    Ok((url.trim().trim_end_matches('/').to_string(), token))
}

/// Windows PowerShell writes Clixml as UTF-16, PowerShell 7 as UTF-8.
fn decode_text(b: &[u8]) -> String {
    let utf16 = |b: &[u8], be: bool| {
        let units: Vec<u16> = b
            .chunks_exact(2)
            .map(|p| if be { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match b {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, false),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, true),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [_, 0, ..] => utf16(b, false),
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

/// Text of the first <tag ... N="name">text</tag> in a Clixml document.
fn clixml_value(doc: &str, tag: &str, name: &str) -> Option<String> {
    let open = format!("<{tag} ");
    let close = format!("</{tag}>");
    let attr = format!("N=\"{name}\"");
    let mut from = 0;
    while let Some(i) = doc[from..].find(&open) {
        let start = from + i;
        let gt = start + doc[start..].find('>')?;
        let head = &doc[start..gt];
        from = gt;
        if !head.contains(&attr) {
            continue;
        }
        if head.ends_with('/') {
            return Some(String::new());
        }
        let end = gt + 1 + doc[gt + 1..].find(&close)?;
        return Some(unescape(&doc[gt + 1..end]));
    }
    None
}

/// XML entities, then PowerShell's _xHHHH_ escapes.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        let Some(semi) = after.find(';') else {
            out.push_str(after);
            rest = "";
            break;
        };
        let ent = &after[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &after[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    // _x000A_ and friends
    let mut res = String::with_capacity(out.len());
    let mut r = out.as_str();
    while let Some(i) = r.find("_x") {
        res.push_str(&r[..i]);
        let cand = &r[i..];
        let code = cand.get(2..6).filter(|h| h.chars().all(|c| c.is_ascii_hexdigit()));
        if let (Some(h), Some("_")) = (code, cand.get(6..7)) {
            if let Some(c) = u32::from_str_radix(h, 16).ok().and_then(char::from_u32) {
                res.push(c);
                r = &cand[7..];
                continue;
            }
        }
        res.push_str("_x");
        r = &cand[2..];
    }
    res.push_str(r);
    res
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

// --- DPAPI ---------------------------------------------------------------------------

fn take_blob(out: &CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if out.pbData.is_null() {
        return vec![];
    }
    let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
    unsafe {
        LocalFree(Some(HLOCAL(out.pbData as *mut _)));
    }
    v
}

fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output) }
        .map_err(|_| "Couldn't decrypt the Home Assistant sign-in (it only opens for the Windows user who made it).".to_string())?;
    Ok(take_blob(&output))
}

/// Encrypts a token for the current Windows user (DPAPI), as base64 for Settings.HomeAssistantToken.
pub fn protect(token: &str) -> Result<String, String> {
    let data = token.trim().as_bytes();
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptProtectData(&input, windows::core::w!("Edge Launcher Home Assistant token"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output) }
        .map_err(|e| format!("Couldn't encrypt the token: {}", e.message()))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(take_blob(&output)))
}

// --- REST ----------------------------------------------------------------------------

fn describe(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "Home Assistant didn't answer within 10 seconds.".into()
    } else if e.is_connect() {
        format!("Couldn't reach Home Assistant: {e}")
    } else {
        e.to_string()
    }
}

async fn send(url: &str, token: &str, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, String> {
    let mut req = http().request(method, format!("{url}{path}")).bearer_auth(token);
    if let Some(b) = body {
        req = req.json(&b);
    }
    let res = req.send().await.map_err(describe)?;
    let status = res.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 => "Home Assistant refused the token (401 Unauthorized).".into(),
            404 => format!("Home Assistant has no {path} (404 Not Found)."),
            _ => format!("Home Assistant answered {status} for {path}."),
        });
    }
    let text = res.text().await.map_err(describe)?;
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

async fn request(method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, String> {
    let (url, token) = credential()?;
    send(&url, &token, method, path, body).await
}

/// The entity's state ("on", "off", "unavailable"...) and friendly name.
pub async fn state(entity: &str) -> Result<(String, Option<String>), String> {
    let v = request(reqwest::Method::GET, &format!("/api/states/{entity}"), None).await?;
    let state = v.get("state").and_then(Value::as_str).unwrap_or("unknown").to_string();
    let name = v.pointer("/attributes/friendly_name").and_then(Value::as_str).map(str::to_string);
    Ok((state, name))
}

/// Each entity's state; any failure reads as "unavailable" (the tile's amber dot).
/// Use `state` for the reason, e.g. to log it.
pub async fn states(entities: Vec<String>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for e in entities {
        if out.contains_key(&e) {
            continue;
        }
        let s = state(&e).await.map(|(s, _)| s).unwrap_or_else(|_| "unavailable".into());
        out.insert(e, s);
    }
    out
}

/// Calls <domain>.<service> on the entity, e.g. switch.turn_on (an item's Arguments may name
/// another service). Returns the states Home Assistant reports as changed by the call.
pub async fn call(entity: &str, service: &str) -> Result<Vec<Value>, String> {
    let domain = entity.split('.').next().unwrap_or(entity);
    let v = request(reqwest::Method::POST, &format!("/api/services/{domain}/{service}"), Some(serde_json::json!({ "entity_id": entity }))).await?;
    Ok(match v {
        Value::Array(a) => a,
        _ => vec![],
    })
}

/// turn_on / turn_off, then the entity's state as Home Assistant reports it right after.
/// (A wake-on-LAN switch can still read "off" until the PC boots; keep polling `state`.)
pub async fn set(entity: &str, on: bool) -> Result<String, String> {
    let changed = call(entity, if on { "turn_on" } else { "turn_off" }).await?;
    let reported = changed
        .iter()
        .find(|s| s.get("entity_id").and_then(Value::as_str) == Some(entity))
        .and_then(|s| s.get("state").and_then(Value::as_str))
        .map(str::to_string);
    match reported {
        Some(s) => Ok(s),
        None => state(entity).await.map(|(s, _)| s),
    }
}

async fn describe_server(url: &str, token: &str) -> Result<String, String> {
    match send(url, token, reqwest::Method::GET, "/api/config", None).await {
        Ok(v) => {
            let version = v.get("version").and_then(Value::as_str).unwrap_or("?");
            let place = v.get("location_name").and_then(Value::as_str).filter(|s| !s.is_empty());
            Ok(match place {
                Some(p) => format!("Connected to {p}, Home Assistant {version}."),
                None => format!("Connected to Home Assistant {version}."),
            })
        }
        Err(_) => {
            let v = send(url, token, reqwest::Method::GET, "/api/", None).await?;
            Ok(v.get("message").and_then(Value::as_str).unwrap_or("Connected.").to_string())
        }
    }
}

/// Signs in with the configured sign-in and reports the server's name and version.
pub async fn test() -> Result<String, String> {
    let (url, token) = credential()?;
    describe_server(&url, &token).await
}

/// The same check for an address and plain token typed in Settings but not saved yet.
pub async fn test_with(url: &str, token: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/');
    if url.is_empty() || token.trim().is_empty() {
        return Err("Enter the Home Assistant address and a long-lived token.".into());
    }
    describe_server(url, token.trim()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clixml_parsing() {
        let doc = r#"<Objs Version="1.1.0.1" xmlns="http://schemas.microsoft.com/powershell/2004/04"><Obj RefId="0"><Props><S N="UserName">http://h:8123/?a=1&amp;b=2</S><SS N="Password">0a0B</SS></Props></Obj></Objs>"#;
        assert_eq!(clixml_value(doc, "S", "UserName").as_deref(), Some("http://h:8123/?a=1&b=2"));
        assert_eq!(clixml_value(doc, "SS", "Password").as_deref(), Some("0a0B"));
        assert_eq!(from_hex("0a0B"), Some(vec![10, 11]));
        assert_eq!(unescape("a_x000A_b"), "a\nb");
        let utf16: Vec<u8> = [0xFFu8, 0xFE].into_iter().chain("<S N=\"x\">y</S>".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(clixml_value(&decode_text(&utf16), "S", "x").as_deref(), Some("y"));
    }

    #[test]
    fn protect_round_trip() {
        let p = protect("abc.def").unwrap();
        let blob = base64::engine::general_purpose::STANDARD.decode(p).unwrap();
        assert_eq!(unprotect(&blob).unwrap(), b"abc.def");
    }

    /// Reads (never switches) the Home Assistant tiles of the real config. Prints states only.
    #[test]
    #[ignore]
    fn read_real_states() {
        let store = crate::config::Store { folder: crate::config::default_folder(), is_override: true };
        let (cfg, _) = store.load();
        let s = &cfg.settings;
        configure(s.home_assistant_credential.clone(), s.home_assistant_url.clone(), s.home_assistant_token.clone());
        let ents: Vec<String> = cfg.groups.iter().flat_map(|g| g.items.iter()).filter(|i| i.kind == "HomeAssistant").map(|i| i.target.clone()).collect();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            println!("test(): {:?}", test().await);
            for e in &ents {
                println!("{e}: {:?}", state(e).await);
            }
            println!("states(): {:?}", states(ents.clone()).await);
        });
    }
}
