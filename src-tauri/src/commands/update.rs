use serde_json::{json, Value};
use tauri::{AppHandle, State};

use crate::state::AppState;

#[tauri::command]
pub fn update_get_state(state: State<'_, AppState>) -> Value {
    serde_json::to_value(state.update_service.get_state()).unwrap_or_else(|_| json!({}))
}

#[tauri::command]
pub async fn update_check(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(serde_json::to_value(state.update_service.check_for_updates().await).unwrap_or_else(|_| json!({})))
}

#[tauri::command]
pub async fn update_download(state: State<'_, AppState>, opts: Option<Value>) -> Result<Value, String> {
    let asset_name = opts
        .as_ref()
        .and_then(|v| v.get("assetName"))
        .and_then(|v| v.as_str());
    Ok(state.update_service.download_update(asset_name).await)
}

#[tauri::command]
pub fn update_cancel_download(state: State<'_, AppState>) -> Value {
    state.update_service.cancel_download()
}

#[tauri::command]
pub fn update_install(app: AppHandle, state: State<'_, AppState>) -> Value {
    state.update_service.install_update(&app)
}

#[tauri::command]
pub fn update_reveal_file(state: State<'_, AppState>) -> Value {
    state.update_service.reveal_downloaded_file()
}

#[tauri::command]
pub fn update_open_release_page(state: State<'_, AppState>) -> Value {
    state.update_service.open_release_page()
}
