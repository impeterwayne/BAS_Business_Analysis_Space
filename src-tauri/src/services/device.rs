use chrono::Local;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, RwLock};
use std::time::Duration;
use tokio::process::Command;

use crate::domain::device::{
    is_package_installed_in_output, parse_aapt_badging, parse_adb_devices_output,
    parse_device_enrichment, parse_resolve_activity_output,
};
use crate::platform::{
    android_sdk_dirs, configure_hidden_tokio, exe_name, find_on_path, local_data_dir,
    safe_remove_path, spawn_detached, unix_bin_dirs, LaunchSpec, IS_WIN,
};
use crate::runtimes::AppPaths;
use crate::services::workspace_service::WorkspaceService;

static RE_OBB_PKG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:main|patch)\.\d+\.([a-zA-Z0-9_.]+)\.obb$").unwrap());
static RE_PREFIX_CLEAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-zA-Z0-9_-]").unwrap());
static RE_ABI_ARM64: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)arm64[-_]v8a|arm64|aarch64").unwrap());
static RE_ABI_ARMV7: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)armeabi[-_]v7a|armeabi|armv7").unwrap());
static RE_ABI_X64: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)x86_64|x64").unwrap());
static RE_ABI_X86: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[^a-zA-Z0-9])x86(?:[^a-zA-Z0-9]|$)").unwrap());

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub serial: String,
    pub state: String,
    pub model: String,
    pub manufacturer: String,
    pub product: String,
    pub market_name: String,
    pub android_version: String,
    pub sdk_version: String,
    pub screen_resolution: String,
    pub screen_density: String,
    pub battery_level: Option<i64>,
    pub battery_status: String,
    pub is_charging: bool,
    pub ip_address: Option<String>,
    pub connection_type: String,
    pub transport_id: String,
    pub mobilerun_portal_installed: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorOptions {
    pub serial: Option<String>,
    pub stay_awake: Option<bool>,
    pub turn_screen_off: Option<bool>,
    pub always_on_top: Option<bool>,
    pub max_size: Option<u32>,
    pub max_fps: Option<u32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureUiOptions {
    pub serial: Option<String>,
    pub project_path: Option<String>,
    pub prefix: Option<String>,
    pub mode: Option<String>,
}

pub struct DeviceService {
    paths: Arc<AppPaths>,
    workspace_service: Arc<WorkspaceService>,
    active_serial: RwLock<Option<String>>,
    cached_adb: RwLock<Option<String>>,
    cached_scrcpy: RwLock<Option<String>>,
    cached_aapt: RwLock<Option<String>>,
}

async fn run_cmd_output(
    program: &str,
    args: &[String],
    timeout_dur: Duration,
    extra_env: Option<&HashMap<String, String>>,
) -> Result<(bool, Vec<u8>, Vec<u8>), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(env) = extra_env {
        cmd.envs(env);
    }
    configure_hidden_tokio(&mut cmd);

    let child = cmd.spawn().map_err(|e| e.to_string())?;
    match tokio::time::timeout(timeout_dur, child.wait_with_output()).await {
        Ok(Ok(out)) => Ok((out.status.success(), out.stdout, out.stderr)),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("Command timed out".to_string()),
    }
}

fn extract_zip_archive(archive_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = fs::File::open(archive_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };
        let out_path = dest_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut outfile = fs::File::create(&out_path).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut outfile).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

impl DeviceService {
    pub fn new(paths: Arc<AppPaths>, workspace_service: Arc<WorkspaceService>) -> Self {
        Self {
            paths,
            workspace_service,
            active_serial: RwLock::new(None),
            cached_adb: RwLock::new(None),
            cached_scrcpy: RwLock::new(None),
            cached_aapt: RwLock::new(None),
        }
    }

    pub fn app_paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn get_active_serial(&self) -> Option<String> {
        self.active_serial.read().unwrap().clone()
    }

    pub fn set_active_serial(&self, serial: Option<String>) {
        let cleaned = serial
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        *self.active_serial.write().unwrap() = cleaned;
    }

    pub fn get_adb_path(&self) -> String {
        if let Some(cached) = self.cached_adb.read().unwrap().clone() {
            if cached == "adb" || Path::new(&cached).exists() {
                return cached;
            }
        }

        let settings = self.workspace_service.get_settings();
        let custom_dir = {
            let p = Path::new(&settings.scrcpy_path);
            if !settings.scrcpy_path.is_empty() && p.exists() {
                if p.is_dir() {
                    Some(p.to_path_buf())
                } else {
                    p.parent().map(Path::to_path_buf)
                }
            } else {
                None
            }
        };

        let env_adb = std::env::var("ADB_PATH")
            .or_else(|_| std::env::var("ADB"))
            .ok()
            .map(|s| s.trim().trim_matches('"').to_string())
            .filter(|s| !s.is_empty());

        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(b) = self.paths.bundled_adb() {
            candidates.push(b);
        }
        if let Some(cd) = custom_dir {
            candidates.push(cd.join(exe_name("adb")));
        }
        if let Some(ea) = env_adb {
            candidates.push(PathBuf::from(ea));
        }
        for sdk in android_sdk_dirs() {
            candidates.push(sdk.join("platform-tools").join(exe_name("adb")));
        }
        if IS_WIN {
            let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".to_string());
            candidates.push(PathBuf::from(pf).join("scrcpy").join("adb.exe"));
            candidates.push(local_data_dir().join("Programs").join("scrcpy").join("adb.exe"));
        } else {
            for dir in unix_bin_dirs() {
                candidates.push(dir.join("adb"));
            }
        }

        for p in candidates {
            if p.exists() {
                let s = p.to_string_lossy().into_owned();
                *self.cached_adb.write().unwrap() = Some(s.clone());
                return s;
            }
        }

        if let Some(on_path) = find_on_path("adb", false) {
            *self.cached_adb.write().unwrap() = Some(on_path.clone());
            return on_path;
        }

        *self.cached_adb.write().unwrap() = Some("adb".to_string());
        "adb".to_string()
    }

