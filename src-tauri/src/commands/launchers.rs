use serde_json::{json, Value};
use tauri::State;

use crate::platform::open_external_url;
use crate::services::device::{CaptureUiOptions, MirrorOptions};
use crate::services::launchers;
use crate::state::AppState;

#[tauri::command]
pub fn detect_integration_paths(state: State<'_, AppState>) -> Value {
    let syncthing_bin = state.syncthing_service.resolve_binary_path(None);
    launchers::detect_integration_paths(&state.paths, syncthing_bin)
}

#[tauri::command]
pub fn open_external(url: String) -> Value {
    match open_external_url(&url, false) {
        Ok(()) => json!({ "success": true }),
        Err(e) => json!({ "success": false, "error": e }),
    }
}

#[tauri::command]
pub fn open_in_explorer(path: String) -> Value {
    launchers::open_in_explorer(&path)
}

#[tauri::command]
pub fn open_in_vscode(state: State<'_, AppState>, path: String) -> Value {
    let settings = state.workspace_service.get_settings();
    launchers::open_in_vscode(&settings, &path)
}

#[tauri::command]
pub fn open_in_android_studio(state: State<'_, AppState>, path: String) -> Value {
    let settings = state.workspace_service.get_settings();
    launchers::open_in_android_studio(&settings, &path)
}

#[tauri::command]
pub fn open_in_antigravity(state: State<'_, AppState>, path: String) -> Value {
    let settings = state.workspace_service.get_settings();
    launchers::open_in_antigravity(&settings, &path)
}

#[tauri::command]
pub fn open_in_antigravity_agent(state: State<'_, AppState>, path: Option<String>) -> Value {
    let _ = path;
    let settings = state.workspace_service.get_settings();
    launchers::open_in_antigravity_agent(&settings)
}

#[tauri::command]
pub fn open_in_claude_desktop(state: State<'_, AppState>, path: Option<String>) -> Value {
    let settings = state.workspace_service.get_settings();
    launchers::open_in_claude_desktop(&settings, path.as_deref().unwrap_or(""))
}

#[tauri::command]
pub fn open_in_figma(state: State<'_, AppState>, path_or_url: Option<String>) -> Value {
    let settings = state.workspace_service.get_settings();
    launchers::open_in_figma(&settings, path_or_url.as_deref())
}

#[tauri::command]
pub fn open_in_obsidian(state: State<'_, AppState>, path_or_vault: Option<String>) -> Value {
    let settings = state.workspace_service.get_settings();
    launchers::open_in_obsidian(&state.paths, &settings, path_or_vault.as_deref())
}

#[tauri::command]
pub async fn scrcpy_mirror(state: State<'_, AppState>, arg: Option<Value>) -> Result<Value, String> {
    let opts = match arg {
        Some(Value::String(serial)) => MirrorOptions {
            serial: Some(serial),
            ..Default::default()
        },
        Some(obj) => serde_json::from_value(obj).unwrap_or_default(),
        None => MirrorOptions::default(),
    };
    Ok(state.device_service.launch_mirror(opts).await)
}

#[tauri::command]
pub async fn scrcpy_capture_ui(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let parsed: CaptureUiOptions = serde_json::from_value(opts).unwrap_or_default();
    Ok(state.device_service.capture_ui(parsed).await)
}

#[tauri::command]
pub async fn scrcpy_device_list(state: State<'_, AppState>) -> Result<Value, String> {
    let devices = state.device_service.list_devices().await;
    let serials: Vec<String> = devices.into_iter().map(|d| d.serial).collect();
    Ok(json!({ "success": true, "devices": serials, "raw": "" }))
}
