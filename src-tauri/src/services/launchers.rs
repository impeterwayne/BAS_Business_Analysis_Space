use md5::{Digest, Md5};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

use crate::app_discovery::{antigravity_agent_spec, antigravity_ide_spec, discover_installs};
use crate::domain::project::{
    extract_app_info_from_html, extract_play_store_package_name, get_domain_favicon,
    infer_app_name_from_package,
};
use crate::domain::settings::AppSettings;
use crate::domain::update::percent_encode_component;
use crate::platform::{
    build_launch, copy_path_recursive, find_all_on_path, find_on_path, first_existing, home_dir,
    local_data_dir, open_external_url, open_path_in_os, reveal_in_file_manager, roaming_config_dir,
    same_fs_path, spawn_detached, unix_bin_dirs, IS_MAC, IS_WIN,
};
use crate::runtimes::AppPaths;
use crate::services::symlinks::{create_dir_link_or_junction, remove_link_or_junction};

static RE_CLI_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)antigravity[-_]cli|[\\/](mise|asdf)[\\/]|[\\/]node_modules[\\/]").unwrap());
static RE_SHIM_BASE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(mise|asdf)(\.exe)?$").unwrap());
static RE_FIGMA_WEB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^https?://(?:[\w-]+\.)?figma\.com/").unwrap());
static RE_WIN_ABS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-zA-Z]:[\\/]").unwrap());