    pub fn get_scrcpy_executable(&self) -> Option<String> {
        if let Some(cached) = self.cached_scrcpy.read().unwrap().clone() {
            if cached == "scrcpy" || Path::new(&cached).exists() {
                return Some(cached);
            }
        }

        let settings = self.workspace_service.get_settings();
        if !settings.scrcpy_path.is_empty() && Path::new(&settings.scrcpy_path).exists() {
            let p = Path::new(&settings.scrcpy_path);
            let exe = if p.is_dir() {
                p.join(exe_name("scrcpy")).to_string_lossy().into_owned()
            } else {
                settings.scrcpy_path.clone()
            };
            if Path::new(&exe).exists() {
                *self.cached_scrcpy.write().unwrap() = Some(exe.clone());
                return Some(exe);
            }
        }

        let env_scrcpy = std::env::var("SCRCPY_PATH")
            .ok()
            .map(|s| s.trim().trim_matches('"').to_string())
            .filter(|s| !s.is_empty());

        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(b) = self.paths.bundled_scrcpy() {
            candidates.push(b);
        }
        if let Some(es) = env_scrcpy {
            candidates.push(PathBuf::from(es));
        }
        if IS_WIN {
            let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".to_string());
            candidates.push(PathBuf::from(pf).join("scrcpy").join("scrcpy.exe"));
            candidates.push(local_data_dir().join("Programs").join("scrcpy").join("scrcpy.exe"));
        } else {
            for dir in unix_bin_dirs() {
                candidates.push(dir.join("scrcpy"));
            }
        }

        for p in candidates {
            if p.exists() {
                let s = p.to_string_lossy().into_owned();
                *self.cached_scrcpy.write().unwrap() = Some(s.clone());
                return Some(s);
            }
        }

        if let Some(on_path) = find_on_path("scrcpy", false) {
            *self.cached_scrcpy.write().unwrap() = Some(on_path.clone());
            return Some(on_path);
        }

        None
    }

    pub fn get_aapt_path(&self) -> Option<String> {
        if let Some(cached) = self.cached_aapt.read().unwrap().clone() {
            if cached == "aapt" || Path::new(&cached).exists() {
                return Some(cached);
            }
        }
        if let Some(on_path) = find_on_path("aapt", false) {
            *self.cached_aapt.write().unwrap() = Some(on_path.clone());
            return Some(on_path);
        }
        for sdk in android_sdk_dirs() {
            let bt = sdk.join("build-tools");
            if let Ok(entries) = fs::read_dir(&bt) {
                let mut versions: Vec<String> = entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                versions.sort();
                versions.reverse();
                for ver in versions {
                    let cand = bt.join(&ver).join(exe_name("aapt"));
                    if cand.exists() {
                        let s = cand.to_string_lossy().into_owned();
                        *self.cached_aapt.write().unwrap() = Some(s.clone());
                        return Some(s);
                    }
                }
            }
        }
        None
    }

    pub async fn list_devices(&self) -> Vec<DeviceInfo> {
        let adb = self.get_adb_path();
        let args = vec!["devices".to_string(), "-l".to_string()];
        let raw_output = match run_cmd_output(&adb, &args, Duration::from_secs(6), None).await {
            Ok((true, stdout, _)) => String::from_utf8_lossy(&stdout).into_owned(),
            _ => match run_cmd_output("adb", &args, Duration::from_secs(6), None).await {
                Ok((true, stdout, _)) => String::from_utf8_lossy(&stdout).into_owned(),
                _ => return Vec::new(),
            },
        };

        let base_devices = parse_adb_devices_output(&raw_output);
        let mut devices = Vec::with_capacity(base_devices.len());

        for base in base_devices {
            let ip_address = if base.connection_type == "wifi" {
                base.serial.split(':').next().map(str::to_string)
            } else {
                None
            };
            let mut info = DeviceInfo {
                serial: base.serial.clone(),
                state: base.state.clone(),
                product: base.product,
                model: base.model.clone(),
                manufacturer: String::new(),
                market_name: base.model,
                android_version: String::new(),
                sdk_version: String::new(),
                screen_resolution: String::new(),
                screen_density: String::new(),
                battery_level: None,
                battery_status: "Unknown".to_string(),
                is_charging: false,
                ip_address,
                connection_type: base.connection_type,
                transport_id: base.transport_id,
                mobilerun_portal_installed: false,
                is_active: false,
            };

            if info.state == "device" {
                self.enrich_device_info(&mut info, &adb).await;
            }
            devices.push(info);
        }

        if !devices.is_empty() {
            let current_active = self.get_active_serial();
            let active_idx = current_active
                .as_deref()
                .and_then(|cur| devices.iter().position(|d| d.serial == cur))
                .or_else(|| devices.iter().position(|d| d.state == "device"))
                .unwrap_or(0);
            self.set_active_serial(Some(devices[active_idx].serial.clone()));
            devices[active_idx].is_active = true;
        } else {
            self.set_active_serial(None);
        }

        devices
    }

