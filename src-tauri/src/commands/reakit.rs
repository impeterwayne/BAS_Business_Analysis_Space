use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

use crate::services::reakit::{self, DecodeProgress};
use crate::state::AppState;

#[tauri::command]
pub async fn competitor_download_apk(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("");
    let competitor_id = opts.get("competitorId").and_then(|v| v.as_str()).unwrap_or("");
    let package_name = opts.get("packageName").and_then(|v| v.as_str()).unwrap_or("");
    let settings = state.workspace_service.get_settings();
    let custom = (!settings.reakit_path.is_empty()).then_some(settings.reakit_path.as_str());

    let result = reakit::download_competitor_apk(&state.paths, Some(project_path), package_name, custom).await;
    if result.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
        if let Some(apk_path) = result.get("apkPath").and_then(|v| v.as_str()) {
            state.workspace_service.link_competitor_apk(
                project_path,
                competitor_id,
                &json!({
                    "path": apk_path,
                    "name": result.get("apkName"),
                    "size": result.get("apkSize"),
                }),
            );
        }
    }
    Ok(result)
}

#[tauri::command]
pub async fn competitor_decompile_jadx(
    app: AppHandle,
    state: State<'_, AppState>,
    opts: Value,
) -> Result<Value, String> {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let competitor_id = opts.get("competitorId").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let package_name = opts.get("packageName").and_then(|v| v.as_str()).map(str::to_string);
    let apk_path = opts.get("apkPath").and_then(|v| v.as_str()).map(str::to_string);
    let settings = state.workspace_service.get_settings();
    let custom = (!settings.reakit_path.is_empty()).then_some(settings.reakit_path);

    let emit_progress = {
        let app_clone = app.clone();
        let comp_id = competitor_id.clone();
        Arc::new(move |p: DecodeProgress| {
            let _ = app_clone.emit(
                "competitor:decode-progress",
                json!({
                    "competitorId": comp_id,
                    "stage": p.stage,
                    "percent": p.percent,
                    "detail": p.detail,
                    "elapsedSec": p.elapsed_sec,
                }),
            );
        })
    };

    emit_progress(DecodeProgress {
        stage: "preparing".into(),
        percent: 8,
        detail: "Preparing decompiler...".into(),
        elapsed_sec: 0,
    });

    let result = reakit::decompile_competitor_jadx(
        &state.paths,
        Some(&project_path),
        package_name.as_deref(),
        apk_path.as_deref(),
        custom.as_deref(),
        emit_progress.clone(),
    )
    .await;

    if result.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
        if let Some(jadx_src) = result.get("jadxSourcePath").and_then(|v| v.as_str()) {
            state.workspace_service.update_project_competitor(
                &project_path,
                &json!({
                    "id": competitor_id,
                    "jadxSourcePath": jadx_src,
                    "jadxStatus": "ready",
                }),
            );
            emit_progress(DecodeProgress {
                stage: "completed".into(),
                percent: 100,
                detail: "Sources successfully extracted!".into(),
                elapsed_sec: 0,
            });
        }
    } else {
        let err = result
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Decompilation failed")
            .to_string();
        emit_progress(DecodeProgress {
            stage: "failed".into(),
            percent: 0,
            detail: err,
            elapsed_sec: 0,
        });
    }

    Ok(result)
}

#[tauri::command]
pub fn competitor_open_jadx_source(opts: Value) -> Value {
    let jadx_source_path = opts.get("jadxSourcePath").and_then(|v| v.as_str());
    let project_path = opts.get("projectPath").and_then(|v| v.as_str());
    let package_name = opts.get("packageName").and_then(|v| v.as_str());
    reakit::open_jadx_source(jadx_source_path, project_path, package_name)
}

#[tauri::command]
pub fn competitor_get_reakit_status(state: State<'_, AppState>, opts: Value) -> Value {
    let project_path = opts.get("projectPath").and_then(|v| v.as_str());
    let competitor_id = opts.get("competitorId").and_then(|v| v.as_str());
    let package_name = opts.get("packageName").and_then(|v| v.as_str());
    let apk_path = opts.get("apkPath").and_then(|v| v.as_str());
    let jadx_source_path = opts.get("jadxSourcePath").and_then(|v| v.as_str());

    let status = reakit::get_competitor_reakit_status(
        project_path,
        package_name,
        apk_path,
        jadx_source_path,
    );

    if let Some(pp) = project_path.filter(|s| !s.is_empty()) {
        if competitor_id.is_some() || package_name.is_some() {
            let mut update = serde_json::Map::new();
            if let Some(id) = competitor_id {
                update.insert("id".into(), Value::String(id.to_string()));
            }
            if let Some(pkg) = package_name {
                update.insert("packageName".into(), Value::String(pkg.to_string()));
            }
            let mut should_update = false;
            if status.get("hasJadx").and_then(|v| v.as_bool()).unwrap_or(false) {
                if let Some(jp) = status.get("jadxSourcePath").cloned() {
                    update.insert("jadxStatus".into(), Value::String("ready".into()));
                    update.insert("jadxSourcePath".into(), jp);
                    should_update = true;
                }
            }
            if status.get("hasApk").and_then(|v| v.as_bool()).unwrap_or(false) {
                if let Some(ap) = status.get("apkPath").cloned() {
                    update.insert("apkPath".into(), ap);
                    if let Some(an) = status.get("apkName").cloned() {
                        update.insert("apkName".into(), an);
                    }
                    if let Some(asz) = status.get("apkSize").cloned() {
                        update.insert("apkSize".into(), asz);
                    }
                    should_update = true;
                }
            }
            if should_update {
                state
                    .workspace_service
                    .update_project_competitor(pp, &Value::Object(update));
            }
        }
    }

    status
}