fn program_files() -> PathBuf {
    PathBuf::from(std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".to_string()))
}

fn program_files_x86() -> PathBuf {
    PathBuf::from(
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".to_string()),
    )
}

fn mac_apps(name: &str) -> Vec<PathBuf> {
    vec![
        PathBuf::from("/Applications").join(name),
        home_dir().join("Applications").join(name),
    ]
}

fn detect_path(command: &str, candidates: &[PathBuf]) -> Option<String> {
    first_existing(candidates).or_else(|| find_on_path(command, true))
}

fn usable_configured_path(configured: &str) -> Option<String> {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = Path::new(trimmed);
    if !p.is_absolute() {
        find_on_path(trimmed, true).map(|_| trimmed.to_string())
    } else if p.exists() {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn antigravity_ide_candidates() -> Vec<PathBuf> {
    if IS_WIN {
        vec![
            local_data_dir().join("Programs").join("Antigravity IDE").join("Antigravity IDE.exe"),
            local_data_dir().join("Programs").join("Antigravity IDE").join("bin").join("antigravity-ide.cmd"),
            program_files().join("Antigravity IDE").join("Antigravity IDE.exe"),
        ]
    } else if IS_MAC {
        mac_apps("Antigravity IDE.app")
    } else {
        vec![
            local_data_dir().join("antigravity-ide").join("bin").join("antigravity-ide"),
            local_data_dir().join("antigravity-ide").join("antigravity-ide"),
            home_dir().join(".local").join("bin").join("antigravity-ide"),
            PathBuf::from("/usr/bin/antigravity-ide"),
            PathBuf::from("/usr/share/antigravity-ide/bin/antigravity-ide"),
            PathBuf::from("/usr/share/antigravity-ide/antigravity-ide"),
            PathBuf::from("/opt/Antigravity IDE/antigravity-ide"),
        ]
    }
}

pub fn find_antigravity_ide() -> Option<String> {
    first_existing(&antigravity_ide_candidates())
        .or_else(|| {
            discover_installs(&antigravity_ide_spec())
                .into_iter()
                .find(|p| Path::new(p).exists())
        })
        .or_else(|| find_on_path("antigravity-ide", true))
        .or_else(|| find_on_path("agy-ide", true))
}

fn is_antigravity_cli_path(candidate: &Path) -> bool {
    let real = fs::canonicalize(candidate).unwrap_or_else(|_| candidate.to_path_buf());
    let cand_s = candidate.to_string_lossy();
    let real_s = real.to_string_lossy();
    if RE_CLI_PATH.is_match(&cand_s) || RE_CLI_PATH.is_match(&real_s) {
        return true;
    }
    real.file_name()
        .and_then(|s| s.to_str())
        .map(|s| RE_SHIM_BASE.is_match(s))
        .unwrap_or(false)
}

fn antigravity_agent_candidates() -> Vec<PathBuf> {
    if IS_WIN {
        vec![local_data_dir().join("Programs").join("antigravity").join("Antigravity.exe")]
    } else if IS_MAC {
        mac_apps("Antigravity.app")
    } else {
        vec![
            home_dir().join(".local").join("bin").join("antigravity"),
            local_data_dir().join("antigravity").join("antigravity"),
            home_dir().join("Tools").join("Antigravity").join("Antigravity-x64").join("antigravity"),
            PathBuf::from("/usr/bin/antigravity"),
            PathBuf::from("/usr/share/antigravity/antigravity"),
            PathBuf::from("/opt/Antigravity/antigravity"),
        ]
    }
}

pub fn find_antigravity_agent() -> Option<String> {
    let is_app = |p: &Path| p.exists() && !is_antigravity_cli_path(p);
    antigravity_agent_candidates()
        .into_iter()
        .find(|p| is_app(p))
        .map(|p| p.to_string_lossy().into_owned())
        .or_else(|| {
            discover_installs(&antigravity_agent_spec())
                .into_iter()
                .find(|s| is_app(Path::new(s)))
        })
        .or_else(|| {
            find_all_on_path("antigravity")
                .into_iter()
                .find(|p| is_app(p))
                .map(|p| p.to_string_lossy().into_owned())
        })
}

fn android_studio_command() -> &'static str {
    if IS_WIN { "studio64" } else { "studio" }
}

fn android_studio_candidates() -> Vec<PathBuf> {
    if IS_WIN {
        vec![
            program_files().join("Android").join("Android Studio").join("bin").join("studio64.exe"),
            program_files_x86().join("Android").join("Android Studio").join("bin").join("studio64.exe"),
            local_data_dir().join("Android").join("Android Studio").join("bin").join("studio64.exe"),
        ]
    } else if IS_MAC {
        mac_apps("Android Studio.app")
    } else {
        vec![
            PathBuf::from("/opt/android-studio/bin/studio.sh"),
            PathBuf::from("/usr/local/android-studio/bin/studio.sh"),
            home_dir().join("android-studio").join("bin").join("studio.sh"),
            PathBuf::from("/snap/bin/android-studio"),
            PathBuf::from("/usr/bin/android-studio"),
        ]
    }
}

fn find_android_studio_executable() -> String {
    detect_path(android_studio_command(), &android_studio_candidates())
        .or_else(|| if IS_WIN { None } else { find_on_path("android-studio", false) })
        .unwrap_or_else(|| android_studio_command().to_string())
}

fn scrcpy_candidates() -> Vec<PathBuf> {
    if IS_WIN {
        vec![
            program_files().join("scrcpy").join("scrcpy.exe"),
            local_data_dir().join("Programs").join("scrcpy").join("scrcpy.exe"),
        ]
    } else {
        unix_bin_dirs().into_iter().map(|d| d.join("scrcpy")).collect()
    }
}

fn figma_candidates() -> Vec<PathBuf> {
    if IS_WIN {
        vec![
            local_data_dir().join("Figma").join("Figma.exe"),
            local_data_dir().join("Programs").join("Figma").join("Figma.exe"),
            program_files().join("Figma").join("Figma.exe"),
            program_files_x86().join("Figma").join("Figma.exe"),
        ]
    } else if IS_MAC {
        mac_apps("Figma.app")
    } else {
        vec![
            PathBuf::from("/usr/bin/figma-linux"),
            PathBuf::from("/usr/local/bin/figma-linux"),
            PathBuf::from("/snap/bin/figma-linux"),
            PathBuf::from("/usr/bin/figma"),
            PathBuf::from("/opt/figma-linux/figma-linux"),
        ]
    }
}

pub fn find_figma_executable() -> Option<String> {
    if let Some(found) = first_existing(&figma_candidates()) {
        return Some(found);
    }
    if IS_WIN {
        let base = local_data_dir().join("Figma");
        if let Ok(entries) = fs::read_dir(&base) {
            let mut dirs: Vec<String> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("app-"))
                .collect();
            dirs.sort();
            dirs.reverse();
            for d in dirs {
                let cand = base.join(d).join("Figma.exe");
                if cand.exists() {
                    return Some(cand.to_string_lossy().into_owned());
                }
            }
        }
    }
    find_on_path("figma", false).or_else(|| find_on_path("figma-linux", false))
}

fn obsidian_candidates() -> Vec<PathBuf> {
    if IS_WIN {
        vec![
            local_data_dir().join("Programs").join("Obsidian").join("Obsidian.exe"),
            local_data_dir().join("Obsidian").join("Obsidian.exe"),
            program_files().join("Obsidian").join("Obsidian.exe"),
            program_files_x86().join("Obsidian").join("Obsidian.exe"),
        ]
    } else if IS_MAC {
        mac_apps("Obsidian.app")
    } else {
        vec![
            PathBuf::from("/usr/bin/obsidian"),
            PathBuf::from("/opt/Obsidian/obsidian"),
            PathBuf::from("/snap/bin/obsidian"),
            PathBuf::from("/var/lib/flatpak/exports/bin/md.obsidian.Obsidian"),
            home_dir().join(".local/share/flatpak/exports/bin/md.obsidian.Obsidian"),
        ]
    }
}

fn vscode_candidates() -> Vec<PathBuf> {
    if IS_WIN {
        vec![
            local_data_dir().join("Programs").join("Microsoft VS Code").join("bin").join("code.cmd"),
            local_data_dir().join("Programs").join("Microsoft VS Code").join("Code.exe"),
            program_files().join("Microsoft VS Code").join("bin").join("code.cmd"),
            program_files().join("Microsoft VS Code").join("Code.exe"),
            program_files_x86().join("Microsoft VS Code").join("bin").join("code.cmd"),
            local_data_dir().join("Programs").join("Microsoft VS Code Insiders").join("bin").join("code-insiders.cmd"),
        ]
    } else if IS_MAC {
        let mut v = mac_apps("Visual Studio Code.app");
        v.extend(mac_apps("Visual Studio Code - Insiders.app"));
        v.extend(mac_apps("VSCodium.app"));
        v
    } else {
        vec![
            PathBuf::from("/usr/bin/code"),
            PathBuf::from("/usr/local/bin/code"),
            PathBuf::from("/snap/bin/code"),
            PathBuf::from("/usr/bin/codium"),
            PathBuf::from("/usr/bin/code-insiders"),
            PathBuf::from("/var/lib/flatpak/exports/bin/com.visualstudio.code"),
            home_dir().join(".local/share/flatpak/exports/bin/com.visualstudio.code"),
        ]
    }
}

fn claude_desktop_path_exists(p: &Path) -> bool {
    p.exists() || fs::symlink_metadata(p).is_ok()
}

pub fn find_claude_desktop_executable() -> Option<String> {
    let candidates: Vec<PathBuf> = if IS_MAC {
        mac_apps("Claude.app")
    } else if IS_WIN {
        let local = local_data_dir();
        vec![
            local.join("AnthropicClaude").join("claude.exe"),
            local.join("Programs").join("Claude").join("Claude.exe"),
            local.join("Claude").join("Claude.exe"),
            local.join("Microsoft").join("WindowsApps").join("claude-desktop.exe"),
            program_files().join("Claude").join("Claude.exe"),
        ]
    } else {
        Vec::new()
    };

    candidates
        .into_iter()
        .find(|p| claude_desktop_path_exists(p))
        .map(|p| p.to_string_lossy().into_owned())
        .or_else(|| find_on_path("claude-desktop", true))
}

fn obsidian_config_path() -> PathBuf {
    roaming_config_dir().join("obsidian").join("obsidian.json")
}

pub fn find_default_obsidian_vault() -> Option<String> {
    let raw = fs::read_to_string(obsidian_config_path()).ok()?;
    let parsed: Value = serde_json::from_str(&raw).ok()?;
    let vaults = parsed.get("vaults")?.as_object()?;
    let mut first: Option<String> = None;
    for item in vaults.values() {
        let Some(p) = item.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        let name = Path::new(p)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if first.is_none() {
            first = Some(name.clone());
        }
        if item.get("open").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Some(name);
        }
    }
    first
}