    async fn enrich_device_info(&self, info: &mut DeviceInfo, adb: &str) {
        let shell_script = "getprop ro.product.manufacturer; echo ---BASPLIT---; getprop ro.product.model; echo ---BASPLIT---; getprop ro.build.version.release; echo ---BASPLIT---; getprop ro.build.version.sdk; echo ---BASPLIT---; wm size; echo ---BASPLIT---; wm density; echo ---BASPLIT---; dumpsys battery; echo ---BASPLIT---; ip -f inet addr show wlan0; echo ---BASPLIT---; pm path com.mobilerun.portal";
        let args = vec![
            "-s".to_string(),
            info.serial.clone(),
            "shell".to_string(),
            shell_script.to_string(),
        ];
        if let Ok((_, stdout, _)) = run_cmd_output(adb, &args, Duration::from_secs(4), None).await {
            let text = String::from_utf8_lossy(&stdout);
            let enriched = parse_device_enrichment(&text);
            if !enriched.manufacturer.is_empty() {
                info.manufacturer = enriched.manufacturer.clone();
            }
            if !enriched.model.is_empty() {
                info.model = enriched.model.clone();
                info.market_name = if !enriched.manufacturer.is_empty() {
                    format!("{} {}", enriched.manufacturer, enriched.model)
                } else {
                    enriched.model
                };
            }
            if !enriched.android_version.is_empty() {
                info.android_version = enriched.android_version;
            }
            if !enriched.sdk_version.is_empty() {
                info.sdk_version = enriched.sdk_version;
            }
            if !enriched.screen_resolution.is_empty() {
                info.screen_resolution = enriched.screen_resolution;
            }
            if !enriched.screen_density.is_empty() {
                info.screen_density = enriched.screen_density;
            }
            if enriched.battery_level.is_some() {
                info.battery_level = enriched.battery_level;
            }
            if !enriched.battery_status.is_empty() {
                info.battery_status = enriched.battery_status;
            }
            info.is_charging = enriched.is_charging;
            if enriched.ip_address.is_some() {
                info.ip_address = enriched.ip_address;
            }
            if enriched.mobilerun_portal_installed {
                info.mobilerun_portal_installed = true;
            }
        }
    }

    pub async fn connect_wireless(&self, ip_address: &str, port: u16) -> Value {
        let mut target = ip_address.trim().to_string();
        if target.is_empty() {
            return json!({ "success": false, "output": "", "error": "IP address is required." });
        }
        if !target.contains(':') {
            target = format!("{target}:{port}");
        }
        let adb = self.get_adb_path();
        match run_cmd_output(&adb, &["connect".into(), target.clone()], Duration::from_secs(15), None).await {
            Ok((ok, stdout, stderr)) => {
                let out_s = String::from_utf8_lossy(&stdout).trim().to_string();
                let err_s = String::from_utf8_lossy(&stderr).trim().to_string();
                let combined = if !out_s.is_empty() { out_s } else { err_s };
                let lower = combined.to_lowercase();
                if !ok || lower.contains("failed") || lower.contains("unable") {
                    json!({
                        "success": false,
                        "output": combined,
                        "error": if combined.is_empty() { "Connection failed".to_string() } else { combined }
                    })
                } else {
                    json!({
                        "success": true,
                        "output": if combined.is_empty() { format!("Connected to {target}") } else { combined }
                    })
                }
            }
            Err(e) => json!({ "success": false, "output": "", "error": e }),
        }
    }

    pub async fn disconnect_wireless(&self, serial: &str) -> Value {
        let target = serial.trim().to_string();
        let adb = self.get_adb_path();
        match run_cmd_output(&adb, &["disconnect".into(), target.clone()], Duration::from_secs(10), None).await {
            Ok((ok, stdout, stderr)) => {
                let out_s = String::from_utf8_lossy(&stdout).trim().to_string();
                let err_s = String::from_utf8_lossy(&stderr).trim().to_string();
                let combined = if !out_s.is_empty() { out_s } else { err_s };
                if !ok {
                    json!({ "success": false, "output": combined, "error": combined })
                } else {
                    json!({
                        "success": true,
                        "output": if combined.is_empty() { format!("Disconnected {target}") } else { combined }
                    })
                }
            }
            Err(e) => json!({ "success": false, "output": "", "error": e }),
        }
    }

    pub async fn enable_tcpip(&self, serial: &str, port: u16) -> Value {
        let adb = self.get_adb_path();
        let mut args = Vec::new();
        if !serial.trim().is_empty() {
            args.push("-s".into());
            args.push(serial.trim().to_string());
        }
        args.push("tcpip".into());
        args.push(port.to_string());
        match run_cmd_output(&adb, &args, Duration::from_secs(12), None).await {
            Ok((ok, stdout, stderr)) => {
                let out_s = String::from_utf8_lossy(&stdout).trim().to_string();
                let err_s = String::from_utf8_lossy(&stderr).trim().to_string();
                let combined = if !out_s.is_empty() { out_s } else { err_s };
                if !ok {
                    json!({ "success": false, "output": combined, "error": combined })
                } else {
                    json!({
                        "success": true,
                        "output": if combined.is_empty() {
                            format!("Device restarted in TCP/IP mode on port {port}")
                        } else {
                            combined
                        }
                    })
                }
            }
            Err(e) => json!({ "success": false, "output": "", "error": e }),
        }
    }

    pub async fn reboot_device(&self, serial: &str, mode: Option<&str>) -> Value {
        let adb = self.get_adb_path();
        let mut args = Vec::new();
        if !serial.trim().is_empty() {
            args.push("-s".into());
            args.push(serial.trim().to_string());
        }
        args.push("reboot".into());
        if let Some(m) = mode {
            if matches!(m, "recovery" | "bootloader" | "fastboot") {
                args.push(m.to_string());
            }
        }
        match run_cmd_output(&adb, &args, Duration::from_secs(15), None).await {
            Ok((true, _, _)) => json!({ "success": true }),
            Ok((false, stdout, stderr)) => {
                let err_s = String::from_utf8_lossy(&stderr).trim().to_string();
                let out_s = String::from_utf8_lossy(&stdout).trim().to_string();
                json!({ "success": false, "error": if !err_s.is_empty() { err_s } else { out_s } })
            }
            Err(e) => json!({ "success": false, "error": e }),
        }
    }

