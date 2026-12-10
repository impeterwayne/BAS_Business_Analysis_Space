use serde_json::{json, Value};
use tauri::State;

use crate::services::syncthing::{ConfigureRootOpts, ResolveConflictOpts, ToggleProjectOpts};
use crate::state::AppState;

#[tauri::command]
pub async fn syncthing_get_state(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(serde_json::to_value(state.syncthing_service.get_state().await).unwrap_or_else(|_| json!({})))
}

#[tauri::command]
pub async fn syncthing_configure_root(state: State<'_, AppState>, opts: Option<Value>) -> Result<Value, String> {
    let parsed: ConfigureRootOpts = opts
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    Ok(state.syncthing_service.configure_root(parsed).await)
}

#[tauri::command]
pub async fn syncthing_toggle_project(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    Ok(match serde_json::from_value::<ToggleProjectOpts>(opts) {
        Ok(parsed) => state.syncthing_service.toggle_project(parsed).await,
        Err(e) => json!({ "success": false, "error": e.to_string() }),
    })
}

#[tauri::command]
pub async fn syncthing_rescan(state: State<'_, AppState>, opts: Option<Value>) -> Result<Value, String> {
    let project_path = opts
        .as_ref()
        .and_then(|v| v.get("projectPath"))
        .and_then(|v| v.as_str());
    Ok(state.syncthing_service.rescan(project_path).await)
}

#[tauri::command]
pub async fn syncthing_start_daemon(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(state.syncthing_service.start_daemon().await)
}

#[tauri::command]
pub async fn syncthing_open_web_ui(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(state.syncthing_service.open_web_ui().await)
}

#[tauri::command]
pub async fn syncthing_resolve_conflict(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    Ok(match serde_json::from_value::<ResolveConflictOpts>(opts) {
        Ok(parsed) => state.syncthing_service.resolve_conflict(parsed).await,
        Err(e) => json!({ "success": false, "error": e.to_string() }),
    })
}

#[tauri::command]
pub async fn syncthing_import_discovered_project(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    Ok(state
        .syncthing_service
        .import_discovered_project(project_path)
        .await)
}
