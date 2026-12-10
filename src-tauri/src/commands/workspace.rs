use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State, Window};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};

use crate::platform::{home_dir, normalize_fs_path, IS_MAC, IS_WIN};
use crate::services::{launchers, symlinks, toolkit};
use crate::state::AppState;

#[allow(unused_mut)]
fn attach_dialog_parent<R: tauri::Runtime>(
    mut builder: FileDialogBuilder<R>,
    window: &Window<R>,
) -> FileDialogBuilder<R> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        builder = builder.set_parent(window);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = window;
    builder
}

fn picked_to_path(picked: Option<FilePath>) -> Option<PathBuf> {
    picked.and_then(|fp| fp.simplified().into_path().ok())
}

fn picked_to_string(picked: Option<FilePath>) -> Option<String> {
    picked_to_path(picked).map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn get_workspaces(state: State<'_, AppState>) -> Vec<Value> {
    state.workspace_service.get_workspaces()
}

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> Value {
    serde_json::to_value(state.workspace_service.get_settings()).unwrap_or_else(|_| json!({}))
}

#[tauri::command]
pub fn settings_update(state: State<'_, AppState>, settings: Value) -> Value {
    serde_json::to_value(state.workspace_service.update_settings(&settings))
        .unwrap_or_else(|_| json!({}))
}

#[tauri::command]
pub async fn select_executable(app: AppHandle, window: Window) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = attach_dialog_parent(
        app.dialog().file().set_title("Select Executable Path"),
        &window,
    );
    if IS_MAC {
        builder = builder
            .set_directory("/Applications")
            .add_filter("Applications", &["app"]);
    } else if IS_WIN {
        builder = builder.add_filter("Executables", &["exe", "cmd", "bat", "sh", "lnk"]);
    }
    builder.pick_file(move |picked| {
        let _ = tx.send(picked_to_string(picked));
    });
    rx.await.ok().flatten()
}

#[tauri::command]
pub async fn select_directory(app: AppHandle, window: Window, title: Option<String>) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = attach_dialog_parent(
        app.dialog()
            .file()
            .set_title(title.as_deref().unwrap_or("Select Folder")),
        &window,
    );
    if IS_WIN {
        if Path::new("D:\\").exists() {
            builder = builder.set_directory("D:\\");
        }
    } else {
        builder = builder.set_directory(home_dir());
    }
    builder.pick_folder(move |picked| {
        let _ = tx.send(picked_to_string(picked));
    });
    rx.await.ok().flatten()
}

#[tauri::command]
pub async fn add_project(
    app: AppHandle,
    window: Window,
    state: State<'_, AppState>,
) -> Result<Option<Value>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let builder = attach_dialog_parent(
        app.dialog().file().set_title("Select a Project Folder"),
        &window,
    );
    builder.pick_folder(move |picked| {
        let _ = tx.send(picked_to_string(picked));
    });
    let Some(folder) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    Ok(Some(state.workspace_service.add_project(&folder)))
}

#[tauri::command]
pub fn remove_project(state: State<'_, AppState>, path: String) -> bool {
    state.workspace_service.remove_project(&path)
}

#[tauri::command]
pub fn dir_create(dir_path: String) -> Value {
    match fs::create_dir_all(normalize_fs_path(&dir_path)) {
        Ok(()) => json!({ "success": true }),
        Err(e) => json!({ "success": false, "error": e.to_string() }),
    }
}

#[tauri::command]
pub fn path_exists(path: String) -> bool {
    normalize_fs_path(&path).exists()
}

#[tauri::command]
pub async fn select_apk_file(app: AppHandle, window: Window) -> Option<Value> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let builder = attach_dialog_parent(
        app.dialog()
            .file()
            .set_title("Select APK or XAPK File")
            .add_filter("Android Packages", &["apk", "xapk", "apks"]),
        &window,
    );
    builder.pick_file(move |picked| {
        let _ = tx.send(picked_to_path(picked));
    });
    let file_path = rx.await.ok().flatten()?;
    let size = fs::metadata(&file_path).map(|m| m.len()).unwrap_or(0);
    let name = file_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(json!({
        "path": file_path.to_string_lossy(),
        "name": name,
        "size": size,
    }))
}

#[tauri::command]
pub fn get_file_info(file_path: String) -> Value {
    if file_path.is_empty() {
        return Value::Null;
    }
    let p = normalize_fs_path(&file_path);
    let Ok(meta) = fs::metadata(&p) else {
        return Value::Null;
    };
    json!({
        "path": file_path,
        "name": p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        "size": meta.len(),
        "isFile": meta.is_file(),
    })
}

#[tauri::command]
pub fn symlink_check_status(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    let name = opts.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let target_path = opts.get("targetPath").and_then(|v| v.as_str()).unwrap_or("");
    symlinks::check_symlink_status(project_path, name, target_path)
}

#[tauri::command]
pub fn symlink_create(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    let name = opts.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let target_path = opts.get("targetPath").and_then(|v| v.as_str()).unwrap_or("");
    symlinks::create_symlink(project_path, name, target_path)
}