    pub async fn restart_adb_server(&self) -> Value {
        let adb = self.get_adb_path();
        let _ = run_cmd_output(&adb, &["kill-server".into()], Duration::from_secs(10), None).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        match run_cmd_output(&adb, &["start-server".into()], Duration::from_secs(15), None).await {
            Ok((true, _, _)) => json!({ "success": true, "output": "ADB server restarted successfully" }),
            Ok((false, stdout, stderr)) => {
                let err_s = String::from_utf8_lossy(&stderr).trim().to_string();
                let out_s = String::from_utf8_lossy(&stdout).trim().to_string();
                json!({ "success": false, "output": "", "error": if !err_s.is_empty() { err_s } else { out_s } })
            }
            Err(e) => json!({ "success": false, "output": "", "error": e }),
        }
    }

    pub async fn launch_mirror(&self, options: MirrorOptions) -> Value {
        let Some(exe) = self.get_scrcpy_executable() else {
            return json!({
                "success": false,
                "error": "scrcpy executable not found. Please install scrcpy or configure its path in Settings."
            });
        };

        let mut serial = options.serial.filter(|s| !s.is_empty()).or_else(|| self.get_active_serial());
        if serial.is_none() {
            let devices = self.list_devices().await;
            serial = devices.into_iter().find(|d| d.state == "device").map(|d| d.serial);
        }

        let mut args = Vec::new();
        if let Some(s) = &serial {
            args.push("-s".into());
            args.push(s.clone());
        }
        if options.stay_awake.unwrap_or(false) {
            args.push("--stay-awake".into());
        }
        if options.turn_screen_off.unwrap_or(false) {
            args.push("--turn-screen-off".into());
        }
        if options.always_on_top.unwrap_or(false) {
            args.push("--always-on-top".into());
        }
        if let Some(ms) = options.max_size.filter(|&v| v > 0) {
            args.push("-m".into());
            args.push(ms.to_string());
        }
        if let Some(fps) = options.max_fps.filter(|&v| v > 0) {
            args.push("--max-fps".into());
            args.push(fps.to_string());
        }
        let title = match &serial {
            Some(s) => format!("BA Space Mirror - {s}"),
            None => "BA Space Screen Mirror".to_string(),
        };
        args.push(format!("--window-title={title}"));

        let cwd = Path::new(&exe)
            .exists()
            .then(|| Path::new(&exe).parent().map(Path::to_path_buf))
            .flatten();
        let launch = LaunchSpec {
            file: exe,
            args,
            windows_verbatim_args: false,
        };
        match spawn_detached(&launch, cwd.as_deref(), false) {
            Ok(()) => json!({ "success": true }),
            Err(e) => json!({ "success": false, "error": e }),
        }
    }

    pub async fn capture_ui(&self, options: CaptureUiOptions) -> Value {
        let project_path = options.project_path.unwrap_or_default();
        if project_path.is_empty() || !Path::new(&project_path).exists() {
            return json!({ "success": false, "error": "Invalid or missing project path" });
        }
        let mode = options.mode.unwrap_or_else(|| "both".to_string());
        let serial = options.serial.filter(|s| !s.is_empty()).or_else(|| self.get_active_serial());
        let evidence_dir = Path::new(&project_path).join("docs").join("spec").join("evidence");
        if let Err(e) = fs::create_dir_all(&evidence_dir) {
            return json!({ "success": false, "error": e.to_string() });
        }

        let timestamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
        let file_prefix = options
            .prefix
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| RE_PREFIX_CLEAN.replace_all(s, "_").into_owned())
            .unwrap_or_else(|| "screen".to_string());

        let screenshot_filename = format!("{file_prefix}_{timestamp}.png");
        let dump_filename = format!("{file_prefix}_{timestamp}.xml");
        let screenshot_path = evidence_dir.join(&screenshot_filename);
        let dump_path = evidence_dir.join(&dump_filename);

        let adb = self.get_adb_path();
        let do_screenshot = mode == "screenshot" || mode == "both";
        let do_dump = mode == "dump" || mode == "both";

        let mut screenshot_ok = false;
        let mut dump_ok = false;
        let mut last_error = String::new();

        let serial_args = |s: &Option<String>| -> Vec<String> {
            match s {
                Some(ser) => vec!["-s".into(), ser.clone()],
                None => Vec::new(),
            }
        };

        if do_screenshot {
            let mut cli_args = serial_args(&serial);
            cli_args.push("screenshot".into());
            cli_args.push(screenshot_path.to_string_lossy().into_owned());
            if let Ok((true, _, _)) = run_cmd_output("scrcpy-cli", &cli_args, Duration::from_secs(15), None).await {
                screenshot_ok = fs::metadata(&screenshot_path).map(|m| m.len() > 0).unwrap_or(false);
            }
            if !screenshot_ok {
                let mut adb_args = serial_args(&serial);
                adb_args.extend(["exec-out".into(), "screencap".into(), "-p".into()]);
                match run_cmd_output(&adb, &adb_args, Duration::from_secs(15), None).await {
                    Ok((true, png, _)) if !png.is_empty() => {
                        if fs::write(&screenshot_path, &png).is_ok() {
                            screenshot_ok = fs::metadata(&screenshot_path).map(|m| m.len() > 0).unwrap_or(false);
                        }
                    }
                    Ok((_, _, stderr)) => {
                        last_error = String::from_utf8_lossy(&stderr).trim().to_string();
                    }
                    Err(e) => last_error = e,
                }
            }
        }

