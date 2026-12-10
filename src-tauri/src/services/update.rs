use chrono::Utc;
use futures_util::StreamExt;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, RwLock};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::domain::update::{
    current_node_arch, current_node_platform, extract_tag_from_release_url,
    parse_expanded_assets_html, parse_github_release, parse_releases_atom_entry,
    percent_encode_component, AppReleaseAsset, AppReleaseInfo, DEFAULT_GITHUB_OWNER,
    DEFAULT_GITHUB_REPO,
};
use crate::platform::{
    open_external_url, open_path_in_os, reveal_in_file_manager, spawn_detached, LaunchSpec,
    IS_MAC, IS_WIN,
};

pub type UpdateStateCallback = Arc<dyn Fn(AppUpdateState) + Send + Sync>;

static RE_SEG_CLEAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-zA-Z0-9._-]").unwrap());
static RE_FNAME_CLEAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[<>:"/\\|?*\x00-\x1f]"#).unwrap());

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u32,
    pub bytes_per_second: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateState {
    pub status: String,
    pub current_version: String,
    pub repo_owner: String,
    pub repo_repo: String,
    pub last_checked_at: Option<String>,
    pub release: Option<AppReleaseInfo>,
    pub selected_asset_name: Option<String>,
    pub download_progress: Option<AppUpdateProgress>,
    pub downloaded_file_path: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedApiRelease {
    etag: String,
    #[serde(rename = "rawRelease")]
    raw_release: Value,
}

pub struct UpdateService {
    current_version: String,
    repo_owner: String,
    repo_repo: String,
    updates_dir: PathBuf,
    http: reqwest::Client,
    state: RwLock<AppUpdateState>,
    on_state_changed: RwLock<Option<UpdateStateCallback>>,
    checking_lock: tokio::sync::Mutex<()>,
    download_cancel: RwLock<Option<CancellationToken>>,
}

fn sanitize_segment(value: &str) -> String {
    let cleaned = RE_SEG_CLEAN.replace_all(value, "_");
    let stripped = cleaned.trim_start_matches('.');
    if stripped.is_empty() {
        "unknown".to_string()
    } else {
        stripped.to_string()
    }
}

fn sanitize_file_name(value: &str) -> String {
    let base = Path::new(value)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cleaned = RE_FNAME_CLEAN.replace_all(&base, "_").into_owned();
    if cleaned.is_empty() {
        "update-installer".to_string()
    } else {
        cleaned
    }
}

impl UpdateService {
    pub fn new(current_version: String, updates_dir: PathBuf) -> Self {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let initial = AppUpdateState {
            status: "idle".to_string(),
            current_version: current_version.clone(),
            repo_owner: DEFAULT_GITHUB_OWNER.to_string(),
            repo_repo: DEFAULT_GITHUB_REPO.to_string(),
            last_checked_at: None,
            release: None,
            selected_asset_name: None,
            download_progress: None,
            downloaded_file_path: None,
            error: None,
        };

        Self {
            current_version,
            repo_owner: DEFAULT_GITHUB_OWNER.to_string(),
            repo_repo: DEFAULT_GITHUB_REPO.to_string(),
            updates_dir,
            http,
            state: RwLock::new(initial),
            on_state_changed: RwLock::new(None),
            checking_lock: tokio::sync::Mutex::new(()),
            download_cancel: RwLock::new(None),
        }
    }

    pub fn set_on_state_changed(&self, cb: UpdateStateCallback) {
        *self.on_state_changed.write().unwrap() = Some(cb);
    }

    pub fn get_state(&self) -> AppUpdateState {
        self.state.read().unwrap().clone()
    }

    fn emit_state(&self) {
        let snapshot = self.get_state();
        let cb = self.on_state_changed.read().unwrap().clone();
        if let Some(f) = cb {
            f(snapshot);
        }
    }

    fn asset_target_path(&self, tag_name: &str, asset_name: &str) -> PathBuf {
        self.updates_dir
            .join(sanitize_segment(tag_name))
            .join(sanitize_file_name(asset_name))
    }

    fn is_asset_already_downloaded(target: &Path, expected_size: u64, size_approx: bool) -> bool {
        let Ok(meta) = fs::metadata(target) else {
            return false;
        };
        if !meta.is_file() || meta.len() == 0 {
            return false;
        }
        if !size_approx && expected_size > 0 && meta.len() != expected_size {
            return false;
        }
        true
    }

    fn cache_path(&self) -> PathBuf {
        self.updates_dir.join("release-cache.json")
    }

    fn read_api_cache(&self) -> Option<CachedApiRelease> {
        let raw = fs::read_to_string(self.cache_path()).ok()?;
        let parsed: CachedApiRelease = serde_json::from_str(&raw).ok()?;
        (!parsed.etag.is_empty() && parsed.raw_release.is_object()).then_some(parsed)
    }

    fn write_api_cache(&self, etag: &str, raw_release: &Value) {
        if etag.is_empty() {
            return;
        }
        let _ = fs::create_dir_all(&self.updates_dir);
        let entry = CachedApiRelease {
            etag: etag.to_string(),
            raw_release: raw_release.clone(),
        };
        if let Ok(s) = serde_json::to_string(&entry) {
            let _ = fs::write(self.cache_path(), s);
        }
    }

    async fn fetch_latest_release_from_web(&self) -> Result<Option<Value>, String> {
        let repo_base = format!(
            "https://github.com/{}/{}",
            percent_encode_component(&self.repo_owner),
            percent_encode_component(&self.repo_repo)
        );
        let ua = format!("BA-Space/{}", self.current_version);
        let resp = self
            .http
            .get(format!("{repo_base}/releases/latest"))
            .timeout(Duration::from_secs(12))
            .header("Accept", "application/json")
            .header("User-Agent", &ua)
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(format!("GitHub returned HTTP {}", resp.status().as_u16()));
        }

        let final_url = resp.url().to_string();
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();

        let mut tag_name = String::new();
        if content_type.contains("application/json") {
            if let Ok(v) = resp.json::<Value>().await {
                if let Some(t) = v.get("tag_name").and_then(|x| x.as_str()) {
                    tag_name = t.trim().to_string();
                }
            }
        }
        if tag_name.is_empty() {
            tag_name = extract_tag_from_release_url(&final_url);
        }
        if tag_name.is_empty() {
            return Ok(None);
        }

        let enc_tag = percent_encode_component(&tag_name);
        let (assets_res, atom_res) = tokio::join!(
            self.http
                .get(format!("{repo_base}/releases/expanded_assets/{enc_tag}"))
                .timeout(Duration::from_secs(10))
                .header("Accept", "text/html")
                .header("User-Agent", &ua)
                .send(),
            self.http
                .get(format!("{repo_base}/releases.atom"))
                .timeout(Duration::from_secs(10))
                .header("Accept", "application/atom+xml,application/xml,text/xml")
                .header("User-Agent", &ua)
                .send(),
        );

        let mut assets: Vec<AppReleaseAsset> = Vec::new();
        if let Ok(r) = assets_res {
            if r.status().is_success() {
                if let Ok(html) = r.text().await {
                    assets = parse_expanded_assets_html(&html, &self.repo_owner, &self.repo_repo, &tag_name);
                }
            }
        }

        let mut atom_entry = None;
        if let Ok(r) = atom_res {
            if r.status().is_success() {
                if let Ok(xml) = r.text().await {
                    atom_entry = parse_releases_atom_entry(&xml, &tag_name);
                }
            }
        }

        Ok(Some(json!({
            "tag_name": tag_name,
            "name": atom_entry.as_ref().map(|e| e.name.as_str()).unwrap_or(&tag_name),
            "body": atom_entry.as_ref().map(|e| e.body.as_str()).unwrap_or(""),
            "html_url": format!("{repo_base}/releases/tag/{enc_tag}"),
            "published_at": atom_entry.as_ref().map(|e| e.published_at.as_str()).unwrap_or(""),
            "assets": assets,
        })))
    }

    async fn fetch_latest_release_from_api(&self) -> Result<Option<Value>, String> {
        let cached = self.read_api_cache();
        let api_url = format!(
            "https://api.github.com/repos/{}/{}/releases/latest",
            percent_encode_component(&self.repo_owner),
            percent_encode_component(&self.repo_repo)
        );
        let mut req = self
            .http
            .get(&api_url)
            .timeout(Duration::from_secs(12))
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", format!("BA-Space/{}", self.current_version))
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(ref c) = cached {
            req = req.header("If-None-Match", &c.etag);
        }

        let resp = req.send().await.map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        if status == 304 {
            if let Some(c) = cached {
                return Ok(Some(c.raw_release));
            }
        }
        if status == 404 {
            return Ok(None);
        }
        if status == 403 || status == 429 {
            if let Some(c) = cached {
                return Ok(Some(c.raw_release));
            }
            let remaining = resp
                .headers()
                .get("x-ratelimit-remaining")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if remaining == "0" || status == 429 {
                return Err("GitHub API rate limit exceeded. Please try again later.".into());
            }
            return Err(format!("GitHub returned HTTP {status}"));
        }
        if !resp.status().is_success() {
            return Err(format!("GitHub returned HTTP {status}"));
        }

        let etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let raw: Value = resp.json().await.map_err(|e| e.to_string())?;
        if let Some(et) = etag {
            self.write_api_cache(&et, &raw);
        }
        Ok(Some(raw))
    }

    pub async fn check_for_updates(&self) -> AppUpdateState {
        let _guard = self.checking_lock.lock().await;
        if self.get_state().status == "downloading" {
            return self.get_state();
        }

        {
            let mut s = self.state.write().unwrap();
            s.status = "checking".to_string();
            s.error = None;
        }
        self.emit_state();

        let mut raw: Option<Value> = None;
        let mut web_err: Option<String> = None;
        match self.fetch_latest_release_from_web().await {
            Ok(v) => raw = v,
            Err(e) => web_err = Some(e),
        }

        let needs_api_fallback = web_err.is_some()
            || raw
                .as_ref()
                .map(|r| {
                    r.get("assets")
                        .and_then(|a| a.as_array())
                        .map(|a| a.is_empty())
                        .unwrap_or(true)
                })
                .unwrap_or(false);

        if needs_api_fallback {
            match self.fetch_latest_release_from_api().await {
                Ok(api_raw) => {
                    if api_raw.is_some() || web_err.is_some() {
                        raw = api_raw;
                    }
                }
                Err(api_err) => {
                    if raw.is_none() {
                        let msg = web_err.unwrap_or(api_err);
                        let mut s = self.state.write().unwrap();
                        s.status = "error".to_string();
                        s.last_checked_at = Some(Utc::now().to_rfc3339());
                        s.error = Some(msg);
                        drop(s);
                        self.emit_state();
                        return self.get_state();
                    }
                }
            }
        }

        let now_iso = Utc::now().to_rfc3339();
        let Some(raw_release) = raw else {
            let mut s = self.state.write().unwrap();
            s.status = "up-to-date".to_string();
            s.last_checked_at = Some(now_iso);
            s.release = None;
            s.selected_asset_name = None;
            s.downloaded_file_path = None;
            s.download_progress = None;
            s.error = None;
            drop(s);
            self.emit_state();
            return self.get_state();
        };

        let parsed = parse_github_release(
            &raw_release,
            &self.current_version,
            current_node_platform(),
            current_node_arch(),
        );

        if !parsed.update_available {
            let selected = parsed
                .recommended_asset
                .as_ref()
                .or_else(|| parsed.assets.first())
                .map(|a| a.name.clone());
            let mut s = self.state.write().unwrap();
            s.status = "up-to-date".to_string();
            s.last_checked_at = Some(now_iso);
            s.release = Some(parsed);
            s.selected_asset_name = selected;
            s.downloaded_file_path = None;
            s.download_progress = None;
            s.error = None;
            drop(s);
            self.emit_state();
            return self.get_state();
        }

        let prev_selected = self.get_state().selected_asset_name;
        let selected_name = prev_selected
            .filter(|name| parsed.assets.iter().any(|a| &a.name == name))
            .or_else(|| parsed.recommended_asset.as_ref().map(|a| a.name.clone()))
            .or_else(|| parsed.assets.first().map(|a| a.name.clone()));

        let selected_asset = selected_name
            .as_deref()
            .and_then(|name| parsed.assets.iter().find(|a| a.name == name));
        let target_path = selected_name
            .as_deref()
            .map(|name| self.asset_target_path(&parsed.tag_name, name));
        let already = target_path
            .as_ref()
            .zip(selected_asset)
            .map(|(tp, a)| Self::is_asset_already_downloaded(tp, a.size, a.size_approximate))
            .unwrap_or(false);

        let dl_size = if already {
            target_path
                .as_ref()
                .and_then(|tp| fs::metadata(tp).ok())
                .map(|m| m.len())
                .unwrap_or(0)
        } else {
            0
        };

        {
            let mut s = self.state.write().unwrap();
            s.status = if already { "downloaded" } else { "available" }.to_string();
            s.last_checked_at = Some(now_iso);
            s.release = Some(parsed);
            s.selected_asset_name = selected_name;
            s.downloaded_file_path = if already {
                target_path.map(|p| p.to_string_lossy().into_owned())
            } else {
                None
            };
            s.download_progress = if already {
                Some(AppUpdateProgress {
                    downloaded_bytes: dl_size,
                    total_bytes: dl_size,
                    percent: 100,
                    bytes_per_second: 0,
                })
            } else {
                None
            };
            s.error = None;
        }
        self.emit_state();
        self.get_state()
    }

    pub async fn download_update(&self, asset_name: Option<&str>) -> Value {
        let cur_state = self.get_state();
        let Some(release) = cur_state.release else {
            return json!({
                "success": false,
                "state": cur_state,
                "error": "No release information loaded."
            });
        };

        let desired = asset_name
            .map(str::to_string)
            .or(cur_state.selected_asset_name.clone())
            .or_else(|| release.recommended_asset.as_ref().map(|a| a.name.clone()))
            .unwrap_or_default();

        let Some(asset) = release
            .assets
            .iter()
            .find(|a| a.name == desired)
            .or(release.recommended_asset.as_ref())
            .or_else(|| release.assets.first())
            .cloned()
        else {
            return json!({
                "success": false,
                "state": self.get_state(),
                "error": "No downloadable installer asset found for this release."
            });
        };

        let expected_prefix = format!(
            "https://github.com/{}/{}/releases/download/",
            self.repo_owner, self.repo_repo
        );
        if !asset.download_url.starts_with(&expected_prefix) {
            return json!({
                "success": false,
                "state": self.get_state(),
                "error": "Untrusted release asset download URL."
            });
        }

        let target_path = self.asset_target_path(&release.tag_name, &asset.name);
        if let Some(parent) = target_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        if Self::is_asset_already_downloaded(&target_path, asset.size, asset.size_approximate) {
            let actual_size = fs::metadata(&target_path).map(|m| m.len()).unwrap_or(0);
            let tp_str = target_path.to_string_lossy().into_owned();
            {
                let mut s = self.state.write().unwrap();
                s.status = "downloaded".to_string();
                s.selected_asset_name = Some(asset.name.clone());
                s.downloaded_file_path = Some(tp_str.clone());
                s.download_progress = Some(AppUpdateProgress {
                    downloaded_bytes: actual_size,
                    total_bytes: actual_size,
                    percent: 100,
                    bytes_per_second: 0,
                });
                s.error = None;
            }
            self.emit_state();
            return json!({ "success": true, "state": self.get_state(), "filePath": tp_str });
        }

        // Cancel any previous download
        if let Some(prev) = self.download_cancel.write().unwrap().take() {
            prev.cancel();
        }
        let token = CancellationToken::new();
        *self.download_cancel.write().unwrap() = Some(token.clone());

        let part_path = PathBuf::from(format!("{}.part", target_path.display()));
        let _ = fs::remove_file(&part_path);

        {
            let mut s = self.state.write().unwrap();
            s.status = "downloading".to_string();
            s.selected_asset_name = Some(asset.name.clone());
            s.downloaded_file_path = None;
            s.error = None;
            s.download_progress = Some(AppUpdateProgress {
                downloaded_bytes: 0,
                total_bytes: asset.size,
                percent: 0,
                bytes_per_second: 0,
            });
        }
        self.emit_state();

        let dl_result: Result<PathBuf, (bool, String)> = async {
            let resp = tokio::select! {
                _ = token.cancelled() => return Err((true, "Download canceled".into())),
                r = self.http
                    .get(&asset.download_url)
                    .header("User-Agent", format!("BA-Space/{}", self.current_version))
                    .header("Accept", "application/octet-stream")
                    .send() => r.map_err(|e| (false, e.to_string()))?,
            };

            if !resp.status().is_success() {
                return Err((false, format!("Failed to download update (HTTP {})", resp.status().as_u16())));
            }

            let content_len = resp.content_length().unwrap_or(0);
            let total_bytes = if content_len > 0 { content_len } else { asset.size };
            let mut file = tokio::fs::File::create(&part_path)
                .await
                .map_err(|e| (false, e.to_string()))?;
            let mut stream = resp.bytes_stream();

            let mut downloaded_bytes: u64 = 0;
            let started_at = Instant::now();
            let mut last_emit = Instant::now() - Duration::from_secs(1);

            loop {
                let next_chunk = tokio::select! {
                    _ = token.cancelled() => return Err((true, "Download canceled".into())),
                    item = stream.next() => item,
                };
                let Some(chunk_res) = next_chunk else {
                    break;
                };
                let chunk = chunk_res.map_err(|e| (false, e.to_string()))?;
                if chunk.is_empty() {
                    continue;
                }
                file.write_all(&chunk)
                    .await
                    .map_err(|e| (false, e.to_string()))?;
                downloaded_bytes += chunk.len() as u64;

                if last_emit.elapsed() >= Duration::from_millis(120) {
                    last_emit = Instant::now();
                    let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
                    let bps = (downloaded_bytes as f64 / elapsed).round() as u64;
                    let pct = if total_bytes > 0 {
                        (((downloaded_bytes as f64 / total_bytes as f64) * 100.0).round() as u32).min(99)
                    } else {
                        0
                    };
                    {
                        let mut s = self.state.write().unwrap();
                        s.download_progress = Some(AppUpdateProgress {
                            downloaded_bytes,
                            total_bytes,
                            percent: pct,
                            bytes_per_second: bps,
                        });
                    }
                    self.emit_state();
                }
            }

            file.flush().await.map_err(|e| (false, e.to_string()))?;
            drop(file);

            if target_path.exists() {
                let _ = fs::remove_file(&target_path);
            }
            fs::rename(&part_path, &target_path).map_err(|e| (false, e.to_string()))?;

            let final_total = if total_bytes > 0 { total_bytes } else { downloaded_bytes };
            let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
            {
                let mut s = self.state.write().unwrap();
                s.status = "downloaded".to_string();
                s.downloaded_file_path = Some(target_path.to_string_lossy().into_owned());
                s.download_progress = Some(AppUpdateProgress {
                    downloaded_bytes,
                    total_bytes: final_total,
                    percent: 100,
                    bytes_per_second: (downloaded_bytes as f64 / elapsed).round() as u64,
                });
                s.error = None;
            }
            self.emit_state();
            Ok(target_path.clone())
        }
        .await;

        *self.download_cancel.write().unwrap() = None;

        match dl_result {
            Ok(tp) => json!({
                "success": true,
                "state": self.get_state(),
                "filePath": tp.to_string_lossy(),
            }),
            Err((was_canceled, msg)) => {
                let _ = fs::remove_file(&part_path);
                {
                    let mut s = self.state.write().unwrap();
                    s.status = if was_canceled { "available" } else { "error" }.to_string();
                    s.downloaded_file_path = None;
                    s.download_progress = None;
                    s.error = if was_canceled { None } else { Some(msg.clone()) };
                }
                self.emit_state();
                json!({ "success": false, "state": self.get_state(), "error": msg })
            }
        }
    }

    pub fn cancel_download(&self) -> Value {
        if let Some(token) = self.download_cancel.write().unwrap().take() {
            token.cancel();
        }
        json!({ "success": true, "state": self.get_state() })
    }

    pub fn install_update(&self, app_handle: &tauri::AppHandle) -> Value {
        let Some(file_path) = self.get_state().downloaded_file_path else {
            return json!({ "success": false, "error": "Downloaded update file not found on disk." });
        };
        let p = Path::new(&file_path);
        if !p.exists() {
            return json!({ "success": false, "error": "Downloaded update file not found on disk." });
        }
        let file_name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();

        if IS_WIN {
            if file_name.contains("setup") && file_name.ends_with(".exe") {
                let launch = LaunchSpec {
                    file: file_path.clone(),
                    args: Vec::new(),
                    windows_verbatim_args: false,
                };
                if let Err(e) = spawn_detached(&launch, None, false) {
                    return json!({ "success": false, "error": e });
                }
                let handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    handle.exit(0);
                });
                return json!({ "success": true, "action": "launched-and-quitting" });
            }
            let _ = reveal_in_file_manager(p);
            return json!({ "success": true, "action": "revealed" });
        }

        if IS_MAC {
            if open_path_in_os(p).is_ok() {
                return json!({ "success": true, "action": "opened" });
            }
            let _ = reveal_in_file_manager(p);
            return json!({ "success": true, "action": "revealed" });
        }

        if file_name.ends_with(".appimage") {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o755));
            }
            let launch = LaunchSpec {
                file: file_path.clone(),
                args: Vec::new(),
                windows_verbatim_args: false,
            };
            if spawn_detached(&launch, None, false).is_ok() {
                let handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    handle.exit(0);
                });
                return json!({ "success": true, "action": "launched-and-quitting" });
            }
        }

        let _ = reveal_in_file_manager(p);
        json!({ "success": true, "action": "revealed" })
    }

    pub fn reveal_downloaded_file(&self) -> Value {
        let Some(file_path) = self.get_state().downloaded_file_path else {
            return json!({ "success": false, "error": "Downloaded update file not found." });
        };
        let p = Path::new(&file_path);
        if !p.exists() {
            return json!({ "success": false, "error": "Downloaded update file not found." });
        }
        match reveal_in_file_manager(p) {
            Ok(()) => json!({ "success": true }),
            Err(e) => json!({ "success": false, "error": e }),
        }
    }

    pub fn open_release_page(&self) -> Value {
        let url = self
            .get_state()
            .release
            .map(|r| r.html_url)
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| format!("https://github.com/{}/{}/releases", self.repo_owner, self.repo_repo));
        if !url.to_ascii_lowercase().starts_with("https://") {
            return json!({ "success": false, "error": "Unsupported release URL." });
        }
        match open_external_url(&url, false) {
            Ok(()) => json!({ "success": true }),
            Err(e) => json!({ "success": false, "error": e }),
        }
    }
}