#[tauri::command]
pub fn symlink_delete(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    let name = opts.get("name").and_then(|v| v.as_str()).unwrap_or("");
    symlinks::delete_symlink(project_path, name)
}

#[tauri::command]
pub fn symlink_scan(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    symlinks::scan_symlinks(project_path)
}

#[tauri::command]
pub fn toolkit_get_default_sources(state: State<'_, AppState>) -> Value {
    toolkit::get_default_toolkit_sources(&state.paths)
}

#[tauri::command]
pub fn toolkit_check_status(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    let name = opts.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let source_path = opts.get("sourcePath").and_then(|v| v.as_str());
    toolkit::check_toolkit_status(project_path, name, source_path)
}

#[tauri::command]
pub fn toolkit_deploy(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    let name = opts.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let source_path = opts.get("sourcePath").and_then(|v| v.as_str()).unwrap_or("");
    let preserve = opts.get("preserveExisting").and_then(|v| v.as_bool()).unwrap_or(false);
    toolkit::deploy_toolkit(project_path, name, source_path, preserve)
}

#[tauri::command]
pub fn toolkit_remove(opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    let name = opts.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let source_path = opts.get("sourcePath").and_then(|v| v.as_str());
    toolkit::remove_toolkit(project_path, name, source_path)
}

#[tauri::command]
pub fn project_update_metadata(state: State<'_, AppState>, project_path: String, metadata: Value) -> Value {
    state.workspace_service.update_project_metadata(&project_path, &metadata)
}

#[tauri::command]
pub fn project_add_apk(state: State<'_, AppState>, project_path: String, apk: Value) -> Value {
    state.workspace_service.add_project_apk(&project_path, &apk)
}

#[tauri::command]
pub fn project_remove_apk(state: State<'_, AppState>, project_path: String, apk_id: String) -> Value {
    state.workspace_service.remove_project_apk(&project_path, &apk_id)
}

#[tauri::command]
pub fn project_add_competitor(state: State<'_, AppState>, project_path: String, competitor: Value) -> Value {
    state.workspace_service.add_project_competitor(&project_path, &competitor)
}

#[tauri::command]
pub fn project_update_competitor(state: State<'_, AppState>, project_path: String, competitor: Value) -> Value {
    state.workspace_service.update_project_competitor(&project_path, &competitor)
}

#[tauri::command]
pub fn project_remove_competitor(state: State<'_, AppState>, project_path: String, competitor_id: String) -> Value {
    state.workspace_service.remove_project_competitor(&project_path, &competitor_id)
}

#[tauri::command]
pub fn project_link_competitor_apk(
    state: State<'_, AppState>,
    project_path: String,
    competitor_id: String,
    apk: Value,
) -> Value {
    state
        .workspace_service
        .link_competitor_apk(&project_path, &competitor_id, &apk)
}

#[tauri::command]
pub fn project_unlink_competitor_apk(
    state: State<'_, AppState>,
    project_path: String,
    competitor_id: String,
) -> Value {
    state
        .workspace_service
        .unlink_competitor_apk(&project_path, &competitor_id)
}

#[tauri::command]
pub fn project_sync_ba_config(state: State<'_, AppState>, opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    state.workspace_service.sync_ba_project_config(project_path)
}

#[tauri::command]
pub async fn competitor_detect_app(state: State<'_, AppState>, url: String) -> Result<Value, String> {
    Ok(launchers::detect_competitor_from_url(&state.http, &url).await)
}

#[tauri::command]
pub async fn competitor_fetch_icon(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str());
    let competitor_id = opts.get("competitorId").and_then(|v| v.as_str());
    let url = opts.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    let pkg = opts.get("packageName").and_then(|v| v.as_str()).unwrap_or("").trim();
    let query = if !url.is_empty() { url } else { pkg };
    if query.is_empty() {
        return Ok(json!({ "success": false, "error": "No URL or package name provided" }));
    }
    let detected = launchers::detect_competitor_from_url(&state.http, query).await;
    if detected.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
        if let Some(icon_url) = detected.get("iconUrl").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            if let (Some(pp), Some(cid)) = (project_path, competitor_id) {
                state
                    .workspace_service
                    .update_project_competitor(pp, &json!({ "id": cid, "iconUrl": icon_url }));
            }
            return Ok(json!({ "success": true, "iconUrl": icon_url }));
        }
    }
    let err = detected
        .get("error")
        .and_then(|v| v.as_str())
        .unwrap_or("Icon not found");
    Ok(json!({ "success": false, "error": err }))
}

#[tauri::command]
pub async fn adb_install_apk(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let apk_path = opts.get("apkPath").and_then(|v| v.as_str()).unwrap_or("");
    let serial = opts.get("serial").and_then(|v| v.as_str());
    Ok(state.device_service.install_apk(serial, apk_path).await)
}

#[tauri::command]
pub async fn adb_launch_app(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str());
    let package_name = opts.get("packageName").and_then(|v| v.as_str());
    let apk_path = opts.get("apkPath").and_then(|v| v.as_str());
    Ok(state.device_service.launch_app(serial, package_name, apk_path).await)
}