        if do_dump {
            let mut cli_args = serial_args(&serial);
            cli_args.push("ui-dump".into());
            cli_args.push(dump_path.to_string_lossy().into_owned());
            if let Ok((true, _, _)) = run_cmd_output("scrcpy-cli", &cli_args, Duration::from_secs(15), None).await {
                dump_ok = fs::metadata(&dump_path).map(|m| m.len() > 0).unwrap_or(false);
            }
            if !dump_ok {
                let mut adb_args = serial_args(&serial);
                adb_args.extend(["exec-out".into(), "uiautomator".into(), "dump".into(), "/dev/tty".into()]);
                if let Ok((_, stdout, _)) = run_cmd_output(&adb, &adb_args, Duration::from_secs(15), None).await {
                    let raw = String::from_utf8_lossy(&stdout);
                    if let (Some(start), Some(end)) = (raw.find("<?xml"), raw.rfind("</hierarchy>")) {
                        let cleaned = raw[start..end + "</hierarchy>".len()].trim();
                        if fs::write(&dump_path, cleaned).is_ok() {
                            dump_ok = true;
                        }
                    }
                }
                if !dump_ok {
                    let mut dump_args = serial_args(&serial);
                    dump_args.extend(["shell".into(), "uiautomator".into(), "dump".into(), "/sdcard/window_dump.xml".into()]);
                    let _ = run_cmd_output(&adb, &dump_args, Duration::from_secs(15), None).await;
                    let mut pull_args = serial_args(&serial);
                    pull_args.extend([
                        "pull".into(),
                        "/sdcard/window_dump.xml".into(),
                        dump_path.to_string_lossy().into_owned(),
                    ]);
                    match run_cmd_output(&adb, &pull_args, Duration::from_secs(15), None).await {
                        Ok((true, _, _)) => {
                            dump_ok = fs::metadata(&dump_path).map(|m| m.len() > 0).unwrap_or(false);
                        }
                        Ok((_, _, stderr)) => {
                            last_error = String::from_utf8_lossy(&stderr).trim().to_string();
                        }
                        Err(e) => last_error = e,
                    }
                }
            }
        }

        if do_screenshot && !screenshot_ok && do_dump && !dump_ok {
            return json!({ "success": false, "error": if last_error.is_empty() { "Screenshot and UI dump failed" } else { &last_error } });
        }
        if do_screenshot && !screenshot_ok && !do_dump {
            return json!({ "success": false, "error": if last_error.is_empty() { "Screenshot capture failed" } else { &last_error } });
        }
        if do_dump && !dump_ok && !do_screenshot {
            return json!({ "success": false, "error": if last_error.is_empty() { "UI hierarchy dump failed" } else { &last_error } });
        }

