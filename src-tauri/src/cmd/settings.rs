#![allow(clippy::needless_pass_by_value)]

use std::fs;
use std::path::PathBuf;
use tauri::Manager;

use models::AppSettings;

fn settings_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("settings.toml"))
}

#[must_use]
pub fn load_initial_settings(app: &tauri::AppHandle) -> AppSettings {
    let path = app
        .path()
        .app_data_dir()
        .map_or_default(|d| d.join("settings.toml"));

    if !path.exists() {
        tracing::info!("no settings file yet; using defaults");
        return AppSettings::default();
    }
    match fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|s| toml::from_str::<AppSettings>(&s).map_err(|e| e.to_string()))
    {
        Ok(settings) => settings,
        Err(e) => {
            tracing::warn!(path = %path.display(), "settings file couldn't be read, using defaults: {e}");
            AppSettings::default()
        }
    }
}

/// # Errors
///
/// Returns an error if the settings file cannot be read.
#[tauri::command]
#[tracing::instrument(skip_all, err)]
pub fn load_settings(app: tauri::AppHandle) -> Result<AppSettings, String> {
    let path = settings_path(&app)?;

    if !path.exists() {
        return Ok(AppSettings::default());
    }

    let contents =
        fs::read_to_string(&path).map_err(|e| format!("Failed to read settings: {e}"))?;

    toml::from_str::<AppSettings>(&contents).map_err(|e| format!("Failed to parse settings: {e}"))
}

/// # Errors
///
/// Returns an error if the settings file cannot be written.
#[tauri::command]
#[tracing::instrument(skip_all, err)]
pub fn save_settings(app: tauri::AppHandle, settings: AppSettings) -> Result<(), String> {
    let path = settings_path(&app)?;

    let contents = toml::to_string_pretty(&settings)
        .map_err(|e| format!("Failed to serialize settings: {e}"))?;

    fs::write(&path, contents).map_err(|e| format!("Failed to write settings: {e}"))?;

    Ok(())
}

/// Zooms the whole interface. `scale` is a percentage (100 = normal).
/// Called live from the Settings tab; the saved value is re-applied at
/// startup in `lib.rs`.
///
/// # Errors
///
/// Returns an error if the webview rejects the zoom level.
#[tauri::command]
#[tracing::instrument(skip_all, err)]
pub fn set_ui_scale(webview: tauri::Webview, scale: u32) -> Result<(), String> {
    webview
        .set_zoom(models::ui_scale_factor(scale))
        .map_err(|e| format!("Failed to set UI scale: {e}"))
}

/// # Errors
///
/// Returns an error if the settings file cannot be written.
#[tauri::command]
#[tracing::instrument(skip_all, err)]
pub fn reset_settings(app: tauri::AppHandle) -> Result<AppSettings, String> {
    let defaults = AppSettings::default();
    save_settings(app, defaults.clone())?;
    Ok(defaults)
}
