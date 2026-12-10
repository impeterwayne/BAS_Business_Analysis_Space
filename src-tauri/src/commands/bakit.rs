use serde_json::Value;
use tauri::{AppHandle, Emitter, State};

use crate::services::{bakit, mobilerun_setup};
use crate::state::AppState;

#[tauri::command]
pub fn bakit_mcp_status(state: State<'_, AppState>, opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    bakit::get_mobilerun_mcp_status(&state.paths, project_path)
}

#[tauri::command]
pub fn bakit_mcp_register(state: State<'_, AppState>, opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    bakit::register_mobilerun_mcp(&state.paths, project_path)
}

#[tauri::command]
pub fn bakit_mcp_unregister(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    bakit::unregister_mobilerun_mcp(project_path)
}

#[tauri::command]
pub fn bakit_mcp_unregister_global() -> Value {
    bakit::unregister_global_mobilerun_mcp()
}

#[tauri::command]
pub fn mobilerun_setup_status() -> Value {
    mobilerun_setup::get_mobilerun_setup_status()
}

#[tauri::command]
pub fn mobilerun_setup_install(app: AppHandle) -> Value {
    mobilerun_setup::install_mobilerun(|line| {
        let _ = app.emit("mobilerun-setup:log", line);
    })
}

#[tauri::command]
pub fn bakit_figma_mcp_status(state: State<'_, AppState>, opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    bakit::get_figma_mcp_status(&state.paths, project_path)
}

#[tauri::command]
pub fn bakit_figma_mcp_register(state: State<'_, AppState>, opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    bakit::register_figma_mcp(&state.paths, project_path)
}

#[tauri::command]
pub fn bakit_figma_mcp_unregister(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    bakit::unregister_figma_mcp(project_path)
}

#[tauri::command]
pub fn bakit_agents_md_status(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    let source_path = opts.get("sourcePath").and_then(|v| v.as_str()).unwrap_or("");
    bakit::get_agents_md_block_status(project_path, source_path)
}

#[tauri::command]
pub fn bakit_agents_md_apply(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    let source_path = opts.get("sourcePath").and_then(|v| v.as_str()).unwrap_or("");
    bakit::apply_agents_md_block(project_path, source_path)
}

#[tauri::command]
pub fn bakit_agents_md_remove(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    bakit::remove_agents_md_block(project_path)
}
