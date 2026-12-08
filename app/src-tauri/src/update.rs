//! Updates from GitHub Releases with Tauri's updater plugin, as Mise does: `build-windows.ps1
//! -Public` makes the signed NSIS installer and latest-windows.json, `publish-github.ps1` puts them
//! on the release, and the plugin checks the signature against the public key in
//! tauri.conf.json before running the installer. The app closes while the installer runs and the
//! installer opens it again.
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::UpdaterExt;

pub const RELEASES: &str = "https://github.com/mversion/traylauncher/releases";

#[derive(Debug, Clone, Serialize)]
pub struct DesktopUpdate {
    pub version: String,
    pub current: String,
    pub notes: Option<String>,
}

async fn check(app: &AppHandle) -> Result<Option<tauri_plugin_updater::Update>, String> {
    let mut builder = app.updater_builder().timeout(Duration::from_secs(30));
    // For testing an update before it is public: TRAYLAUNCHER_UPDATE_URL=https://…/latest-windows.json
    if let Some(url) = std::env::var("TRAYLAUNCHER_UPDATE_URL").ok().and_then(|u| u.parse().ok()) {
        builder = builder.endpoints(vec![url]).map_err(|e| e.to_string())?;
    }
    builder
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())
}

/// Is a newer version published? None when up to date.
#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<Option<DesktopUpdate>, String> {
    let found = check(&app).await?.map(|u| DesktopUpdate { version: u.version.clone(), current: u.current_version.clone(), notes: u.body.clone() });
    crate::set_update(&app, found.clone());
    Ok(found)
}

/// Download, verify and run the installer. Progress goes out as `update-progress` { done, total }.
/// A copy run from a build folder (no uninstaller beside it) opens the release page instead.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<(), String> {
    if !crate::startup::is_installed() {
        crate::actions_open_url(&format!("{RELEASES}/latest"));
        return Ok(());
    }
    let Some(update) = check(&app).await? else { return Err("Already up to date.".into()) };
    let mut done: u64 = 0;
    let progress = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                done += chunk as u64;
                let _ = progress.emit("update-progress", serde_json::json!({ "done": done, "total": total }));
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())
}

/// A minute after start, then daily.
pub fn start_checks(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            if let Ok(found) = check(&app).await {
                let found = found.map(|u| DesktopUpdate { version: u.version.clone(), current: u.current_version.clone(), notes: u.body.clone() });
                crate::set_update(&app, found);
            }
            tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
        }
    });
}
