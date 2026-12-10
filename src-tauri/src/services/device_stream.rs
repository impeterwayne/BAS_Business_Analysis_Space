use bytes::{Buf, Bytes, BytesMut};
use rand::Rng;
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, RwLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
use tokio::sync::{broadcast, Mutex};
use tokio_util::sync::CancellationToken;

use crate::platform::{
    canonicalize_clean, configure_hidden_tokio, local_data_dir, simplify_windows_path, IS_WIN,
};
use crate::services::device::DeviceService;

const CONTROL_MSG_TYPE_INJECT_KEYCODE: u8 = 0;
const CONTROL_MSG_TYPE_INJECT_TEXT: u8 = 1;
const CONTROL_MSG_TYPE_INJECT_TOUCH_EVENT: u8 = 2;
const CONTROL_MSG_TYPE_INJECT_SCROLL_EVENT: u8 = 3;
const CONTROL_MSG_TYPE_EXPAND_NOTIFICATION_PANEL: u8 = 5;
const CONTROL_MSG_TYPE_EXPAND_SETTINGS_PANEL: u8 = 6;
const CONTROL_MSG_TYPE_COLLAPSE_PANELS: u8 = 7;
const CONTROL_MSG_TYPE_ROTATE_DEVICE: u8 = 11;
const POINTER_ID_MOUSE: u64 = 0xFFFF_FFFF_FFFF_FFFF;
const VENDORED_SCRCPY_SERVER_VERSION: &str = "4.1";
const BOUNDARY: &str = "scrcpy_frame";

static RE_SCRCPY_VER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"scrcpy\s+(\d+\.\d+(?:\.\d+)?)").unwrap());

fn float_to_u16fp(f: f64) -> u16 {
    let clamped = f.clamp(0.0, 1.0);
    (clamped * 65536.0).round().min(0xFFFF as f64) as u16
}

fn float_to_i16fp(f: f64) -> i16 {
    let clamped = f.clamp(-1.0, 1.0);
    let v = (clamped * 32768.0).round();
    v.clamp(-32768.0, 32767.0) as i16
}

fn serialize_inject_keycode(action: u8, keycode: i32, repeat: i32, meta_state: i32) -> Vec<u8> {
    let mut buf = Vec::with_capacity(14);
    buf.push(CONTROL_MSG_TYPE_INJECT_KEYCODE);
    buf.push(action);
    buf.extend_from_slice(&keycode.to_be_bytes());
    buf.extend_from_slice(&repeat.to_be_bytes());
    buf.extend_from_slice(&meta_state.to_be_bytes());
    buf
}

fn serialize_inject_text(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut buf = Vec::with_capacity(5 + bytes.len());
    buf.push(CONTROL_MSG_TYPE_INJECT_TEXT);
    buf.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    buf.extend_from_slice(bytes);
    buf
}

fn serialize_inject_scroll(
    x: i32,
    y: i32,
    screen_w: u16,
    screen_h: u16,
    h_scroll: f64,
    v_scroll: f64,
    buttons: u32,
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(21);
    buf.push(CONTROL_MSG_TYPE_INJECT_SCROLL_EVENT);
    buf.extend_from_slice(&x.to_be_bytes());
    buf.extend_from_slice(&y.to_be_bytes());
    buf.extend_from_slice(&screen_w.to_be_bytes());
    buf.extend_from_slice(&screen_h.to_be_bytes());
    buf.extend_from_slice(&float_to_i16fp((h_scroll / 16.0).clamp(-1.0, 1.0)).to_be_bytes());
    buf.extend_from_slice(&float_to_i16fp((v_scroll / 16.0).clamp(-1.0, 1.0)).to_be_bytes());
    buf.extend_from_slice(&buttons.to_be_bytes());
    buf
}

