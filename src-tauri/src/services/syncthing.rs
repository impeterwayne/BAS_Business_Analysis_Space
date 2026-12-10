use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::process::Command;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::domain::settings::AppSettings;
use crate::domain::syncthing::{
    build_portable_project_manifest, ensure_stignore_include, find_sync_conflicts,
    generate_stignore_bas, get_project_folder_in_sync_root, merge_portable_project_manifest,
    normalize_sync_mode, parse_sync_conflict_file, parse_syncthing_config_xml,
    parse_syncthing_paths_output, parse_syncthing_version_output, portable_manifest_equals,
    DEFAULT_SYNCTHING_FOLDER_ID, SYNCTHING_MANIFEST_REL_PATH,
};
use crate::domain::update::percent_encode_component;
use crate::platform::{
    build_launch, configure_hidden_tokio, find_on_path, first_existing, home_dir, lexically_clean,
    local_data_dir, open_external_url, reveal_in_file_manager, roaming_config_dir, same_fs_path,
    spawn_detached, IS_MAC, IS_WIN,
};
use crate::services::workspace_service::WorkspaceService;

pub type SyncthingUpdatedCallback = Arc<dyn Fn(Value) + Send + Sync>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncthingDeviceState {
    #[serde(rename = "deviceID")]
    pub device_id: String,
    pub name: String,
    pub connected: bool,
    pub paused: bool,
    pub selected: bool,
    pub address: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncthingConflictItem {
    pub project_path: String,
    pub project_name: String,
    pub relative_path: String,
    pub original_relative_path: String,
    pub full_path: String,
    pub timestamp: String,
    pub device_prefix: String,
    pub is_manifest_conflict: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncthingProjectStatus {
    pub project_path: String,
    pub project_name: String,
    pub folder_name: Option<String>,
    pub in_sync_root: bool,
    pub enabled: bool,
    pub state: String,
    pub completion: i64,
    pub conflicts: Vec<SyncthingConflictItem>,
    pub manifest_conflicts: Vec<SyncthingConflictItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncthingDiscoveredProject {
    pub path: String,
    pub folder_name: String,
    pub name: String,
    pub has_manifest: bool,
    pub has_docs: bool,
    pub competitor_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncthingState {
    pub installed: bool,
    pub running: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub config_path: Option<String>,
    pub api_url: String,
    pub my_device_id: String,
    pub root_path: String,
    pub folder_id: String,
    pub sync_mode: String,
    pub folder_registered: bool,
    pub folder_state: String,
    pub folder_completion: i64,
    pub need_bytes: u64,
    pub need_items: u64,
    pub devices: Vec<SyncthingDeviceState>,
    pub projects: HashMap<String, SyncthingProjectStatus>,
    pub discovered_projects: Vec<SyncthingDiscoveredProject>,
    pub total_conflicts: usize,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergedProjectEvent {
    pub project_path: String,
    pub name: String,
    pub competitors_changed: bool,
}

struct InstallationInfo {
    installed: bool,
    binary_path: Option<String>,
    version: Option<String>,
    config_path: Option<String>,
    api_url: String,
    api_key: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureRootOpts {
    pub root_path: Option<String>,
    pub folder_id: Option<String>,
    pub sync_mode: Option<String>,
    pub device_ids: Option<Vec<String>>,
    pub syncthing_path: Option<String>,
    pub syncthing_api_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleProjectOpts {
    pub project_path: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveConflictOpts {
    pub project_path: String,
    pub conflict_relative_path: String,
    pub resolution: String,
}

pub struct SyncthingService {
    workspace_service: Arc<WorkspaceService>,
    http: reqwest::Client,
    on_state_updated: RwLock<Option<SyncthingUpdatedCallback>>,
    running_loop: AtomicBool,
    cancel_token: RwLock<CancellationToken>,
    wake_notify: Arc<Notify>,
    last_event_id: AtomicU64,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl SyncthingService {
    pub fn new(workspace_service: Arc<WorkspaceService>) -> Self {
        let http = reqwest::Client::builder()
            .danger_accept_invalid_certs(true) // Syncthing local TLS commonly uses self-signed certs
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            workspace_service,
            http,
            on_state_updated: RwLock::new(None),
            running_loop: AtomicBool::new(false),
            cancel_token: RwLock::new(CancellationToken::new()),
            wake_notify: Arc::new(Notify::new()),
            last_event_id: AtomicU64::new(0),
        }
    }

    pub fn set_on_state_updated(&self, cb: SyncthingUpdatedCallback) {
        *self.on_state_updated.write().unwrap() = Some(cb);
    }

    fn syncthing_candidates() -> Vec<PathBuf> {
        if IS_WIN {
            let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".to_string());
            vec![
                PathBuf::from(pf).join("Syncthing").join("syncthing.exe"),
                local_data_dir().join("Programs").join("Syncthing").join("syncthing.exe"),
                local_data_dir().join("SyncTrayzor").join("syncthing.exe"),
            ]
        } else if IS_MAC {
            vec![
                PathBuf::from("/opt/homebrew/bin/syncthing"),
                PathBuf::from("/usr/local/bin/syncthing"),
                PathBuf::from("/Applications/Syncthing.app/Contents/Resources/syncthing/syncthing"),
            ]
        } else {
            vec![
                PathBuf::from("/usr/bin/syncthing"),
                PathBuf::from("/usr/local/bin/syncthing"),
                home_dir().join(".local").join("bin").join("syncthing"),
                PathBuf::from("/snap/bin/syncthing"),
            ]
        }
    }

    fn default_config_xml_candidates() -> Vec<PathBuf> {
        if IS_WIN {
            vec![
                local_data_dir().join("Syncthing").join("config.xml"),
                roaming_config_dir().join("Syncthing").join("config.xml"),
            ]
        } else if IS_MAC {
            vec![home_dir().join("Library/Application Support/Syncthing/config.xml")]
        } else {
            vec![
                local_data_dir().join("syncthing").join("config.xml"),
                roaming_config_dir().join("syncthing").join("config.xml"),
                home_dir().join(".local/state/syncthing/config.xml"),
            ]
        }
    }

    pub fn resolve_binary_path(&self, custom_path: Option<&str>) -> Option<String> {
        let settings = self.workspace_service.get_settings();
        let configured = custom_path
            .unwrap_or(&settings.syncthing_path)
            .trim();
        if !configured.is_empty() {
            if Path::new(configured).is_absolute() {
                if Path::new(configured).exists() {
                    return Some(configured.to_string());
                }
            } else if let Some(found) = find_on_path(configured, false) {
                return Some(found);
            }
        }
        find_on_path("syncthing", false).or_else(|| first_existing(&Self::syncthing_candidates()))
    }

    async fn exec_syncthing(binary_path: &str, args: &[&str]) -> Option<String> {
        let mut cmd = Command::new(binary_path);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        configure_hidden_tokio(&mut cmd);
        let child = cmd.spawn().ok()?;
        let out = tokio::time::timeout(Duration::from_secs(4), child.wait_with_output())
            .await
            .ok()?
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    async fn detect_installation(&self, settings: &AppSettings) -> InstallationInfo {
        let binary_path = self.resolve_binary_path(Some(&settings.syncthing_path));
        let mut version: Option<String> = None;
        let mut config_path: Option<String> = None;

        if let Some(ref bin) = binary_path {
            let (ver_out, paths_out) = tokio::join!(
                Self::exec_syncthing(bin, &["--version"]),
                async {
                    match Self::exec_syncthing(bin, &["paths"]).await {
                        Some(o) => Some(o),
                        None => Self::exec_syncthing(bin, &["--paths"]).await,
                    }
                }
            );
            if let Some(v) = ver_out {
                version = parse_syncthing_version_output(&v);
            }
            if let Some(p) = paths_out {
                let parsed = parse_syncthing_paths_output(&p);
                config_path = parsed.config_file;
            }
        }

        if config_path
            .as_deref()
            .map(|p| !Path::new(p).exists())
            .unwrap_or(true)
        {
            if let Some(fb) = first_existing(&Self::default_config_xml_candidates()) {
                config_path = Some(fb);
            }
        }

        let parsed_xml = config_path
            .as_deref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|xml| parse_syncthing_config_xml(&xml));

        let api_url = if !settings.syncthing_api_url.trim().is_empty() {
            settings.syncthing_api_url.trim().to_string()
        } else {
            parsed_xml.as_ref().map(|x| x.api_url.clone()).unwrap_or_default()
        };
        let api_key = parsed_xml.as_ref().map(|x| x.api_key.clone()).unwrap_or_default();

        InstallationInfo {
            installed: binary_path.is_some() || parsed_xml.is_some(),
            binary_path,
            version,
            config_path,
            api_url,
            api_key,
        }
    }

    async fn api_request(
        &self,
        api_url: &str,
        api_key: &str,
        endpoint: &str,
        method: &str,
        body: Option<&Value>,
        timeout_ms: u64,
    ) -> (bool, Option<Value>, Option<String>) {
        if api_url.is_empty() || api_key.is_empty() {
            return (false, None, Some("Syncthing API URL or key unavailable".into()));
        }
        let url = format!("{api_url}{endpoint}");
        let req_method = match method {
            "POST" => reqwest::Method::POST,
            "PUT" => reqwest::Method::PUT,
            "DELETE" => reqwest::Method::DELETE,
            _ => reqwest::Method::GET,
        };
        let mut req = self
            .http
            .request(req_method, &url)
            .header("X-API-Key", api_key)
            .timeout(Duration::from_millis(timeout_ms));
        if let Some(b) = body {
            req = req.json(b);
        }

        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                let ok = status.is_success();
                let text = resp.text().await.unwrap_or_default();
                let data = if text.is_empty() {
                    None
                } else {
                    serde_json::from_str::<Value>(&text)
                        .ok()
                        .or_else(|| Some(Value::String(text.clone())))
                };
                let err = if ok {
                    None
                } else if !text.is_empty() {
                    Some(text)
                } else {
                    Some(format!("HTTP {}", status.as_u16()))
                };
                (ok, data, err)
            }
            Err(e) => (false, None, Some(e.to_string())),
        }
    }

    pub fn write_ignore_files(&self, settings: &AppSettings) -> Result<(), String> {
        let root_path = settings.syncthing_root_path.trim();
        if root_path.is_empty() {
            return Err("Sync root path is not configured".to_string());
        }
        let root = Path::new(root_path);
        fs::create_dir_all(root).map_err(|e| e.to_string())?;

        let stignore_path = root.join(".stignore");
        let existing = fs::read_to_string(&stignore_path).unwrap_or_default();
        let next = ensure_stignore_include(&existing);
        if next != existing || !stignore_path.exists() {
            fs::write(&stignore_path, next).map_err(|e| e.to_string())?;
        }

        let stignore_bas_path = root.join(".stignore-bas");
        let next_bas = generate_stignore_bas(
            Some(&settings.syncthing_sync_mode),
            &settings.syncthing_enabled_projects,
        );
        let existing_bas = fs::read_to_string(&stignore_bas_path).unwrap_or_default();
        if next_bas != existing_bas || !stignore_bas_path.exists() {
            fs::write(&stignore_bas_path, next_bas).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn get_project_sync_membership(&self, project_path: &str, settings: &AppSettings) -> (bool, Option<String>, bool) {
        let root_path = settings.syncthing_root_path.trim();
        if root_path.is_empty() || project_path.is_empty() {
            return (false, None, false);
        }
        let Some(folder_name) = get_project_folder_in_sync_root(root_path, project_path, IS_WIN) else {
            return (false, None, false);
        };
        if normalize_sync_mode(Some(&settings.syncthing_sync_mode)) == "all" {
            return (true, Some(folder_name), true);
        }
        let enabled = settings.syncthing_enabled_projects.iter().any(|item| {
            if IS_WIN {
                item.eq_ignore_ascii_case(&folder_name)
            } else {
                item == &folder_name
            }
        });
        (true, Some(folder_name), enabled)
    }

    pub fn export_project_manifest(&self, project_path: &str) -> bool {
        if project_path.is_empty() {
            return false;
        }
        let settings = self.workspace_service.get_settings();
        let (_, _, enabled) = self.get_project_sync_membership(project_path, &settings);
        if !enabled {
            return false;
        }
        let projects = self.workspace_service.get_workspaces();
        let Some(project) = projects
            .into_iter()
            .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
        else {
            return false;
        };

        let manifest_path = Path::new(project_path).join(SYNCTHING_MANIFEST_REL_PATH);
        let next_manifest = build_portable_project_manifest(&project, now_ms());
        let Ok(next_val) = serde_json::to_value(&next_manifest) else {
            return false;
        };

        if let Ok(raw) = fs::read_to_string(&manifest_path) {
            if let Ok(existing) = serde_json::from_str::<Value>(&raw) {
                if portable_manifest_equals(&existing, &next_val) {
                    return false;
                }
            }
        }

        if let Some(parent) = manifest_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&next_manifest) {
            return fs::write(&manifest_path, format!("{text}\n")).is_ok();
        }
        false
    }

    pub fn import_project_manifest(&self, project_path: &str) -> (bool, bool, Option<Value>) {
        if project_path.is_empty() {
            return (false, false, None);
        }
        let manifest_path = Path::new(project_path).join(SYNCTHING_MANIFEST_REL_PATH);
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            return (false, false, None);
        };
        let Ok(manifest) = serde_json::from_str::<Value>(&raw) else {
            return (false, false, None);
        };
        let projects = self.workspace_service.get_workspaces();
        let Some(local_project) = projects
            .into_iter()
            .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
        else {
            return (false, false, None);
        };

        let merged = merge_portable_project_manifest(&local_project, &manifest);
        if !merged.changed {
            return (false, false, Some(local_project));
        }
        let applied = self
            .workspace_service
            .apply_synced_project_update(project_path, merged.project);
        if applied.get("success").and_then(|v| v.as_bool()).unwrap_or(false) {
            (true, merged.competitors_changed, applied.get("project").cloned())
        } else {
            (false, false, None)
        }
    }

    pub fn import_all_synced_projects(&self) -> Vec<MergedProjectEvent> {
        let settings = self.workspace_service.get_settings();
        if settings.syncthing_root_path.trim().is_empty() {
            return Vec::new();
        }
        let projects = self.workspace_service.get_workspaces();
        let mut merged = Vec::new();
        for proj in projects {
            let Some(proj_path) = proj.get("path").and_then(|v| v.as_str()) else {
                continue;
            };
            let (_, _, enabled) = self.get_project_sync_membership(proj_path, &settings);
            if !enabled {
                continue;
            }
            let (did_merge, comps_changed, updated_proj) = self.import_project_manifest(proj_path);
            if did_merge {
                let name = updated_proj
                    .as_ref()
                    .and_then(|p| p.get("name"))
                    .and_then(|v| v.as_str())
                    .or_else(|| proj.get("name").and_then(|v| v.as_str()))
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        Path::new(proj_path)
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    });
                merged.push(MergedProjectEvent {
                    project_path: proj_path.to_string(),
                    name,
                    competitors_changed: comps_changed,
                });
            }
        }
        merged
    }

    pub fn scan_project_conflicts(&self, project_path: &str, project_name: &str) -> Vec<SyncthingConflictItem> {
        let root = Path::new(project_path);
        if project_path.is_empty() || !root.exists() {
            return Vec::new();
        }
        let mut rel_paths = Vec::new();
        for sub in ["docs", ".bas"] {
            let sub_dir = root.join(sub);
            if !sub_dir.exists() {
                continue;
            }
            for entry in walkdir::WalkDir::new(&sub_dir)
                .max_depth(8)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    let name = e.file_name().to_string_lossy();
                    name != ".git" && name != "node_modules"
                })
                .flatten()
            {
                if !entry.file_type().is_file() {
                    continue;
                }
                if let Ok(rel) = entry.path().strip_prefix(root) {
                    rel_paths.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }

        let display_name = if !project_name.is_empty() {
            project_name.to_string()
        } else {
            root.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        };

        find_sync_conflicts(&rel_paths)
            .into_iter()
            .map(|c| {
                let mut full = root.to_path_buf();
                for part in c.relative_path.split('/') {
                    full.push(part);
                }
                SyncthingConflictItem {
                    project_path: project_path.to_string(),
                    project_name: display_name.clone(),
                    relative_path: c.relative_path,
                    original_relative_path: c.original_relative_path,
                    full_path: full.to_string_lossy().into_owned(),
                    timestamp: c.timestamp,
                    device_prefix: c.device_prefix,
                    is_manifest_conflict: c.is_manifest_conflict,
                }
            })
            .collect()
    }

    pub fn discover_synced_projects(&self, settings: &AppSettings) -> Vec<SyncthingDiscoveredProject> {
        let root_str = settings.syncthing_root_path.trim();
        if root_str.is_empty() {
            return Vec::new();
        }
        let root = Path::new(root_str);
        let Ok(entries) = fs::read_dir(root) else {
            return Vec::new();
        };

        let existing = self.workspace_service.get_workspaces();
        let mut discovered = Vec::new();

        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if !ft.is_dir() {
                continue;
            }
            let folder_name = entry.file_name().to_string_lossy().into_owned();
            if folder_name.starts_with('.') {
                continue;
            }
            let full_path = entry.path();
            let already_tracked = existing.iter().any(|p| {
                p.get("path")
                    .and_then(|v| v.as_str())
                    .map(|pp| same_fs_path(Path::new(pp), &full_path))
                    .unwrap_or(false)
            });
            if already_tracked {
                continue;
            }

            let manifest_path = full_path.join(SYNCTHING_MANIFEST_REL_PATH);
            let docs_path = full_path.join("docs");
            let has_manifest = manifest_path.exists();
            let has_docs = docs_path.is_dir();
            if !has_manifest && !has_docs {
                continue;
            }

            let mut name = folder_name.clone();
            let mut competitor_count = 0usize;
            if has_manifest {
                if let Ok(raw) = fs::read_to_string(&manifest_path) {
                    if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
                        if let Some(n) = parsed
                            .get("project")
                            .and_then(|p| p.get("name"))
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            name = n.to_string();
                        }
                        if let Some(comps) = parsed.get("competitors").and_then(|v| v.as_array()) {
                            competitor_count = comps.len();
                        }
                    }
                }
            }

            discovered.push(SyncthingDiscoveredProject {
                path: full_path.to_string_lossy().into_owned(),
                folder_name,
                name,
                has_manifest,
                has_docs,
                competitor_count,
            });
        }

        discovered.sort_by(|a, b| a.name.cmp(&b.name));
        discovered
    }

    pub async fn get_state(&self) -> SyncthingState {
        let settings = self.workspace_service.get_settings();
        let root_path = settings.syncthing_root_path.trim().to_string();
        let folder_id = if settings.syncthing_folder_id.trim().is_empty() {
            DEFAULT_SYNCTHING_FOLDER_ID.to_string()
        } else {
            settings.syncthing_folder_id.trim().to_string()
        };
        let sync_mode = normalize_sync_mode(Some(&settings.syncthing_sync_mode)).to_string();

        let info = self.detect_installation(&settings).await;
        let mut running = false;
        let mut my_device_id = String::new();
        let mut folder_registered = false;
        let mut folder_state = "unknown".to_string();
        let mut folder_completion: i64 = 100;
        let mut need_bytes: u64 = 0;
        let mut need_items: u64 = 0;
        let mut last_error: Option<String> = None;
        let mut devices = Vec::new();

        if !info.api_url.is_empty() && !info.api_key.is_empty() {
            let (ok, data, err) = self
                .api_request(&info.api_url, &info.api_key, "/rest/system/status", "GET", None, 2500)
                .await;
            if ok {
                if let Some(id) = data
                    .as_ref()
                    .and_then(|d| d.get("myID"))
                    .and_then(|v| v.as_str())
                {
                    running = true;
                    my_device_id = id.to_string();
                    let enc_fid = percent_encode_component(&folder_id);
                    let folder_ep = format!("/rest/config/folders/{enc_fid}");
                    let db_ep = format!("/rest/db/status?folder={enc_fid}");
                    let (dev_res, conn_res, folder_res, db_res) = tokio::join!(
                        self.api_request(&info.api_url, &info.api_key, "/rest/config/devices", "GET", None, 5000),
                        self.api_request(&info.api_url, &info.api_key, "/rest/system/connections", "GET", None, 5000),
                        self.api_request(&info.api_url, &info.api_key, &folder_ep, "GET", None, 5000),
                        self.api_request(&info.api_url, &info.api_key, &db_ep, "GET", None, 5000),
                    );

                    let conn_map = conn_res
                        .1
                        .as_ref()
                        .and_then(|d| d.get("connections"))
                        .and_then(|v| v.as_object());
                    let folder_device_ids: HashSet<String> = folder_res
                        .1
                        .as_ref()
                        .and_then(|d| d.get("devices"))
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|d| d.get("deviceID").and_then(|v| v.as_str()).map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                    let selected_setting_ids: HashSet<String> =
                        settings.syncthing_device_ids.iter().cloned().collect();

                    if dev_res.0 {
                        if let Some(arr) = dev_res.1.as_ref().and_then(|v| v.as_array()) {
                            for dev in arr {
                                let Some(did) = dev.get("deviceID").and_then(|v| v.as_str()) else {
                                    continue;
                                };
                                if did == my_device_id {
                                    continue;
                                }
                                let conn = conn_map.and_then(|m| m.get(did));
                                let name = dev
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                                    .unwrap_or_else(|| did.chars().take(7).collect());
                                let connected = conn
                                    .and_then(|c| c.get("connected"))
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false);
                                let paused = dev.get("paused").and_then(|v| v.as_bool()).unwrap_or(false)
                                    || conn
                                        .and_then(|c| c.get("paused"))
                                        .and_then(|v| v.as_bool())
                                        .unwrap_or(false);
                                let selected = if folder_res.0 {
                                    folder_device_ids.contains(did)
                                } else {
                                    selected_setting_ids.contains(did)
                                };
                                let address = conn
                                    .and_then(|c| c.get("address"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                devices.push(SyncthingDeviceState {
                                    device_id: did.to_string(),
                                    name,
                                    connected,
                                    paused,
                                    selected,
                                    address,
                                });
                            }
                        }
                    }

                    if folder_res.0 && folder_res.1.is_some() {
                        folder_registered = true;
                    }
                    if db_res.0 {
                        if let Some(db) = db_res.1.as_ref() {
                            folder_state = db
                                .get("state")
                                .and_then(|v| v.as_str())
                                .unwrap_or("idle")
                                .to_string();
                            let global_bytes = db.get("globalBytes").and_then(|v| v.as_u64()).unwrap_or(0);
                            let in_sync_bytes = db.get("inSyncBytes").and_then(|v| v.as_u64()).unwrap_or(0);
                            need_bytes = db.get("needBytes").and_then(|v| v.as_u64()).unwrap_or(0);
                            need_items = db.get("needTotalItems").and_then(|v| v.as_u64()).unwrap_or(0);
                            folder_completion = if global_bytes > 0 {
                                (((in_sync_bytes as f64) / (global_bytes as f64)) * 100.0)
                                    .round()
                                    .clamp(0.0, 100.0) as i64
                            } else if need_bytes == 0 && need_items == 0 {
                                100
                            } else {
                                0
                            };
                        }
                    }
                }
            } else if info.installed {
                last_error = err;
            }
        }

        let workspaces = self.workspace_service.get_workspaces();
        let mut projects_map = HashMap::new();
        let mut total_conflicts = 0usize;

        for proj in workspaces {
            let Some(proj_path) = proj.get("path").and_then(|v| v.as_str()) else {
                continue;
            };
            let proj_name = proj
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    Path::new(proj_path)
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                });
            let (in_sync_root, folder_name, enabled) = self.get_project_sync_membership(proj_path, &settings);
            let conflicts = if in_sync_root {
                self.scan_project_conflicts(proj_path, &proj_name)
            } else {
                Vec::new()
            };
            let manifest_conflicts: Vec<SyncthingConflictItem> = conflicts
                .iter()
                .filter(|c| c.is_manifest_conflict)
                .cloned()
                .collect();
            total_conflicts += conflicts.len();

            let proj_state = if root_path.is_empty() {
                "unconfigured"
            } else if !in_sync_root {
                "outside-root"
            } else if !conflicts.is_empty() {
                "conflict"
            } else if !enabled {
                "paused"
            } else if !running {
                "offline"
            } else if matches!(
                folder_state.as_str(),
                "syncing" | "sync-preparing" | "scanning"
            ) || need_bytes > 0
                || need_items > 0
            {
                "syncing"
            } else {
                "synced"
            }
            .to_string();

            projects_map.insert(
                proj_path.to_string(),
                SyncthingProjectStatus {
                    project_path: proj_path.to_string(),
                    project_name: proj_name,
                    folder_name,
                    in_sync_root,
                    enabled,
                    state: proj_state,
                    completion: folder_completion,
                    conflicts,
                    manifest_conflicts,
                },
            );
        }

        let discovered_projects = self.discover_synced_projects(&settings);

        SyncthingState {
            installed: info.installed,
            running,
            binary_path: info.binary_path,
            version: info.version,
            config_path: info.config_path,
            api_url: info.api_url,
            my_device_id,
            root_path,
            folder_id,
            sync_mode,
            folder_registered,
            folder_state,
            folder_completion,
            need_bytes,
            need_items,
            devices,
            projects: projects_map,
            discovered_projects,
            total_conflicts,
            last_error,
        }
    }

    async fn emit_state_updated(&self, merged_projects: Vec<MergedProjectEvent>) -> SyncthingState {
        let state = self.get_state().await;
        let cb = self.on_state_updated.read().unwrap().clone();
        if let Some(f) = cb {
            f(json!({
                "state": state,
                "mergedProjects": merged_projects,
            }));
        }
        state
    }

    async fn rescan_internal(&self, settings: &AppSettings, sub_folder: Option<&str>) -> (bool, Option<String>) {
        let folder_id = if settings.syncthing_folder_id.trim().is_empty() {
            DEFAULT_SYNCTHING_FOLDER_ID.to_string()
        } else {
            settings.syncthing_folder_id.trim().to_string()
        };
        let info = self.detect_installation(settings).await;
        if info.api_url.is_empty() || info.api_key.is_empty() {
            return (false, Some("Syncthing API unavailable".into()));
        }
        let sub_param = sub_folder
            .map(|s| format!("&sub={}", percent_encode_component(s)))
            .unwrap_or_default();
        let endpoint = format!(
            "/rest/db/scan?folder={}{sub_param}",
            percent_encode_component(&folder_id)
        );
        let (ok, _, err) = self
            .api_request(&info.api_url, &info.api_key, &endpoint, "POST", None, 5000)
            .await;
        (ok, err)
    }

    pub async fn configure_root(&self, opts: ConfigureRootOpts) -> Value {
        let current = self.workspace_service.get_settings();
        let mut next_val = serde_json::to_value(&current).unwrap_or_else(|_| json!({}));
        if let Some(obj) = next_val.as_object_mut() {
            if let Some(v) = opts.root_path { obj.insert("syncthingRootPath".into(), Value::String(v)); }
            if let Some(v) = opts.folder_id { obj.insert("syncthingFolderId".into(), Value::String(v)); }
            if let Some(v) = opts.sync_mode { obj.insert("syncthingSyncMode".into(), Value::String(v)); }
            if let Some(v) = opts.device_ids {
                obj.insert("syncthingDeviceIds".into(), Value::Array(v.into_iter().map(Value::String).collect()));
            }
            if let Some(v) = opts.syncthing_path { obj.insert("syncthingPath".into(), Value::String(v)); }
            if let Some(v) = opts.syncthing_api_url { obj.insert("syncthingApiUrl".into(), Value::String(v)); }
        }
        let next_settings = self.workspace_service.update_settings(&next_val);
        let root_path = next_settings.syncthing_root_path.trim().to_string();
        let folder_id = next_settings.syncthing_folder_id.clone();
        let mut merged_projects = Vec::new();

        if !root_path.is_empty() {
            if let Err(err) = self.write_ignore_files(&next_settings) {
                let state = self.emit_state_updated(Vec::new()).await;
                return json!({ "success": false, "state": state, "error": err });
            }

            let info = self.detect_installation(&next_settings).await;
            if !info.api_url.is_empty() && !info.api_key.is_empty() {
                let (ok, status_data, _) = self
                    .api_request(&info.api_url, &info.api_key, "/rest/system/status", "GET", None, 2500)
                    .await;
                if ok {
                    if let Some(my_id) = status_data.as_ref().and_then(|d| d.get("myID")).and_then(|v| v.as_str()) {
                        let enc_fid = percent_encode_component(&folder_id);
                        let (ex_ok, ex_data, _) = self
                            .api_request(&info.api_url, &info.api_key, &format!("/rest/config/folders/{enc_fid}"), "GET", None, 5000)
                            .await;
                        let mut payload = if ex_ok && ex_data.is_some() {
                            ex_data.unwrap()
                        } else {
                            let (def_ok, def_data, _) = self
                                .api_request(&info.api_url, &info.api_key, "/rest/config/defaults/folder", "GET", None, 5000)
                                .await;
                            if def_ok && def_data.is_some() { def_data.unwrap() } else { json!({}) }
                        };

                        let mut existing_dev_map: HashMap<String, Value> = HashMap::new();
                        if let Some(arr) = payload.get("devices").and_then(|v| v.as_array()) {
                            for d in arr {
                                if let Some(did) = d.get("deviceID").and_then(|v| v.as_str()) {
                                    existing_dev_map.insert(did.to_string(), d.clone());
                                }
                            }
                        }

                        let mut selected_ids: Vec<String> = vec![my_id.to_string()];
                        for id in &next_settings.syncthing_device_ids {
                            if !selected_ids.contains(id) {
                                selected_ids.push(id.clone());
                            }
                        }
                        let devices_list: Vec<Value> = selected_ids
                            .into_iter()
                            .map(|id| {
                                if let Some(mut prev) = existing_dev_map.remove(&id) {
                                    prev["deviceID"] = Value::String(id);
                                    prev
                                } else {
                                    json!({ "deviceID": id, "introducedBy": "" })
                                }
                            })
                            .collect();

                        if !payload.is_object() {
                            payload = Value::Object(Map::new());
                        }
                        let obj = payload.as_object_mut().unwrap();
                        obj.insert("id".into(), Value::String(folder_id.clone()));
                        if obj.get("label").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
                            obj.insert("label".into(), Value::String("BA Space Projects".into()));
                        }
                        obj.insert("path".into(), Value::String(root_path.clone()));
                        obj.insert("type".into(), Value::String("sendreceive".into()));
                        obj.insert("fsWatcherEnabled".into(), Value::Bool(true));
                        obj.insert("paused".into(), Value::Bool(false));
                        obj.insert("devices".into(), Value::Array(devices_list));

                        let (put_ok, _, put_err) = self
                            .api_request(
                                &info.api_url,
                                &info.api_key,
                                &format!("/rest/config/folders/{enc_fid}"),
                                "PUT",
                                Some(&payload),
                                5000,
                            )
                            .await;
                        if !put_ok {
                            let state = self.emit_state_updated(Vec::new()).await;
                            return json!({
                                "success": false,
                                "state": state,
                                "error": put_err.unwrap_or_else(|| "Failed to configure Syncthing folder".into())
                            });
                        }
                    }
                }
            }

            merged_projects = self.import_all_synced_projects();
            for p in self.workspace_service.get_workspaces() {
                if let Some(pp) = p.get("path").and_then(|v| v.as_str()) {
                    let (_, _, enabled) = self.get_project_sync_membership(pp, &next_settings);
                    if enabled && !Path::new(pp).join(SYNCTHING_MANIFEST_REL_PATH).exists() {
                        self.export_project_manifest(pp);
                    }
                }
            }
            let _ = self.rescan_internal(&next_settings, None).await;
        }

        let state = self.emit_state_updated(merged_projects).await;
        json!({ "success": true, "state": state })
    }

    pub async fn toggle_project(&self, opts: ToggleProjectOpts) -> Value {
        let settings = self.workspace_service.get_settings();
        let root_path = settings.syncthing_root_path.trim().to_string();
        if root_path.is_empty() {
            return json!({
                "success": false,
                "error": "Configure a Projects Parent Folder in Settings → Project Sync first."
            });
        }
        let Some(folder_name) = get_project_folder_in_sync_root(&root_path, &opts.project_path, IS_WIN) else {
            return json!({
                "success": false,
                "error": "Project folder must be a direct child of the configured Sync Root folder."
            });
        };

        let mut filtered: Vec<String> = settings
            .syncthing_enabled_projects
            .iter()
            .filter(|name| {
                if IS_WIN {
                    !name.eq_ignore_ascii_case(&folder_name)
                } else {
                    *name != &folder_name
                }
            })
            .cloned()
            .collect();
        if opts.enabled {
            filtered.push(folder_name.clone());
        }

        let mut next_val = serde_json::to_value(&settings).unwrap_or_else(|_| json!({}));
        next_val["syncthingEnabledProjects"] = Value::Array(filtered.into_iter().map(Value::String).collect());
        let next_settings = self.workspace_service.update_settings(&next_val);
        let _ = self.write_ignore_files(&next_settings);

        let mut merged_projects = Vec::new();
        if opts.enabled {
            let manifest_path = Path::new(&opts.project_path).join(SYNCTHING_MANIFEST_REL_PATH);
            if manifest_path.exists() {
                let (merged, comps_changed, proj) = self.import_project_manifest(&opts.project_path);
                if merged {
                    let name = proj
                        .as_ref()
                        .and_then(|p| p.get("name"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| folder_name.clone());
                    merged_projects.push(MergedProjectEvent {
                        project_path: opts.project_path.clone(),
                        name,
                        competitors_changed: comps_changed,
                    });
                }
            } else {
                self.export_project_manifest(&opts.project_path);
            }
        }

        let _ = self.rescan_internal(&next_settings, Some(&folder_name)).await;
        let state = self.emit_state_updated(merged_projects).await;
        json!({ "success": true, "state": state })
    }

    pub async fn rescan(&self, project_path: Option<&str>) -> Value {
        let settings = self.workspace_service.get_settings();
        let sub_folder = project_path
            .filter(|s| !s.is_empty() && !settings.syncthing_root_path.trim().is_empty())
            .and_then(|pp| get_project_folder_in_sync_root(&settings.syncthing_root_path, pp, IS_WIN));
        let (ok, err) = self.rescan_internal(&settings, sub_folder.as_deref()).await;
        let merged = self.import_all_synced_projects();
        let state = self.emit_state_updated(merged).await;
        if ok {
            json!({ "success": true, "state": state })
        } else {
            json!({
                "success": false,
                "state": state,
                "error": err.unwrap_or_else(|| "Failed to trigger Syncthing scan".into())
            })
        }
    }

    pub async fn start_daemon(&self) -> Value {
        let settings = self.workspace_service.get_settings();
        let initial = self.detect_installation(&settings).await;
        if !initial.api_url.is_empty() && !initial.api_key.is_empty() {
            let (ok, _, _) = self
                .api_request(&initial.api_url, &initial.api_key, "/rest/system/status", "GET", None, 1500)
                .await;
            if ok {
                let state = self.emit_state_updated(Vec::new()).await;
                return json!({ "success": true, "state": state });
            }
        }

        let Some(exe) = self.resolve_binary_path(Some(&settings.syncthing_path)) else {
            return json!({
                "success": false,
                "error": "Syncthing executable not found. Install Syncthing or set its path in Settings."
            });
        };

        let launch = build_launch(&exe, &["serve".into(), "--no-browser".into()]);
        if let Err(err) = spawn_detached(&launch, None, true) {
            return json!({ "success": false, "error": err });
        }

        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(400)).await;
            let probe = self.detect_installation(&settings).await;
            if !probe.api_url.is_empty() && !probe.api_key.is_empty() {
                let (ok, _, _) = self
                    .api_request(&probe.api_url, &probe.api_key, "/rest/system/status", "GET", None, 1200)
                    .await;
                if ok {
                    self.wake_notify.notify_one();
                    let state = self.emit_state_updated(Vec::new()).await;
                    return json!({ "success": true, "state": state });
                }
            }
        }

        let state = self.emit_state_updated(Vec::new()).await;
        if state.running {
            json!({ "success": true, "state": state })
        } else {
            json!({
                "success": false,
                "state": state,
                "error": "Syncthing was launched, but its API did not respond within 6s."
            })
        }
    }

    pub async fn open_web_ui(&self) -> Value {
        let settings = self.workspace_service.get_settings();
        let info = self.detect_installation(&settings).await;
        let url = if info.api_url.is_empty() {
            "http://127.0.0.1:8384".to_string()
        } else {
            info.api_url
        };
        match open_external_url(&url, false) {
            Ok(()) => json!({ "success": true }),
            Err(e) => json!({ "success": false, "error": e }),
        }
    }

    pub async fn resolve_conflict(&self, opts: ResolveConflictOpts) -> Value {
        if opts.project_path.is_empty() || opts.conflict_relative_path.is_empty() {
            return json!({ "success": false, "error": "Missing project path or conflict file path" });
        }
        let Some(parsed) = parse_sync_conflict_file(&opts.conflict_relative_path) else {
            return json!({ "success": false, "error": "Invalid Syncthing conflict file path" });
        };

        let resolved_root = lexically_clean(Path::new(&opts.project_path));
        let mut full_path = resolved_root.clone();
        for seg in parsed.relative_path.split('/') {
            full_path.push(seg);
        }
        full_path = lexically_clean(&full_path);

        let mut original_full = resolved_root.clone();
        for seg in parsed.original_relative_path.split('/') {
            original_full.push(seg);
        }
        original_full = lexically_clean(&original_full);

        if !full_path.starts_with(&resolved_root) || !original_full.starts_with(&resolved_root) {
            return json!({ "success": false, "error": "Refusing to access path outside project folder" });
        }
        if !full_path.exists() {
            let state = self.emit_state_updated(Vec::new()).await;
            return json!({ "success": false, "state": state, "error": "Conflict file no longer exists on disk" });
        }

        let settings = self.workspace_service.get_settings();
        let sub = get_project_folder_in_sync_root(&settings.syncthing_root_path, &opts.project_path, IS_WIN);

        match opts.resolution.as_str() {
            "reveal" => match reveal_in_file_manager(&full_path) {
                Ok(()) => json!({ "success": true }),
                Err(e) => json!({ "success": false, "error": e }),
            },
            "keep-mine" => {
                if let Err(e) = fs::remove_file(&full_path) {
                    return json!({ "success": false, "error": e.to_string() });
                }
                let _ = self.rescan_internal(&settings, sub.as_deref()).await;
                let state = self.emit_state_updated(Vec::new()).await;
                json!({ "success": true, "state": state })
            }
            "use-remote" => {
                if let Some(parent) = original_full.parent() {
                    if let Err(e) = fs::create_dir_all(parent) {
                        return json!({ "success": false, "error": e.to_string() });
                    }
                }
                if let Err(e) = fs::copy(&full_path, &original_full) {
                    return json!({ "success": false, "error": e.to_string() });
                }
                if let Err(e) = fs::remove_file(&full_path) {
                    return json!({ "success": false, "error": e.to_string() });
                }
                let mut merged_projects = Vec::new();
                if parsed.is_manifest_conflict {
                    let (merged, comps_changed, proj) = self.import_project_manifest(&opts.project_path);
                    if merged {
                        let name = proj
                            .as_ref()
                            .and_then(|p| p.get("name"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                            .unwrap_or_else(|| {
                                resolved_root
                                    .file_name()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default()
                            });
                        merged_projects.push(MergedProjectEvent {
                            project_path: opts.project_path.clone(),
                            name,
                            competitors_changed: comps_changed,
                        });
                    }
                }
                let _ = self.rescan_internal(&settings, sub.as_deref()).await;
                let state = self.emit_state_updated(merged_projects).await;
                json!({ "success": true, "state": state })
            }
            other => json!({ "success": false, "error": format!("Unsupported resolution action: {other}") }),
        }
    }

    pub async fn import_discovered_project(&self, project_path: &str) -> Value {
        if project_path.is_empty() || !Path::new(project_path).exists() {
            return json!({ "success": false, "error": "Project folder does not exist" });
        }
        let settings = self.workspace_service.get_settings();
        let Some(folder_name) = get_project_folder_in_sync_root(&settings.syncthing_root_path, project_path, IS_WIN) else {
            return json!({ "success": false, "error": "Folder is not inside the configured Sync Root" });
        };

        let added = self.workspace_service.add_project(project_path);
        if added.get("error").is_some()
            && !self
                .workspace_service
                .get_workspaces()
                .iter()
                .any(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
        {
            return json!({ "success": false, "error": added["error"] });
        }

        if normalize_sync_mode(Some(&settings.syncthing_sync_mode)) == "selected" {
            let already = settings.syncthing_enabled_projects.iter().any(|n| {
                if IS_WIN { n.eq_ignore_ascii_case(&folder_name) } else { n == &folder_name }
            });
            if !already {
                let mut next_list = settings.syncthing_enabled_projects.clone();
                next_list.push(folder_name.clone());
                let mut next_val = serde_json::to_value(&settings).unwrap_or_else(|_| json!({}));
                next_val["syncthingEnabledProjects"] = Value::Array(next_list.into_iter().map(Value::String).collect());
                let next_settings = self.workspace_service.update_settings(&next_val);
                let _ = self.write_ignore_files(&next_settings);
            }
        }

        let (merged, comps_changed, proj) = self.import_project_manifest(project_path);
        let merged_projects = if merged {
            let name = proj
                .as_ref()
                .and_then(|p| p.get("name"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| folder_name.clone());
            vec![MergedProjectEvent {
                project_path: project_path.to_string(),
                name,
                competitors_changed: comps_changed,
            }]
        } else {
            Vec::new()
        };

        let latest_settings = self.workspace_service.get_settings();
        let _ = self.rescan_internal(&latest_settings, Some(&folder_name)).await;
        let state = self.emit_state_updated(merged_projects).await;
        let project = self
            .workspace_service
            .get_workspaces()
            .into_iter()
            .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            .unwrap_or(added);
        json!({ "success": true, "project": project, "state": state })
    }

    pub fn on_local_project_changed(self: &Arc<Self>, project_path: &str) {
        if self.export_project_manifest(project_path) {
            let svc = self.clone();
            let pp = project_path.to_string();
            tauri::async_runtime::spawn(async move {
                let _ = svc.rescan(Some(&pp)).await;
            });
        }
    }

    pub fn start(self: &Arc<Self>) {
        if self.running_loop.swap(true, Ordering::SeqCst) {
            return;
        }
        let token = CancellationToken::new();
        *self.cancel_token.write().unwrap() = token.clone();
        let svc = self.clone();
        tauri::async_runtime::spawn(async move {
            svc.event_poll_loop(token).await;
        });
    }

    pub fn stop(&self) {
        self.running_loop.store(false, Ordering::SeqCst);
        self.cancel_token.read().unwrap().cancel();
        self.wake_notify.notify_waiters();
    }

    async fn sleep_or_wake(&self, token: &CancellationToken, dur: Duration) {
        tokio::select! {
            _ = token.cancelled() => {}
            _ = self.wake_notify.notified() => {}
            _ = tokio::time::sleep(dur) => {}
        }
    }

    async fn event_poll_loop(&self, token: CancellationToken) {
        while self.running_loop.load(Ordering::SeqCst) && !token.is_cancelled() {
            let settings = self.workspace_service.get_settings();
            let info = self.detect_installation(&settings).await;
            if info.api_url.is_empty() || info.api_key.is_empty() {
                self.sleep_or_wake(&token, Duration::from_secs(5)).await;
                continue;
            }

            if self.last_event_id.load(Ordering::SeqCst) == 0 {
                let (ok, data, _) = self
                    .api_request(&info.api_url, &info.api_key, "/rest/events?since=0&timeout=1", "GET", None, 3000)
                    .await;
                if !ok {
                    self.sleep_or_wake(&token, Duration::from_secs(5)).await;
                    continue;
                }
                if let Some(max_id) = data
                    .as_ref()
                    .and_then(|v| v.as_array())
                    .and_then(|arr| arr.last())
                    .and_then(|ev| ev.get("id"))
                    .and_then(|v| v.as_u64())
                {
                    self.last_event_id.store(max_id, Ordering::SeqCst);
                }
            }

            let since = self.last_event_id.load(Ordering::SeqCst);
            let endpoint = format!(
                "/rest/events?since={since}&events=StateChanged,FolderCompletion,ItemFinished&timeout=50"
            );
            let events_res = tokio::select! {
                _ = token.cancelled() => break,
                res = self.api_request(&info.api_url, &info.api_key, &endpoint, "GET", None, 55000) => res,
            };

            if !self.running_loop.load(Ordering::SeqCst) || token.is_cancelled() {
                break;
            }

            if !events_res.0 {
                self.sleep_or_wake(&token, Duration::from_secs(5)).await;
                continue;
            }

            let Some(events) = events_res.1.as_ref().and_then(|v| v.as_array()) else {
                continue;
            };
            if events.is_empty() {
                continue;
            }
            if let Some(max_id) = events.last().and_then(|ev| ev.get("id")).and_then(|v| v.as_u64()) {
                self.last_event_id.store(max_id, Ordering::SeqCst);
            }

            let should_import = events.iter().any(|ev| {
                let ev_type = ev.get("type").and_then(|v| v.as_str()).unwrap_or("");
                match ev_type {
                    "ItemFinished" => {
                        let item = ev
                            .get("data")
                            .and_then(|d| d.get("item"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .replace('\\', "/");
                        item.ends_with(SYNCTHING_MANIFEST_REL_PATH) || item.contains(".sync-conflict-")
                    }
                    "StateChanged" => {
                        let to = ev.get("data").and_then(|d| d.get("to")).and_then(|v| v.as_str()).unwrap_or("");
                        to == "idle" || to == "syncing"
                    }
                    "FolderCompletion" => true,
                    _ => false,
                }
            });

            let merged = if should_import {
                self.import_all_synced_projects()
            } else {
                Vec::new()
            };
            let _ = self.emit_state_updated(merged).await;
        }
    }
}