        let mut res = serde_json::Map::new();
        res.insert("success".into(), Value::Bool(true));
        res.insert("mode".into(), Value::String(mode));
        if screenshot_ok {
            res.insert("screenshotPath".into(), Value::String(screenshot_path.to_string_lossy().into_owned()));
            res.insert(
                "relativeScreenshot".into(),
                Value::String(Path::new("docs").join("spec").join("evidence").join(&screenshot_filename).to_string_lossy().into_owned()),
            );
        }
        if dump_ok {
            res.insert("dumpPath".into(), Value::String(dump_path.to_string_lossy().into_owned()));
            res.insert(
                "relativeDump".into(),
                Value::String(Path::new("docs").join("spec").join("evidence").join(&dump_filename).to_string_lossy().into_owned()),
            );
        }
        Value::Object(res)
    }

    pub async fn install_apk(&self, serial: Option<&str>, apk_path: &str) -> Value {
        let target_serial = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.get_active_serial());
        if apk_path.is_empty() || !Path::new(apk_path).exists() {
            return json!({ "success": false, "error": format!("APK/XAPK file not found: {apk_path}") });
        }
        let ext = Path::new(apk_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "xapk" || ext == "apks" {
            return self.install_xapk(target_serial.as_deref(), apk_path).await;
        }

        let adb = self.get_adb_path();
        let mut args = Vec::new();
        if let Some(s) = &target_serial {
            args.push("-s".into());
            args.push(s.clone());
        }
        args.extend(["install".into(), "-r".into(), apk_path.to_string()]);
        match run_cmd_output(&adb, &args, Duration::from_secs(120), None).await {
            Ok((ok, stdout, stderr)) => {
                let out_s = String::from_utf8_lossy(&stdout).trim().to_string();
                let err_s = String::from_utf8_lossy(&stderr).trim().to_string();
                if !ok || out_s.to_lowercase().contains("failure") || err_s.to_lowercase().contains("failure") {
                    let msg = if !err_s.is_empty() { err_s } else if !out_s.is_empty() { out_s } else { "APK Installation failed".into() };
                    json!({ "success": false, "error": msg })
                } else {
                    json!({ "success": true, "output": if out_s.is_empty() { "Success" } else { &out_s } })
                }
            }
            Err(e) => json!({ "success": false, "error": e }),
        }
    }

    async fn install_xapk(&self, serial: Option<&str>, xapk_path: &str) -> Value {
        let adb = self.get_adb_path();
        let serial_args: Vec<String> = match serial {
            Some(s) if !s.is_empty() => vec!["-s".into(), s.to_string()],
            _ => Vec::new(),
        };

        let temp_dir = std::env::temp_dir().join(format!(
            "baspace_xapk_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        if let Err(e) = fs::create_dir_all(&temp_dir) {
            return json!({ "success": false, "error": e.to_string() });
        }

        let result: Value = async {
            if let Err(e) = extract_zip_archive(Path::new(xapk_path), &temp_dir) {
                return json!({ "success": false, "error": format!("Failed to extract XAPK archive: {e}") });
            }

            let mut all_apks = Vec::new();
            let mut all_obbs = Vec::new();
            for entry in walkdir::WalkDir::new(&temp_dir).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let p = entry.path().to_path_buf();
                let lower = p.to_string_lossy().to_lowercase();
                if lower.ends_with(".apk") {
                    all_apks.push(p);
                } else if lower.ends_with(".obb") {
                    all_obbs.push(p);
                }
            }

            if all_apks.is_empty() {
                return json!({ "success": false, "error": "No APK packages found inside XAPK archive" });
            }

            let manifest: Option<Value> = fs::read_to_string(temp_dir.join("manifest.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok());

            let mut device_abis = Vec::new();
            for prop in ["ro.product.cpu.abi", "ro.product.cpu.abilist"] {
                let mut args = serial_args.clone();
                args.extend(["shell".into(), "getprop".into(), prop.into()]);
                if let Ok((true, out, _)) = run_cmd_output(&adb, &args, Duration::from_secs(5), None).await {
                    let s = String::from_utf8_lossy(&out);
                    for part in s.split(',') {
                        let clean = part.trim().to_lowercase();
                        if !clean.is_empty() && !device_abis.contains(&clean) {
                            device_abis.push(clean);
                        }
                    }
                }
            }

            let apks_to_install = filter_compatible_apks(&all_apks, &device_abis);
            if apks_to_install.is_empty() {
                return json!({ "success": false, "error": "No compatible APK splits found for connected device architecture" });
            }

            let mut install_args = serial_args.clone();
            if apks_to_install.len() == 1 {
                install_args.extend([
                    "install".into(),
                    "-r".into(),
                    apks_to_install[0].to_string_lossy().into_owned(),
                ]);
            } else {
                install_args.extend(["install-multiple".into(), "-r".into(), "-d".into(), "-t".into()]);
                for p in &apks_to_install {
                    install_args.push(p.to_string_lossy().into_owned());
                }
            }

            match run_cmd_output(&adb, &install_args, Duration::from_secs(240), None).await {
                Ok((ok, stdout, stderr)) => {
                    let out_s = String::from_utf8_lossy(&stdout).trim().to_string();
                    let err_s = String::from_utf8_lossy(&stderr).trim().to_string();
                    if !ok || out_s.to_lowercase().contains("failure") || err_s.to_lowercase().contains("failure") {
                        let msg = if !err_s.is_empty() { err_s } else if !out_s.is_empty() { out_s } else { "Split APK installation failed".into() };
                        return json!({ "success": false, "error": msg });
                    }
                }
                Err(e) => return json!({ "success": false, "error": e }),
            }

            let mut obb_count = 0usize;
            if !all_obbs.is_empty() {
                let pkg_name = manifest
                    .as_ref()
                    .and_then(|m| m.get("package_name"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| detect_package_name_from_obb(&all_obbs[0]))
                    .unwrap_or_default();
                if !pkg_name.is_empty() {
                    let device_obb_dir = format!("/sdcard/Android/obb/{pkg_name}");
                    let mut mk_args = serial_args.clone();
                    mk_args.extend(["shell".into(), "mkdir".into(), "-p".into(), device_obb_dir.clone()]);
                    let _ = run_cmd_output(&adb, &mk_args, Duration::from_secs(10), None).await;
                    for obb in &all_obbs {
                        if let Some(fname) = obb.file_name().and_then(|s| s.to_str()) {
                            let mut push_args = serial_args.clone();
                            push_args.extend([
                                "push".into(),
                                obb.to_string_lossy().into_owned(),
                                format!("{device_obb_dir}/{fname}"),
                            ]);
                            if let Ok((true, _, _)) = run_cmd_output(&adb, &push_args, Duration::from_secs(300), None).await {
                                obb_count += 1;
                            }
                        }
                    }
                }
            }

            let mut summary = format!(
                "Installed XAPK ({} split APK{})",
                apks_to_install.len(),
                if apks_to_install.len() == 1 { "" } else { "s" }
            );
            if obb_count > 0 {
                summary.push_str(&format!(
                    " with {} OBB file{}",
                    obb_count,
                    if obb_count == 1 { "" } else { "s" }
                ));
            }
            json!({ "success": true, "output": summary })
        }
        .await;

        let _ = safe_remove_path(&temp_dir);
        result
    }

    pub async fn send_key(&self, serial: Option<&str>, keycode: &str) -> Value {
        let target_serial = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.get_active_serial());
        let adb = self.get_adb_path();
        let mut args = Vec::new();
        if let Some(s) = target_serial {
            args.push("-s".into());
            args.push(s);
        }
        args.extend(["shell".into(), "input".into(), "keyevent".into(), keycode.to_string()]);
        match run_cmd_output(&adb, &args, Duration::from_secs(5), None).await {
            Ok((true, _, _)) => json!({ "success": true }),
            Ok((false, stdout, stderr)) => {
                let err_s = String::from_utf8_lossy(&stderr).trim().to_string();
                let out_s = String::from_utf8_lossy(&stdout).trim().to_string();
                json!({ "success": false, "error": if !err_s.is_empty() { err_s } else { out_s } })
            }
            Err(e) => json!({ "success": false, "error": e }),
        }
    }

    pub async fn setup_mobilerun_portal(&self, serial: Option<&str>) -> Value {
        let target_serial = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.get_active_serial());

        let mut npx_args: Vec<&str> = vec!["-y", "@impeterwayne/mobilerun-mcp@latest", "cli", "setup"];
        if let Some(ref s) = target_serial {
            npx_args.push("-d");
            npx_args.push(s.as_str());
        }
        let npx = self.paths.npx_launch(&npx_args);
        let mut env: HashMap<String, String> = std::env::vars().collect();
        env.insert("PYTHONIOENCODING".into(), "utf-8".into());
        if let Some(npx_env) = npx.env {
            env.extend(npx_env);
        }

        if let Ok((true, out, _)) = run_cmd_output(&npx.command, &npx.args, Duration::from_secs(120), Some(&env)).await {
            return json!({ "success": true, "output": String::from_utf8_lossy(&out).trim() });
        }

        let mut fallback1 = vec!["setup".to_string()];
        if let Some(ref s) = target_serial {
            fallback1.push("-d".into());
            fallback1.push(s.clone());
        }
        if let Ok((true, out, _)) = run_cmd_output("mobilerun", &fallback1, Duration::from_secs(120), Some(&env)).await {
            return json!({ "success": true, "output": String::from_utf8_lossy(&out).trim() });
        }

        let mut fallback2 = vec!["run".to_string(), "mobilerun".to_string(), "setup".to_string()];
        if let Some(ref s) = target_serial {
            fallback2.push("-d".into());
            fallback2.push(s.clone());
        }
        if let Ok((true, out, _)) = run_cmd_output("uv", &fallback2, Duration::from_secs(120), Some(&env)).await {
            return json!({ "success": true, "output": String::from_utf8_lossy(&out).trim() });
        }

        json!({
            "success": false,
            "error": "Mobilerun portal setup failed. Ensure Node.js and npx are installed."
        })
    }

    pub async fn is_package_installed(&self, serial: Option<&str>, package_name: &str) -> bool {
        let pkg = package_name.trim();
        if pkg.is_empty() {
            return false;
        }
        let target_serial = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.get_active_serial());
        let adb = self.get_adb_path();
        let mut args = Vec::new();
        if let Some(s) = target_serial {
            args.push("-s".into());
            args.push(s);
        }
        args.extend(["shell".into(), "pm".into(), "list".into(), "packages".into(), pkg.to_string()]);
        match run_cmd_output(&adb, &args, Duration::from_secs(10), None).await {
            Ok((true, stdout, _)) => is_package_installed_in_output(&String::from_utf8_lossy(&stdout), pkg),
            _ => false,
        }
    }

    pub async fn resolve_apk_package_info(&self, apk_path: &str) -> (Option<String>, Option<String>) {
        let p = Path::new(apk_path);
        if apk_path.is_empty() || !p.exists() {
            return (None, None);
        }
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if ext == "xapk" || ext == "apks" {
            if let Ok(file) = fs::File::open(p) {
                if let Ok(mut archive) = zip::ZipArchive::new(file) {
                    if let Ok(mut manifest_entry) = archive.by_name("manifest.json") {
                        let mut raw = String::new();
                        if io::Read::read_to_string(&mut manifest_entry, &mut raw).is_ok() {
                            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                                if let Some(pkg) = val.get("package_name").and_then(|v| v.as_str()) {
                                    return (Some(pkg.to_string()), None);
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(aapt) = self.get_aapt_path() {
            let args = vec!["dump".into(), "badging".into(), apk_path.to_string()];
            if let Ok((true, stdout, _)) = run_cmd_output(&aapt, &args, Duration::from_secs(20), None).await {
                let parsed = parse_aapt_badging(&String::from_utf8_lossy(&stdout));
                if !parsed.package_name.is_empty() {
                    let act = (!parsed.launch_activity.is_empty()).then_some(parsed.launch_activity);
                    return (Some(parsed.package_name), act);
                }
            }
        }
        (None, None)
    }

    pub async fn launch_app(
        &self,
        serial: Option<&str>,
        package_name: Option<&str>,
        apk_path: Option<&str>,
    ) -> Value {
        let mut target_serial = serial
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.get_active_serial());
        if target_serial.is_none() {
            let devices = self.list_devices().await;
            target_serial = devices.into_iter().find(|d| d.state == "device").map(|d| d.serial);
        }
        let Some(target_serial) = target_serial else {
            return json!({
                "success": false,
                "error": "No connected Android device found. Please connect your device and ensure USB debugging is enabled."
            });
        };

        let adb = self.get_adb_path();
        let mut pkg = package_name.map(str::trim).unwrap_or("").to_string();
        let mut launch_activity = String::new();

        if pkg.is_empty() {
            if let Some(ap) = apk_path.filter(|s| !s.is_empty() && Path::new(s).exists()) {
                let (resolved_pkg, resolved_act) = self.resolve_apk_package_info(ap).await;
                if let Some(rp) = resolved_pkg {
                    pkg = rp;
                    launch_activity = resolved_act.unwrap_or_default();
                }
            }
        }
        if pkg.is_empty() {
            return json!({ "success": false, "error": "Could not determine package name for this competitor app." });
        }

        if !self.is_package_installed(Some(&target_serial), &pkg).await {
            if let Some(ap) = apk_path.filter(|s| !s.is_empty() && Path::new(s).exists()) {
                let install_res = self.install_apk(Some(&target_serial), ap).await;
                if !install_res.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
                    let err = install_res.get("error").and_then(|v| v.as_str()).unwrap_or("Unknown error");
                    return json!({
                        "success": false,
                        "error": format!("App \"{pkg}\" was not installed and APK installation failed: {err}")
                    });
                }
            } else {
                return json!({
                    "success": false,
                    "error": format!("App \"{pkg}\" is not installed on device {target_serial}. Please install it first.")
                });
            }
        }

        // Wake & dismiss keyguard
        let _ = run_cmd_output(
            &adb,
            &["-s".into(), target_serial.clone(), "shell".into(), "input".into(), "keyevent".into(), "224".into()],
            Duration::from_secs(3),
            None,
        )
        .await;
        let _ = run_cmd_output(
            &adb,
            &["-s".into(), target_serial.clone(), "shell".into(), "wm".into(), "dismiss-keyguard".into()],
            Duration::from_secs(3),
            None,
        )
        .await;

        if !launch_activity.is_empty() {
            let component = if launch_activity.contains('/') {
                launch_activity.clone()
            } else if launch_activity.starts_with('.') {
                format!("{pkg}/{launch_activity}")
            } else {
                format!("{pkg}/.{launch_activity}")
            };
            if let Ok((true, out, _)) = run_cmd_output(
                &adb,
                &["-s".into(), target_serial.clone(), "shell".into(), "am".into(), "start".into(), "-n".into(), component],
                Duration::from_secs(10),
                None,
            )
            .await
            {
                let out_s = String::from_utf8_lossy(&out).trim().to_string();
                if !out_s.to_lowercase().contains("error:") {
                    return json!({
                        "success": true,
                        "packageName": pkg,
                        "output": if out_s.is_empty() { "App launched" } else { &out_s }
                    });
                }
            }
        }

        if let Ok((true, out, _)) = run_cmd_output(
            &adb,
            &[
                "-s".into(),
                target_serial.clone(),
                "shell".into(),
                "cmd".into(),
                "package".into(),
                "resolve-activity".into(),
                "--brief".into(),
                pkg.clone(),
            ],
            Duration::from_secs(5),
            None,
        )
        .await
        {
            let comp = parse_resolve_activity_output(&String::from_utf8_lossy(&out));
            if !comp.is_empty() {
                if let Ok((true, am_out, _)) = run_cmd_output(
                    &adb,
                    &["-s".into(), target_serial.clone(), "shell".into(), "am".into(), "start".into(), "-n".into(), comp],
                    Duration::from_secs(10),
                    None,
                )
                .await
                {
                    let out_s = String::from_utf8_lossy(&am_out).trim().to_string();
                    if !out_s.to_lowercase().contains("error:") {
                        return json!({
                            "success": true,
                            "packageName": pkg,
                            "output": if out_s.is_empty() { "App launched" } else { &out_s }
                        });
                    }
                }
            }
        }

        // Monkey fallback
        let monkey_res = run_cmd_output(
            &adb,
            &[
                "-s".into(),
                target_serial.clone(),
                "shell".into(),
                "monkey".into(),
                "-p".into(),
                pkg.clone(),
                "-c".into(),
                "android.intent.category.LAUNCHER".into(),
                "1".into(),
            ],
            Duration::from_secs(10),
            None,
        )
        .await;

        if let Ok((ok, stdout, stderr)) = monkey_res {
            let out_s = String::from_utf8_lossy(&stdout).trim().to_string();
            let err_s = String::from_utf8_lossy(&stderr).trim().to_string();
            if out_s.contains("Events injected: 1") || (ok && !out_s.contains("monkey aborted") && !err_s.contains("monkey aborted")) {
                return json!({
                    "success": true,
                    "packageName": pkg,
                    "output": if out_s.is_empty() { "App launched" } else { &out_s }
                });
            }
        }

        // Last resort: am start MAIN/LAUNCHER
        match run_cmd_output(
            &adb,
            &[
                "-s".into(),
                target_serial,
                "shell".into(),
                "am".into(),
                "start".into(),
                "-a".into(),
                "android.intent.action.MAIN".into(),
                "-c".into(),
                "android.intent.category.LAUNCHER".into(),
                "-p".into(),
                pkg.clone(),
            ],
            Duration::from_secs(10),
            None,
        )
        .await
        {
            Ok((true, out, err)) => {
                let out_s = String::from_utf8_lossy(&out).trim().to_string();
                let err_s = String::from_utf8_lossy(&err).trim().to_string();
                if out_s.to_lowercase().contains("error:") || err_s.to_lowercase().contains("error:") {
                    json!({ "success": false, "packageName": pkg, "error": if !err_s.is_empty() { err_s } else { out_s } })
                } else {
                    json!({ "success": true, "packageName": pkg, "output": if out_s.is_empty() { "App launched" } else { &out_s } })
                }
            }
            Ok((false, out, err)) => {
                let err_s = String::from_utf8_lossy(&err).trim().to_string();
                let out_s = String::from_utf8_lossy(&out).trim().to_string();
                json!({ "success": false, "packageName": pkg, "error": if !err_s.is_empty() { err_s } else { out_s } })
            }
            Err(e) => json!({ "success": false, "packageName": pkg, "error": e }),
        }
    }
}

fn filter_compatible_apks(all_apks: &[PathBuf], device_abis: &[String]) -> Vec<PathBuf> {
    let mut abi_tagged: Vec<(PathBuf, &'static str)> = Vec::new();
    let mut non_abi: Vec<PathBuf> = Vec::new();

    for apk in all_apks {
        let fname = apk
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let matched = if RE_ABI_ARM64.is_match(&fname) {
            Some("arm64_v8a")
        } else if RE_ABI_ARMV7.is_match(&fname) {
            Some("armeabi_v7a")
        } else if RE_ABI_X64.is_match(&fname) {
            Some("x86_64")
        } else if RE_ABI_X86.is_match(&fname) {
            Some("x86")
        } else {
            None
        };
        if let Some(abi) = matched {
            abi_tagged.push((apk.clone(), abi));
        } else {
            non_abi.push(apk.clone());
        }
    }

    if abi_tagged.len() <= 1 {
        return all_apks.to_vec();
    }

    let mut preferred = "arm64_v8a";
    for raw in device_abis {
        let norm: String = raw.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        if norm.contains("arm64") || norm.contains("aarch64") {
            preferred = "arm64_v8a";
            break;
        }
        if norm.contains("x8664") || norm.contains("x64") {
            preferred = "x86_64";
            break;
        }
        if norm.contains("v7") || norm.contains("arm") {
            preferred = "armeabi_v7a";
            break;
        }
        if norm.contains("x86") {
            preferred = "x86";
            break;
        }
    }

    let available: HashSet<&str> = abi_tagged.iter().map(|(_, a)| *a).collect();
    let selected = if available.contains(preferred) {
        preferred
    } else if preferred == "arm64_v8a" && available.contains("armeabi_v7a") {
        "armeabi_v7a"
    } else if preferred == "x86_64" && available.contains("x86") {
        "x86"
    } else {
        abi_tagged[0].1
    };

    let mut out = non_abi;
    for (apk, abi) in abi_tagged {
        if abi == selected {
            out.push(apk);
        }
    }
    out
}

fn detect_package_name_from_obb(obb_path: &Path) -> Option<String> {
    let fname = obb_path.file_name()?.to_str()?;
    if let Some(cap) = RE_OBB_PKG.captures(fname) {
        return Some(cap[1].to_string());
    }
    let parent = obb_path.parent()?.file_name()?.to_str()?;
    if parent.contains('.') && !parent.eq_ignore_ascii_case("obb") {
        return Some(parent.to_string());
    }
    None
}