#[allow(clippy::too_many_arguments)]
fn serialize_inject_touch(
    action: u8,
    pointer_id: u64,
    x: i32,
    y: i32,
    screen_w: u16,
    screen_h: u16,
    pressure: f64,
    action_button: u32,
    buttons: u32,
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(32);
    buf.push(CONTROL_MSG_TYPE_INJECT_TOUCH_EVENT);
    buf.push(action);
    buf.extend_from_slice(&pointer_id.to_be_bytes());
    buf.extend_from_slice(&x.to_be_bytes());
    buf.extend_from_slice(&y.to_be_bytes());
    buf.extend_from_slice(&screen_w.to_be_bytes());
    buf.extend_from_slice(&screen_h.to_be_bytes());
    buf.extend_from_slice(&float_to_u16fp(pressure).to_be_bytes());
    buf.extend_from_slice(&action_button.to_be_bytes());
    buf.extend_from_slice(&buttons.to_be_bytes());
    buf
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamStartOptions {
    pub serial: Option<String>,
    pub max_size: Option<u32>,
    pub max_fps: Option<u32>,
    pub quality: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TouchEventOptions {
    pub serial: Option<String>,
    #[serde(rename = "type")]
    pub event_type: String,
    pub x: f64,
    pub y: f64,
    pub end_x: Option<f64>,
    pub end_y: Option<f64>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollEventOptions {
    pub serial: Option<String>,
    pub x: f64,
    pub y: f64,
    pub h_scroll: f64,
    pub v_scroll: f64,
}

struct ActiveSession {
    serial: String,
    scrcpy_port: u16,
    stream_url: String,
    width: u32,
    height: u32,
    device_name: String,
    control_writer: Arc<Mutex<tokio::net::tcp::OwnedWriteHalf>>,
    cancel: CancellationToken,
}

pub struct DeviceStreamService {
    device_service: Arc<DeviceService>,
    sessions: Arc<RwLock<HashMap<String, Arc<ActiveSession>>>>,
    server_versions: RwLock<HashMap<String, String>>,
}

impl DeviceStreamService {
    pub fn new(device_service: Arc<DeviceService>) -> Self {
        Self {
            device_service,
            sessions: Arc::new(RwLock::new(HashMap::new())),
            server_versions: RwLock::new(HashMap::new()),
        }
    }

    fn find_scrcpy_server(&self) -> Option<PathBuf> {
        if let Some(bundled) = self.device_service.app_paths().bundled_scrcpy_server() {
            return Some(bundled);
        }
        if let Ok(env_p) = std::env::var("SCRCPY_SERVER_PATH") {
            let p = PathBuf::from(env_p);
            if p.exists() {
                return Some(p);
            }
        }
        if let Some(scrcpy_exe) = self.device_service.get_scrcpy_executable() {
            let exe_p = Path::new(&scrcpy_exe);
            if exe_p.exists() {
                if let Some(dir) = exe_p.parent() {
                    for name in ["scrcpy-server", "scrcpy-server.jar"] {
                        let p = dir.join(name);
                        if p.exists() {
                            return Some(p);
                        }
                    }
                    let real_dir = fs::canonicalize(exe_p)
                        .ok()
                        .map(simplify_windows_path)
                        .and_then(|r| r.parent().map(Path::to_path_buf));
                    for base in std::iter::once(dir.to_path_buf()).chain(real_dir) {
                        let p = base.join("..").join("share").join("scrcpy").join("scrcpy-server");
                        if p.exists() {
                            return Some(canonicalize_clean(&p));
                        }
                    }
                }
            }
        }

        let cwd = std::env::current_dir().unwrap_or_default();
        let candidates = [
            cwd.join("vendor/scrcpy/scrcpy-server"),
            PathBuf::from("/opt/homebrew/share/scrcpy/scrcpy-server"),
            PathBuf::from("/usr/local/share/scrcpy/scrcpy-server"),
            PathBuf::from("/usr/share/scrcpy/scrcpy-server"),
        ];
        candidates.into_iter().find(|p| p.exists())
    }

    async fn scrcpy_server_version(&self, server_path: &Path) -> String {
        let key = server_path.to_string_lossy().into_owned();
        if let Some(v) = self.server_versions.read().unwrap().get(&key).cloned() {
            return v;
        }
        let mut version = VENDORED_SCRCPY_SERVER_VERSION.to_string();
        if key.replace('\\', "/").contains("/share/scrcpy/") {
            if let Some(bin) = server_path
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.parent())
                .map(|p| p.join("bin").join("scrcpy"))
            {
                let mut cmd = Command::new(bin);
                cmd.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
                configure_hidden_tokio(&mut cmd);
                if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(3), cmd.output()).await {
                    let s = String::from_utf8_lossy(&out.stdout);
                    if let Some(cap) = RE_SCRCPY_VER.captures(&s) {
                        version = cap[1].to_string();
                    }
                }
            }
        }
        self.server_versions.write().unwrap().insert(key, version.clone());
        version
    }

    fn find_ffmpeg(&self) -> String {
        if let Ok(env_p) = std::env::var("FFMPEG_PATH") {
            if Path::new(&env_p).exists() {
                return env_p;
            }
        }
        let candidates: Vec<PathBuf> = if IS_WIN {
            vec![
                local_data_dir().join("Microsoft").join("WinGet").join("Links").join("ffmpeg.exe"),
                PathBuf::from("C:\\Program Files\\ffmpeg\\bin\\ffmpeg.exe"),
                PathBuf::from("C:\\ffmpeg\\bin\\ffmpeg.exe"),
            ]
        } else {
            vec![
                PathBuf::from("/opt/homebrew/bin/ffmpeg"),
                PathBuf::from("/usr/local/bin/ffmpeg"),
                PathBuf::from("/usr/bin/ffmpeg"),
                PathBuf::from("/snap/bin/ffmpeg"),
            ]
        };
        for p in candidates {
            if p.exists() {
                return p.to_string_lossy().into_owned();
            }
        }
        "ffmpeg".to_string()
    }

    pub fn get_stream_info(&self, serial: Option<&str>) -> Value {
        let target = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.device_service.get_active_serial());
        let Some(target) = target else {
            return Value::Null;
        };
        let guard = self.sessions.read().unwrap();
        let Some(session) = guard.get(&target) else {
            return Value::Null;
        };
        json!({
            "isStreaming": true,
            "serial": session.serial,
            "streamUrl": session.stream_url,
            "width": session.width,
            "height": session.height,
            "deviceName": session.device_name,
        })
    }

    pub async fn start_stream(&self, options: StreamStartOptions) -> Value {
        let target = options
            .serial
            .filter(|s| !s.is_empty())
            .or_else(|| self.device_service.get_active_serial());
        let Some(serial) = target else {
            return json!({ "success": false, "error": "No active device selected" });
        };

        if let Some(existing) = self.sessions.read().unwrap().get(&serial).cloned() {
            return json!({
                "success": true,
                "streamUrl": existing.stream_url,
                "width": existing.width,
                "height": existing.height,
                "deviceName": existing.device_name,
            });
        }

        let Some(server_jar) = self.find_scrcpy_server() else {
            return json!({
                "success": false,
                "error": "scrcpy-server not found. Please ensure scrcpy is installed or configure its path."
            });
        };

        let adb = self.device_service.get_adb_path();
        let ffmpeg_path = self.find_ffmpeg();
        let server_version = self.scrcpy_server_version(&server_jar).await;

        let scrcpy_port = match get_free_port().await {
            Ok(p) => p,
            Err(e) => return json!({ "success": false, "error": e }),
        };
        let http_listener = match TcpListener::bind("127.0.0.1:0").await {
            Ok(l) => l,
            Err(e) => return json!({ "success": false, "error": e.to_string() }),
        };
        let http_port = http_listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let scid: u32 = rand::rng().random_range(1..=0x7FFF_FFFF);
        let socket_name = format!("scrcpy_{scid:08x}");
        let max_size = options.max_size.unwrap_or(0);
        let max_fps = options.max_fps.unwrap_or(60);
        let quality = options.quality.unwrap_or(3);

        // 1. Push scrcpy-server
        let push_ok = run_adb_simple(
            &adb,
            &[
                "-s",
                &serial,
                "push",
                &server_jar.to_string_lossy(),
                "/data/local/tmp/scrcpy-server.jar",
            ],
            Duration::from_secs(15),
        )
        .await;
        if let Err(e) = push_ok {
            return json!({ "success": false, "error": format!("Failed to push scrcpy-server to device: {e}") });
        }

        // 2. Setup ADB forward tunnel
        let _ = run_adb_simple(&adb, &["-s", &serial, "forward", "--remove", &format!("tcp:{scrcpy_port}")], Duration::from_secs(5)).await;
        if let Err(e) = run_adb_simple(
            &adb,
            &["-s", &serial, "forward", &format!("tcp:{scrcpy_port}"), &format!("localabstract:{socket_name}")],
            Duration::from_secs(5),
        )
        .await
        {
            return json!({ "success": false, "error": format!("Failed to setup ADB port forwarding: {e}") });
        }

        // 3. Start scrcpy-server on device
        let mut server_args = vec![
            "-s".to_string(),
            serial.clone(),
            "shell".to_string(),
            "CLASSPATH=/data/local/tmp/scrcpy-server.jar".to_string(),
            "app_process".to_string(),
            "/".to_string(),
            "com.genymobile.scrcpy.Server".to_string(),
            server_version,
            format!("scid={scid:08x}"),
            "log_level=info".to_string(),
        ];
        if max_size > 0 {
            server_args.push(format!("max_size={max_size}"));
        }
        if max_fps > 0 {
            server_args.push(format!("max_fps={max_fps}"));
        }
        server_args.push("tunnel_forward=true".to_string());
        server_args.push("audio=false".to_string());

        let mut server_cmd = Command::new(&adb);
        server_cmd
            .args(&server_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        configure_hidden_tokio(&mut server_cmd);
        let mut server_proc = match server_cmd.spawn() {
            Ok(p) => p,
            Err(e) => {
                let _ = run_adb_simple(&adb, &["-s", &serial, "forward", "--remove", &format!("tcp:{scrcpy_port}")], Duration::from_secs(3)).await;
                return json!({ "success": false, "error": e.to_string() });
            }
        };

        // 4. Connect video socket and verify dummy byte
        let (mut video_stream, mut video_buf) = match connect_and_verify_socket(scrcpy_port, Duration::from_secs(6)).await {
            Ok(pair) => pair,
            Err(e) => {
                let _ = server_proc.kill().await;
                let _ = run_adb_simple(&adb, &["-s", &serial, "forward", "--remove", &format!("tcp:{scrcpy_port}")], Duration::from_secs(3)).await;
                return json!({ "success": false, "error": e });
            }
        };

        // 5. Connect control socket
        let control_stream = match connect_control_socket(scrcpy_port, Duration::from_secs(4)).await {
            Ok(s) => s,
            Err(e) => {
                let _ = server_proc.kill().await;
                let _ = run_adb_simple(&adb, &["-s", &serial, "forward", "--remove", &format!("tcp:{scrcpy_port}")], Duration::from_secs(3)).await;
                return json!({ "success": false, "error": e });
            }
        };

        // 6. Read device metadata
        let (width, height, device_name) = match read_device_metadata(&mut video_stream, &mut video_buf, Duration::from_secs(6)).await {
            Ok(m) => m,
            Err(e) => {
                let _ = server_proc.kill().await;
                let _ = run_adb_simple(&adb, &["-s", &serial, "forward", "--remove", &format!("tcp:{scrcpy_port}")], Duration::from_secs(3)).await;
                return json!({ "success": false, "error": e });
            }
        };

        // 7. Spawn ffmpeg for H.264 -> MJPEG
        let mut ff_cmd = Command::new(&ffmpeg_path);
        ff_cmd
            .args([
                "-probesize", "1024",
                "-flags", "low_delay",
                "-threads", "2",
                "-f", "h264",
                "-i", "pipe:0",
                "-f", "image2pipe",
                "-vcodec", "mjpeg",
                "-q:v", &quality.to_string(),
                "-flush_packets", "1",
                "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        configure_hidden_tokio(&mut ff_cmd);
        let mut ffmpeg_proc = match ff_cmd.spawn() {
            Ok(p) => p,
            Err(e) => {
                let _ = server_proc.kill().await;
                let _ = run_adb_simple(&adb, &["-s", &serial, "forward", "--remove", &format!("tcp:{scrcpy_port}")], Duration::from_secs(3)).await;
                return json!({ "success": false, "error": format!("Failed to spawn ffmpeg ({ffmpeg_path}): {e}") });
            }
        };

        let mut ffmpeg_stdin = ffmpeg_proc.stdin.take().unwrap();
        let mut ffmpeg_stdout = ffmpeg_proc.stdout.take().unwrap();
        let (_ctrl_read, ctrl_write) = control_stream.into_split();
        let control_writer = Arc::new(Mutex::new(ctrl_write));

        let cancel = CancellationToken::new();
        let (frame_tx, _) = broadcast::channel::<Bytes>(8);
        let latest_frame: Arc<RwLock<Option<Bytes>>> = Arc::new(RwLock::new(None));

        let stream_url = format!("http://127.0.0.1:{http_port}/stream");
        let session = Arc::new(ActiveSession {
            serial: serial.clone(),
            scrcpy_port,
            stream_url: stream_url.clone(),
            width,
            height,
            device_name: device_name.clone(),
            control_writer,
            cancel: cancel.clone(),
        });
        self.sessions.write().unwrap().insert(serial.clone(), session);

        // Task A: HTTP MJPEG server
        {
            let cancel_http = cancel.clone();
            let tx_http = frame_tx.clone();
            let latest_http = latest_frame.clone();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = cancel_http.cancelled() => break,
                        accept_res = http_listener.accept() => {
                            let Ok((mut socket, _)) = accept_res else { break; };
                            let mut rx = tx_http.subscribe();
                            let latest_clone = latest_http.clone();
                            let cancel_client = cancel_http.clone();
                            tokio::spawn(async move {
                                let mut req_buf = [0u8; 1024];
                                let _ = tokio::time::timeout(Duration::from_secs(2), socket.read(&mut req_buf)).await;
                                let headers = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary={BOUNDARY}\r\nCache-Control: no-cache, no-store, must-revalidate\r\nPragma: no-cache\r\nConnection: keep-alive\r\nAccess-Control-Allow-Origin: *\r\n\r\n"
                                );
                                if socket.write_all(headers.as_bytes()).await.is_err() {
                                    return;
                                }
                                let initial_frame = latest_clone.read().unwrap().clone();
                                if let Some(initial) = initial_frame {
                                    let _ = write_mjpeg_part(&mut socket, &initial).await;
                                }
                                loop {
                                    tokio::select! {
                                        _ = cancel_client.cancelled() => break,
                                        msg = rx.recv() => {
                                            match msg {
                                                Ok(frame) => {
                                                    if write_mjpeg_part(&mut socket, &frame).await.is_err() {
                                                        break;
                                                    }
                                                }
                                                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                                                Err(broadcast::error::RecvError::Closed) => break,
                                            }
                                        }
                                    }
                                }
                            });
                        }
                    }
                }
            });
        }

        // Task B: Read MJPEG frames from ffmpeg stdout and broadcast
        {
            let cancel_ff = cancel.clone();
            let tx_ff = frame_tx.clone();
            let latest_ff = latest_frame.clone();
            tokio::spawn(async move {
                let mut jpeg_buf = BytesMut::with_capacity(256 * 1024);
                let mut tmp = [0u8; 32768];
                const MAX_JPEG_BUF: usize = 10 * 1024 * 1024;

                loop {
                    tokio::select! {
                        _ = cancel_ff.cancelled() => break,
                        read_res = ffmpeg_stdout.read(&mut tmp) => {
                            let Ok(n) = read_res else { break; };
                            if n == 0 { break; }
                            jpeg_buf.extend_from_slice(&tmp[..n]);
                            if jpeg_buf.len() > MAX_JPEG_BUF {
                                jpeg_buf.clear();
                                continue;
                            }
                            while jpeg_buf.len() >= 4 {
                                let Some(soi) = find_marker(&jpeg_buf, 0xFF, 0xD8, 0) else {
                                    let keep = jpeg_buf.len().saturating_sub(1);
                                    jpeg_buf.advance(keep);
                                    break;
                                };
                                if soi > 0 {
                                    jpeg_buf.advance(soi);
                                }
                                let Some(eoi) = find_marker(&jpeg_buf, 0xFF, 0xD9, 2) else {
                                    break;
                                };
                                let frame = jpeg_buf.split_to(eoi + 2).freeze();
                                *latest_ff.write().unwrap() = Some(frame.clone());
                                let _ = tx_ff.send(frame);
                            }
                        }
                    }
                }
            });
        }

        // Task C: Read scrcpy H.264 packets -> ffmpeg stdin & cleanup on exit
        {
            let cancel_vid = cancel.clone();
            let sessions_ref = self.sessions.clone();
            let serial_clone = serial.clone();
            let adb_clone = adb.clone();
            tokio::spawn(async move {
                let mut tmp = [0u8; 65536];
                // Flush any overflow packets already in video_buf
                loop {
                    while video_buf.len() >= 12 {
                        let pkt_size = u32::from_be_bytes([
                            video_buf[8],
                            video_buf[9],
                            video_buf[10],
                            video_buf[11],
                        ]) as usize;
                        let total = 12 + pkt_size;
                        if video_buf.len() < total {
                            break;
                        }
                        video_buf.advance(12);
                        let pkt = video_buf.split_to(pkt_size);
                        if ffmpeg_stdin.write_all(&pkt).await.is_err() {
                            cancel_vid.cancel();
                            break;
                        }
                    }
                    if cancel_vid.is_cancelled() {
                        break;
                    }
                    tokio::select! {
                        _ = cancel_vid.cancelled() => break,
                        read_res = video_stream.read(&mut tmp) => {
                            let Ok(n) = read_res else { break; };
                            if n == 0 { break; }
                            video_buf.extend_from_slice(&tmp[..n]);
                        }
                    }
                }

                cancel_vid.cancel();
                let _ = ffmpeg_proc.kill().await;
                let _ = server_proc.kill().await;
                let _ = run_adb_simple(
                    &adb_clone,
                    &["-s", &serial_clone, "forward", "--remove", &format!("tcp:{scrcpy_port}")],
                    Duration::from_secs(3),
                )
                .await;
                sessions_ref.write().unwrap().remove(&serial_clone);
            });
        }

        json!({
            "success": true,
            "streamUrl": stream_url,
            "width": width,
            "height": height,
            "deviceName": device_name,
        })
    }

    pub async fn stop_stream(&self, serial: Option<&str>) -> Value {
        let target = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.device_service.get_active_serial());
        let Some(target) = target else {
            return json!({ "success": true });
        };
        let removed = self.sessions.write().unwrap().remove(&target);
        if let Some(session) = removed {
            session.cancel.cancel();
            let adb = self.device_service.get_adb_path();
            let _ = run_adb_simple(
                &adb,
                &["-s", &session.serial, "forward", "--remove", &format!("tcp:{}", session.scrcpy_port)],
                Duration::from_secs(3),
            )
            .await;
        }
        json!({ "success": true })
    }

    pub fn stop_all_streams(&self) {
        let drained: Vec<Arc<ActiveSession>> = {
            let mut g = self.sessions.write().unwrap();
            g.drain().map(|(_, v)| v).collect()
        };
        for session in drained {
            session.cancel.cancel();
        }
    }

    async fn write_control(&self, session: &ActiveSession, data: &[u8]) -> Result<(), String> {
        let mut writer = session.control_writer.lock().await;
        writer.write_all(data).await.map_err(|e| e.to_string())
    }

    pub async fn inject_touch(&self, options: TouchEventOptions) -> Value {
        let target = options
            .serial
            .filter(|s| !s.is_empty())
            .or_else(|| self.device_service.get_active_serial());
        let Some(serial) = target else {
            return json!({ "success": false, "error": "No active device target" });
        };

        let session = self.sessions.read().unwrap().get(&serial).cloned();
        let x = options.x.round() as i32;
        let y = options.y.round() as i32;
        let duration_ms = options.duration_ms.unwrap_or(250);

        if let Some(session) = session {
            let dev_w = (session.width.max(1)) as u16;
            let dev_h = (session.height.max(1)) as u16;

            match options.event_type.as_str() {
                "tap" => {
                    let down = serialize_inject_touch(0, POINTER_ID_MOUSE, x, y, dev_w, dev_h, 1.0, 0, 0);
                    let up = serialize_inject_touch(1, POINTER_ID_MOUSE, x, y, dev_w, dev_h, 0.0, 0, 0);
                    if self.write_control(&session, &down).await.is_ok() {
                        let sess_clone = session.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_millis(40)).await;
                            let mut w = sess_clone.control_writer.lock().await;
                            let _ = w.write_all(&up).await;
                        });
                        return json!({ "success": true });
                    }
                }
                "swipe" => {
                    if let (Some(ex), Some(ey)) = (options.end_x, options.end_y) {
                        let end_x = ex.round() as i32;
                        let end_y = ey.round() as i32;
                        let steps = 10u64;
                        let step_ms = (duration_ms / steps).max(10);
                        let down = serialize_inject_touch(0, POINTER_ID_MOUSE, x, y, dev_w, dev_h, 1.0, 0, 0);
                        if self.write_control(&session, &down).await.is_ok() {
                            let sess_clone = session.clone();
                            tokio::spawn(async move {
                                for i in 1..=steps {
                                    tokio::time::sleep(Duration::from_millis(step_ms)).await;
                                    let cx = x + (((end_x - x) as f64 * i as f64) / steps as f64).round() as i32;
                                    let cy = y + (((end_y - y) as f64 * i as f64) / steps as f64).round() as i32;
                                    let mv = serialize_inject_touch(2, POINTER_ID_MOUSE, cx, cy, dev_w, dev_h, 1.0, 0, 0);
                                    let mut w = sess_clone.control_writer.lock().await;
                                    if w.write_all(&mv).await.is_err() {
                                        return;
                                    }
                                }
                                tokio::time::sleep(Duration::from_millis(step_ms)).await;
                                let up = serialize_inject_touch(1, POINTER_ID_MOUSE, end_x, end_y, dev_w, dev_h, 0.0, 0, 0);
                                let mut w = sess_clone.control_writer.lock().await;
                                let _ = w.write_all(&up).await;
                            });
                            return json!({ "success": true });
                        }
                    }
                }
                "down" => {
                    let pkt = serialize_inject_touch(0, POINTER_ID_MOUSE, x, y, dev_w, dev_h, 1.0, 0, 0);
                    if self.write_control(&session, &pkt).await.is_ok() {
                        return json!({ "success": true });
                    }
                }
                "move" => {
                    let pkt = serialize_inject_touch(2, POINTER_ID_MOUSE, x, y, dev_w, dev_h, 1.0, 0, 0);
                    if self.write_control(&session, &pkt).await.is_ok() {
                        return json!({ "success": true });
                    }
                }
                "up" => {
                    let pkt = serialize_inject_touch(1, POINTER_ID_MOUSE, x, y, dev_w, dev_h, 0.0, 0, 0);
                    if self.write_control(&session, &pkt).await.is_ok() {
                        return json!({ "success": true });
                    }
                }
                _ => {}
            }
        }

        // ADB input fallback
        let adb = self.device_service.get_adb_path();
        let res = if options.event_type == "swipe" {
            if let (Some(ex), Some(ey)) = (options.end_x, options.end_y) {
                run_adb_simple(
                    &adb,
                    &[
                        "-s",
                        &serial,
                        "shell",
                        "input",
                        "swipe",
                        &x.to_string(),
                        &y.to_string(),
                        &(ex.round() as i32).to_string(),
                        &(ey.round() as i32).to_string(),
                        &duration_ms.to_string(),
                    ],
                    Duration::from_secs(4),
                )
                .await
            } else {
                run_adb_simple(
                    &adb,
                    &["-s", &serial, "shell", "input", "tap", &x.to_string(), &y.to_string()],
                    Duration::from_secs(4),
                )
                .await
            }
        } else {
            run_adb_simple(
                &adb,
                &["-s", &serial, "shell", "input", "tap", &x.to_string(), &y.to_string()],
                Duration::from_secs(4),
            )
            .await
        };

        match res {
            Ok(()) => json!({ "success": true }),
            Err(e) => json!({ "success": false, "error": e }),
        }
    }

    pub async fn inject_key(&self, serial: Option<&str>, keycode: i32) -> Value {
        let target = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.device_service.get_active_serial());
        let Some(target) = target else {
            return json!({ "success": false, "error": "No active device target" });
        };

        let session = self.sessions.read().unwrap().get(&target).cloned();
        if let Some(session) = session {
            let down = serialize_inject_keycode(0, keycode, 0, 0);
            let up = serialize_inject_keycode(1, keycode, 0, 0);
            if self.write_control(&session, &down).await.is_ok() {
                let sess_clone = session.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    let mut w = sess_clone.control_writer.lock().await;
                    let _ = w.write_all(&up).await;
                });
                return json!({ "success": true });
            }
        }

        self.device_service.send_key(Some(&target), &keycode.to_string()).await
    }

    pub async fn inject_text(&self, serial: Option<&str>, text: &str) -> Value {
        let target = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.device_service.get_active_serial());
        let Some(target) = target else {
            return json!({ "success": false, "error": "No active device target" });
        };

        let session = self.sessions.read().unwrap().get(&target).cloned();
        if let Some(session) = session {
            let mut all_ok = true;
            let chars: Vec<char> = text.chars().collect();
            for chunk in chars.chunks(250) {
                let s: String = chunk.iter().collect();
                if self.write_control(&session, &serialize_inject_text(&s)).await.is_err() {
                    all_ok = false;
                    break;
                }
            }
            if all_ok {
                return json!({ "success": true });
            }
        }

        let adb = self.device_service.get_adb_path();
        let mut escaped = String::with_capacity(text.len() * 2);
        for c in text.chars() {
            if matches!(c, '\\' | '\'' | '"' | '`' | '$' | '*' | '?' | '~' | '&' | '|' | '(' | ')' | '<' | '>' | ';' | '#') || c.is_whitespace() {
                escaped.push('\\');
            }
            escaped.push(c);
        }
        match run_adb_simple(&adb, &["-s", &target, "shell", "input", "text", &escaped], Duration::from_secs(5)).await {
            Ok(()) => json!({ "success": true }),
            Err(e) => json!({ "success": false, "error": e }),
        }
    }

    pub async fn inject_scroll(&self, options: ScrollEventOptions) -> Value {
        let target = options
            .serial
            .filter(|s| !s.is_empty())
            .or_else(|| self.device_service.get_active_serial());
        let Some(target) = target else {
            return json!({ "success": false, "error": "No active device target" });
        };

        let session = self.sessions.read().unwrap().get(&target).cloned();
        if let Some(session) = session {
            let dev_w = (session.width.max(1)) as u16;
            let dev_h = (session.height.max(1)) as u16;
            let pkt = serialize_inject_scroll(
                options.x.round() as i32,
                options.y.round() as i32,
                dev_w,
                dev_h,
                options.h_scroll,
                options.v_scroll,
                0,
            );
            if self.write_control(&session, &pkt).await.is_ok() {
                return json!({ "success": true });
            }
        }

        let dy = if options.v_scroll > 0.0 { -220.0 } else { 220.0 };
        self.inject_touch(TouchEventOptions {
            serial: Some(target),
            event_type: "swipe".into(),
            x: options.x,
            y: options.y,
            end_x: Some(options.x),
            end_y: Some((options.y + dy).max(0.0)),
            duration_ms: Some(120),
        })
        .await
    }

    pub async fn inject_action(&self, serial: Option<&str>, action: &str) -> Value {
        let target = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.device_service.get_active_serial());
        let Some(target) = target else {
            return json!({ "success": false, "error": "No active device target" });
        };

        let session = self.sessions.read().unwrap().get(&target).cloned();
        if let Some(session) = session {
            let byte = match action {
                "notification" => Some(CONTROL_MSG_TYPE_EXPAND_NOTIFICATION_PANEL),
                "settings" => Some(CONTROL_MSG_TYPE_EXPAND_SETTINGS_PANEL),
                "collapse" => Some(CONTROL_MSG_TYPE_COLLAPSE_PANELS),
                "rotate" => Some(CONTROL_MSG_TYPE_ROTATE_DEVICE),
                _ => None,
            };
            if let Some(b) = byte {
                if self.write_control(&session, &[b]).await.is_ok() {
                    return json!({ "success": true });
                }
            }
        }

        match action {
            "wake" => self.inject_key(Some(&target), 224).await,
            "power" => self.inject_key(Some(&target), 26).await,
            "notification" => {
                let adb = self.device_service.get_adb_path();
                let ok = run_adb_simple(&adb, &["-s", &target, "shell", "cmd", "statusbar", "expand-notifications"], Duration::from_secs(3)).await.is_ok();
                json!({ "success": ok })
            }
            "collapse" => {
                let adb = self.device_service.get_adb_path();
                let ok = run_adb_simple(&adb, &["-s", &target, "shell", "cmd", "statusbar", "collapse"], Duration::from_secs(3)).await.is_ok();
                json!({ "success": ok })
            }
            _ => json!({ "success": false, "error": "Unknown action" }),
        }
    }
}