fn ensure_obsidian_vault_registered(folder_path: &Path, stale_paths: &[PathBuf]) {
    let cfg_path = obsidian_config_path();
    if let Some(parent) = cfg_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut parsed: Value = fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({ "vaults": {} }));

    if !parsed.get("vaults").map(|v| v.is_object()).unwrap_or(false) {
        parsed["vaults"] = Value::Object(Map::new());
    }
    let vaults = parsed["vaults"].as_object_mut().unwrap();

    if !stale_paths.is_empty() {
        let keys_to_remove: Vec<String> = vaults
            .iter()
            .filter_map(|(k, v)| {
                let p = v.get("path")?.as_str()?;
                let p_path = Path::new(p);
                stale_paths.iter().any(|s| same_fs_path(s, p_path)).then(|| k.clone())
            })
            .collect();
        for k in keys_to_remove {
            vaults.remove(&k);
        }
    }

    let already_exists = vaults.values().any(|item| {
        item.get("path")
            .and_then(|v| v.as_str())
            .map(|p| same_fs_path(Path::new(p), folder_path))
            .unwrap_or(false)
    });
    if already_exists {
        return;
    }

    let mut hasher = Md5::new();
    hasher.update(folder_path.to_string_lossy().as_bytes());
    let vault_id = hex::encode(hasher.finalize())[..16].to_string();
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    vaults.insert(
        vault_id,
        json!({
            "path": folder_path.to_string_lossy(),
            "ts": ts,
            "open": true
        }),
    );
    if let Ok(serialized) = serde_json::to_string_pretty(&parsed) {
        let _ = fs::write(&cfg_path, serialized);
    }
}

