use serde_json::{json, Value};
use tauri::State;

use crate::services::device::{CaptureUiOptions, MirrorOptions};
use crate::services::device_stream::{ScrollEventOptions, StreamStartOptions, TouchEventOptions};
use crate::state::AppState;

#[tauri::command]
pub async fn device_list(state: State<'_, AppState>) -> Result<Value, String> {
    let devices = state.device_service.list_devices().await;
    Ok(json!({ "success": true, "devices": devices }))
}

#[tauri::command]
pub fn device_get_active(state: State<'_, AppState>) -> Option<String> {
    state.device_service.get_active_serial()
}

#[tauri::command]
pub fn device_set_active(state: State<'_, AppState>, serial: Option<String>) -> Value {
    state.device_service.set_active_serial(serial);
    json!({ "success": true, "activeSerial": state.device_service.get_active_serial() })
}

#[tauri::command]
pub async fn device_connect_wireless(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let ip = opts.get("ip").and_then(|v| v.as_str()).unwrap_or("");
    let port = opts.get("port").and_then(|v| v.as_u64()).unwrap_or(5555) as u16;
    Ok(state.device_service.connect_wireless(ip, port).await)
}

#[tauri::command]
pub async fn device_disconnect_wireless(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str()).unwrap_or("");
    Ok(state.device_service.disconnect_wireless(serial).await)
}

#[tauri::command]
pub async fn device_enable_tcpip(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str()).unwrap_or("");
    let port = opts.get("port").and_then(|v| v.as_u64()).unwrap_or(5555) as u16;
    Ok(state.device_service.enable_tcpip(serial, port).await)
}

#[tauri::command]
pub async fn device_reboot(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str()).unwrap_or("");
    let mode = opts.get("mode").and_then(|v| v.as_str());
    Ok(state.device_service.reboot_device(serial, mode).await)
}

#[tauri::command]
pub async fn device_restart_server(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(state.device_service.restart_adb_server().await)
}

#[tauri::command]
pub async fn device_mirror(state: State<'_, AppState>, options: Option<Value>) -> Result<Value, String> {
    let parsed: MirrorOptions = options
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    Ok(state.device_service.launch_mirror(parsed).await)
}

#[tauri::command]
pub async fn device_capture_ui(state: State<'_, AppState>, options: Value) -> Result<Value, String> {
    let parsed: CaptureUiOptions = serde_json::from_value(options).unwrap_or_default();
    Ok(state.device_service.capture_ui(parsed).await)
}

#[tauri::command]
pub async fn device_install_apk(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str());
    let apk_path = opts.get("apkPath").and_then(|v| v.as_str()).unwrap_or("");
    Ok(state.device_service.install_apk(serial, apk_path).await)
}

#[tauri::command]
pub async fn device_launch_app(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str());
    let package_name = opts.get("packageName").and_then(|v| v.as_str());
    let apk_path = opts.get("apkPath").and_then(|v| v.as_str());
    Ok(state.device_service.launch_app(serial, package_name, apk_path).await)
}

#[tauri::command]
pub async fn device_send_key(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str());
    let keycode = match opts.get("keycode") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    Ok(state.device_service.send_key(serial, &keycode).await)
}

#[tauri::command]
pub async fn device_setup_mobilerun(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str());
    Ok(state.device_service.setup_mobilerun_portal(serial).await)
}

#[tauri::command]
pub async fn device_stream_start(state: State<'_, AppState>, opts: Option<Value>) -> Result<Value, String> {
    let parsed: StreamStartOptions = opts
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    Ok(state.device_stream_service.start_stream(parsed).await)
}

#[tauri::command]
pub async fn device_stream_stop(state: State<'_, AppState>, opts: Option<Value>) -> Result<Value, String> {
    let serial = opts.as_ref().and_then(|v| v.get("serial")).and_then(|v| v.as_str());
    Ok(state.device_stream_service.stop_stream(serial).await)
}

#[tauri::command]
pub fn device_stream_status(state: State<'_, AppState>, opts: Option<Value>) -> Value {
    let serial = opts.as_ref().and_then(|v| v.get("serial")).and_then(|v| v.as_str());
    state.device_stream_service.get_stream_info(serial)
}

#[tauri::command]
pub async fn device_stream_touch(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    Ok(match serde_json::from_value::<TouchEventOptions>(opts) {
        Ok(parsed) => state.device_stream_service.inject_touch(parsed).await,
        Err(e) => json!({ "success": false, "error": e.to_string() }),
    })
}

#[tauri::command]
pub async fn device_stream_key(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str());
    let keycode = opts.get("keycode").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    Ok(state.device_stream_service.inject_key(serial, keycode).await)
}

#[tauri::command]
pub async fn device_stream_text(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str());
    let text = opts.get("text").and_then(|v| v.as_str()).unwrap_or("");
    Ok(state.device_stream_service.inject_text(serial, text).await)
}

#[tauri::command]
pub async fn device_stream_scroll(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    Ok(match serde_json::from_value::<ScrollEventOptions>(opts) {
        Ok(parsed) => state.device_stream_service.inject_scroll(parsed).await,
        Err(e) => json!({ "success": false, "error": e.to_string() }),
    })
}

#[tauri::command]
pub async fn device_stream_action(state: State<'_, AppState>, opts: Value) -> Result<Value, String> {
    let serial = opts.get("serial").and_then(|v| v.as_str());
    let action = opts.get("action").and_then(|v| v.as_str()).unwrap_or("");
    Ok(state.device_stream_service.inject_action(serial, action).await)
}