async fn get_free_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    drop(listener);
    Ok(port)
}

async fn run_adb_simple(adb: &str, args: &[&str], timeout_dur: Duration) -> Result<(), String> {
    let mut cmd = Command::new(adb);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    configure_hidden_tokio(&mut cmd);
    let child = cmd.spawn().map_err(|e| e.to_string())?;
    match tokio::time::timeout(timeout_dur, child.wait_with_output()).await {
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("ADB command timed out".to_string()),
    }
}

async fn connect_and_verify_socket(port: u16, timeout_dur: Duration) -> Result<(TcpStream, BytesMut), String> {
    let deadline = Instant::now() + timeout_dur;
    while Instant::now() < deadline {
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)).await {
            let mut tmp = [0u8; 4096];
            if let Ok(Ok(n)) = tokio::time::timeout(Duration::from_millis(1500), stream.read(&mut tmp)).await {
                if n >= 1 {
                    let mut buf = BytesMut::with_capacity(65536);
                    if n > 1 {
                        buf.extend_from_slice(&tmp[1..n]);
                    }
                    return Ok((stream, buf));
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    Err(format!("Failed to connect to scrcpy server on port {port} within timeout"))
}

async fn connect_control_socket(port: u16, timeout_dur: Duration) -> Result<TcpStream, String> {
    let deadline = Instant::now() + timeout_dur;
    while Instant::now() < deadline {
        if let Ok(stream) = TcpStream::connect(("127.0.0.1", port)).await {
            return Ok(stream);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(format!("Control socket connection timed out on port {port}"))
}

async fn read_device_metadata(
    stream: &mut TcpStream,
    buf: &mut BytesMut,
    timeout_dur: Duration,
) -> Result<(u32, u32, String), String> {
    let deadline = Instant::now() + timeout_dur;
    let mut tmp = [0u8; 1024];
    loop {
        if buf.len() >= 76 {
            let w68 = u32::from_be_bytes([buf[68], buf[69], buf[70], buf[71]]);
            let (meta_size, width, height) = if w68 > 10000 || w68 == 0x8000_0000 {
                if buf.len() < 80 {
                    // need 4 more bytes
                    let rem = deadline.saturating_duration_since(Instant::now());
                    if rem.is_zero() {
                        return Err("Timeout waiting for scrcpy device metadata".into());
                    }
                    let n = tokio::time::timeout(rem, stream.read(&mut tmp))
                        .await
                        .map_err(|_| "Timeout waiting for scrcpy device metadata".to_string())?
                        .map_err(|e| e.to_string())?;
                    if n == 0 {
                        return Err("scrcpy socket closed before metadata".into());
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    continue;
                }
                let w = u32::from_be_bytes([buf[72], buf[73], buf[74], buf[75]]);
                let h = u32::from_be_bytes([buf[76], buf[77], buf[78], buf[79]]);
                (80, w, h)
            } else {
                let h = u32::from_be_bytes([buf[72], buf[73], buf[74], buf[75]]);
                (76, w68, h)
            };

            let name_bytes = &buf[..64];
            let device_name = String::from_utf8_lossy(name_bytes)
                .trim_end_matches('\0')
                .to_string();
            buf.advance(meta_size);
            return Ok((width, height, device_name));
        }

        let rem = deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            return Err("Timeout waiting for scrcpy device metadata".into());
        }
        let n = tokio::time::timeout(rem, stream.read(&mut tmp))
            .await
            .map_err(|_| "Timeout waiting for scrcpy device metadata".to_string())?
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("scrcpy socket closed before metadata".into());
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn find_marker(buf: &[u8], b0: u8, b1: u8, start: usize) -> Option<usize> {
    if buf.len() < start + 2 {
        return None;
    }
    for i in start..buf.len() - 1 {
        if buf[i] == b0 && buf[i + 1] == b1 {
            return Some(i);
        }
    }
    None
}

async fn write_mjpeg_part(socket: &mut TcpStream, frame: &[u8]) -> Result<(), std::io::Error> {
    let header = format!(
        "--{BOUNDARY}\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
        frame.len()
    );
    socket.write_all(header.as_bytes()).await?;
    socket.write_all(frame).await?;
    socket.write_all(b"\r\n").await?;
    Ok(())
}