fn ensure_obsidian_vault_link(paths: &AppPaths, docs_dir: &Path, vault_name: &str, repo_root: &Path) -> PathBuf {
    let mut hasher = Md5::new();
    let abs_root = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    hasher.update(abs_root.to_string_lossy().to_lowercase().as_bytes());
    let key = hex::encode(hasher.finalize())[..8].to_string();

    let vaults_base = paths.user_data_dir.join("obsidian-vaults").join(key);
    if fs::create_dir_all(&vaults_base).is_err() {
        return docs_dir.to_path_buf();
    }
    let link_path = vaults_base.join(vault_name);
    let mut needs_create = true;
    if fs::symlink_metadata(&link_path).is_ok() {
        if let Ok(target) = fs::read_link(&link_path) {
            if same_fs_path(&target, docs_dir) {
                needs_create = false;
            }
        }
        #[cfg(windows)]
        if needs_create {
            if let Ok(target) = junction::get_target(&link_path) {
                if same_fs_path(&target, docs_dir) {
                    needs_create = false;
                }
            }
        }
        if needs_create {
            let _ = remove_link_or_junction(&link_path);
        }
    }
    if needs_create {
        if create_dir_link_or_junction(docs_dir, &link_path).is_err() {
            return docs_dir.to_path_buf();
        }
    }
    link_path
}

fn seed_obsidian_config(paths: &AppPaths, docs_dir: &Path, repo_root: &Path) {
    let target = docs_dir.join(".obsidian");
    if target.exists() {
        return;
    }
    let root_obsidian = repo_root.join(".obsidian");
    let template = paths.obsidian_config_template_dir();
    if root_obsidian.exists() {
        let _ = copy_path_recursive(&root_obsidian, &target);
    } else if template.exists() {
        let _ = copy_path_recursive(&template, &target);
    }
}

pub fn detect_integration_paths(paths: &AppPaths, syncthing_binary: Option<String>) -> Value {
    let reakit_candidates = vec![
        paths.toolkits_dir().join("ReaKit"),
        std::env::current_dir().unwrap_or_default().join("toolkits").join("ReaKit"),
        std::env::current_dir().unwrap_or_default().join("..").join("ReaKit"),
        std::env::current_dir().unwrap_or_default().join("ReaKit"),
    ];
    json!({
        "vscodePath": detect_path("code", &vscode_candidates()),
        "antigravityPath": find_antigravity_ide(),
        "antigravityAgentPath": find_antigravity_agent(),
        "claudeDesktopPath": find_claude_desktop_executable(),
        "androidStudioPath": detect_path(android_studio_command(), &android_studio_candidates()),
        "scrcpyPath": detect_path("scrcpy", &scrcpy_candidates()),
        "figmaPath": find_figma_executable(),
        "obsidianPath": detect_path("obsidian", &obsidian_candidates()),
        "obsidianVault": find_default_obsidian_vault(),
        "reakitPath": detect_path("rea", &reakit_candidates),
        "syncthingPath": syncthing_binary,
    })
}

pub fn open_in_explorer(target_path: &str) -> Value {
    let p = Path::new(target_path);
    if p.is_file() {
        match reveal_in_file_manager(p) {
            Ok(()) => return json!({ "success": true }),
            Err(e) => return json!({ "success": false, "error": e }),
        }
    }
    match open_path_in_os(p) {
        Ok(()) => json!({ "success": true }),
        Err(e) => json!({ "success": false, "error": e }),
    }
}

pub fn open_in_vscode(settings: &AppSettings, dir_path: &str) -> Value {
    let exe = if !settings.vscode_path.is_empty() {
        settings.vscode_path.clone()
    } else {
        detect_path("code", &vscode_candidates()).unwrap_or_else(|| "code".to_string())
    };
    let launch = build_launch(&exe, &[dir_path.to_string()]);
    match spawn_detached(&launch, Some(Path::new(dir_path)), false) {
        Ok(()) => json!({ "success": true }),
        Err(e) => json!({ "success": false, "error": e }),
    }
}

pub fn open_in_android_studio(settings: &AppSettings, dir_path: &str) -> Value {
    let exe = if !settings.android_studio_path.is_empty() {
        settings.android_studio_path.clone()
    } else {
        find_android_studio_executable()
    };
    let launch = build_launch(&exe, &[dir_path.to_string()]);
    match spawn_detached(&launch, Some(Path::new(dir_path)), false) {
        Ok(()) => json!({ "success": true }),
        Err(e) => json!({ "success": false, "error": e }),
    }
}

pub fn open_in_antigravity(settings: &AppSettings, dir_path: &str) -> Value {
    let Some(exe) = usable_configured_path(&settings.antigravity_path).or_else(find_antigravity_ide) else {
        return json!({
            "success": false,
            "error": "Antigravity IDE not found. Install it, or set its path in Settings → Integrations."
        });
    };
    let launch = build_launch(&exe, &[dir_path.to_string()]);
    match spawn_detached(&launch, Some(Path::new(dir_path)), false) {
        Ok(()) => json!({ "success": true }),
        Err(e) => json!({ "success": false, "error": e }),
    }
}

pub fn open_in_antigravity_agent(settings: &AppSettings) -> Value {
    let Some(exe) = usable_configured_path(&settings.antigravity_agent_path).or_else(find_antigravity_agent) else {
        return json!({
            "success": false,
            "error": "Antigravity Agent Manager not found. Install it, or set its path in Settings → Integrations."
        });
    };
    let cwd = if Path::new(&exe).is_absolute() {
        Path::new(&exe).parent()
    } else {
        None
    };
    let launch = build_launch(&exe, &[]);
    match spawn_detached(&launch, cwd, false) {
        Ok(()) => json!({ "success": true }),
        Err(e) => json!({ "success": false, "error": e }),
    }
}

pub fn open_in_claude_desktop(settings: &AppSettings, dir_path: &str) -> Value {
    let folder_uri = if !dir_path.is_empty() {
        format!("claude://code/new?folder={}", percent_encode_component(dir_path))
    } else {
        "claude://code/new".to_string()
    };

    if settings.claude_desktop_path.is_empty() && open_external_url(&folder_uri, true).is_ok() {
        return json!({ "success": true, "method": "protocol" });
    }

    let exe = if !settings.claude_desktop_path.is_empty() {
        Some(settings.claude_desktop_path.clone())
    } else {
        find_claude_desktop_executable()
    };
    let Some(exe) = exe else {
        return json!({
            "success": false,
            "error": "Claude Desktop was not found. Set its path in Settings → Integrations."
        });
    };
    let launch = build_launch(&exe, &[folder_uri]);
    let cwd = if dir_path.is_empty() { None } else { Some(Path::new(dir_path)) };
    match spawn_detached(&launch, cwd, false) {
        Ok(()) => json!({ "success": true, "method": "desktop", "path": exe }),
        Err(e) => json!({ "success": false, "error": e }),
    }
}

pub fn open_in_figma(settings: &AppSettings, path_or_url: Option<&str>) -> Value {
    let target = path_or_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| settings.figma_url.trim());

    let exe = if !settings.figma_path.is_empty() {
        Some(settings.figma_path.clone())
    } else {
        find_figma_executable()
    };
    if let Some(exe) = exe {
        if Path::new(&exe).exists() {
            let args = if target.is_empty() { vec![] } else { vec![target.to_string()] };
            let launch = build_launch(&exe, &args);
            if spawn_detached(&launch, None, false).is_ok() {
                return json!({ "success": true, "method": "desktop", "path": exe });
            }
        }
    }

    if !target.is_empty() && RE_FIGMA_WEB.is_match(target) {
        let proto = RE_FIGMA_WEB.replace(target, "figma://").into_owned();
        if open_external_url(&proto, true).is_ok() {
            return json!({ "success": true, "method": "protocol" });
        }
    }

    let fallback = if target.to_ascii_lowercase().starts_with("http://")
        || target.to_ascii_lowercase().starts_with("https://")
    {
        target
    } else {
        "https://www.figma.com"
    };
    match open_external_url(fallback, false) {
        Ok(()) => json!({ "success": true, "method": "browser" }),
        Err(e) => json!({ "success": false, "error": e }),
    }
}

pub fn open_in_obsidian(paths: &AppPaths, settings: &AppSettings, dir_path_or_vault: Option<&str>) -> Value {
    let exe = if !settings.obsidian_path.is_empty() {
        settings.obsidian_path.clone()
    } else {
        detect_path("obsidian", &obsidian_candidates()).unwrap_or_else(|| "obsidian".to_string())
    };

    let target_vault = if let Some(cand) = dir_path_or_vault.map(str::trim).filter(|s| !s.is_empty()) {
        let p = Path::new(cand);
        if p.exists() && p.is_dir() {
            let abs = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            let is_already_docs = abs
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("docs"))
                .unwrap_or(false);
            let repo_root = if is_already_docs {
                abs.parent().unwrap_or(&abs).to_path_buf()
            } else {
                abs.clone()
            };
            let docs_dir = if is_already_docs { abs } else { repo_root.join("docs") };
            let vault_name = repo_root
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "docs".to_string());
            let _ = fs::create_dir_all(&docs_dir);
            seed_obsidian_config(paths, &docs_dir, &repo_root);
            let vault_path = ensure_obsidian_vault_link(paths, &docs_dir, &vault_name, &repo_root);
            ensure_obsidian_vault_registered(&vault_path, &[repo_root, docs_dir]);
            vault_path.to_string_lossy().into_owned()
        } else {
            cand.to_string()
        }
    } else if !settings.obsidian_vault.trim().is_empty() {
        settings.obsidian_vault.trim().to_string()
    } else {
        find_default_obsidian_vault().unwrap_or_default()
    };

    if !target_vault.is_empty() {
        let uri = if Path::new(&target_vault).is_absolute() || RE_WIN_ABS.is_match(&target_vault) {
            format!("obsidian://open?path={}", percent_encode_component(&target_vault))
        } else {
            format!("obsidian://open?vault={}", percent_encode_component(&target_vault))
        };
        if open_external_url(&uri, true).is_ok() {
            return json!({ "success": true });
        }
        let launch = build_launch(&exe, &[uri]);
        if spawn_detached(&launch, None, false).is_ok() {
            return json!({ "success": true });
        }
    } else {
        let launch = build_launch(&exe, &[]);
        if spawn_detached(&launch, None, false).is_ok() {
            return json!({ "success": true });
        }
    }

    match open_external_url("obsidian://open", true) {
        Ok(()) => json!({ "success": true }),
        Err(e) => json!({ "success": false, "error": e }),
    }
}

pub async fn detect_competitor_from_url(http: &reqwest::Client, input_url: &str) -> Value {
    let trimmed = input_url.trim();
    if trimmed.is_empty() {
        return json!({ "success": false, "error": "URL is required" });
    }
    let pkg = extract_play_store_package_name(trimmed);
    let inferred = infer_app_name_from_package(&pkg);

    let target_url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        if let Ok(mut parsed) = Url::parse(trimmed) {
            if parsed.host_str().map(|h| h.contains("google.com")).unwrap_or(false) {
                let pairs: Vec<(String, String)> = parsed
                    .query_pairs()
                    .filter(|(k, _)| k != "hl" && k != "gl")
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect();
                parsed.query_pairs_mut().clear().extend_pairs(pairs).append_pair("hl", "en").append_pair("gl", "US");
                parsed.to_string()
            } else {
                trimmed.to_string()
            }
        } else {
            trimmed.to_string()
        }
    } else if !pkg.is_empty() {
        format!(
            "https://play.google.com/store/apps/details?id={}&hl=en&gl=US",
            percent_encode_component(&pkg)
        )
    } else {
        format!("https://{trimmed}")
    };

    if let Ok(resp) = http
        .get(&target_url)
        .timeout(Duration::from_secs(6))
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        )
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(html) = resp.text().await {
                let extracted = extract_app_info_from_html(&html, &pkg, &inferred, &target_url);
                if !extracted.app_name.is_empty() || !extracted.icon_url.is_empty() {
                    let icon = if !extracted.icon_url.is_empty() {
                        extracted.icon_url
                    } else {
                        get_domain_favicon(&target_url)
                    };
                    return json!({
                        "success": true,
                        "appName": if extracted.app_name.is_empty() { inferred } else { extracted.app_name },
                        "packageName": if extracted.package_name.is_empty() { pkg } else { extracted.package_name },
                        "iconUrl": icon,
                        "url": target_url,
                    });
                }
            }
        }
    }

    let fallback_icon = get_domain_favicon(&target_url);
    if !inferred.is_empty() || !pkg.is_empty() {
        return json!({
            "success": true,
            "appName": inferred,
            "packageName": pkg,
            "iconUrl": fallback_icon,
            "url": target_url,
            "inferred": true,
        });
    }

    json!({
        "success": false,
        "error": "Could not detect app name from the provided link."
    })
}
