use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

use crate::domain::syncthing::{normalize_sync_mode, DEFAULT_SYNCTHING_FOLDER_ID};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymlinkTarget {
    pub name: String,
    pub target_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub vscode_path: String,
    pub android_studio_path: String,
    pub antigravity_path: String,
    pub antigravity_agent_path: String,
    pub claude_desktop_path: String,
    pub figma_path: String,
    pub figma_url: String,
    pub obsidian_path: String,
    pub obsidian_vault: String,
    pub scrcpy_path: String,
    pub reakit_path: String,
    pub symlink_targets: Vec<SymlinkTarget>,
    pub syncthing_path: String,
    pub syncthing_api_url: String,
    pub syncthing_root_path: String,
    pub syncthing_folder_id: String,
    pub syncthing_sync_mode: String,
    pub syncthing_device_ids: Vec<String>,
    pub syncthing_enabled_projects: Vec<String>,
    pub auto_check_updates: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            vscode_path: String::new(),
            android_studio_path: String::new(),
            antigravity_path: String::new(),
            antigravity_agent_path: String::new(),
            claude_desktop_path: String::new(),
            figma_path: String::new(),
            figma_url: "https://www.figma.com".to_string(),
            obsidian_path: String::new(),
            obsidian_vault: String::new(),
            scrcpy_path: String::new(),
            reakit_path: String::new(),
            symlink_targets: Vec::new(),
            syncthing_path: String::new(),
            syncthing_api_url: String::new(),
            syncthing_root_path: String::new(),
            syncthing_folder_id: DEFAULT_SYNCTHING_FOLDER_ID.to_string(),
            syncthing_sync_mode: "all".to_string(),
            syncthing_device_ids: Vec::new(),
            syncthing_enabled_projects: Vec::new(),
            auto_check_updates: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceConfig {
    pub projects: Vec<Value>,
    pub settings: AppSettings,
}

impl Default for WorkspaceConfig {
    fn default() -> Self {
        Self {
            projects: Vec::new(),
            settings: AppSettings::default(),
        }
    }
}

fn trim_str(val: Option<&Value>, default: &str) -> String {
    match val.and_then(|v| v.as_str()) {
        Some(s) => s.trim().to_string(),
        None => default.to_string(),
    }
}

pub fn normalize_string_list(val: Option<&Value>) -> Vec<String> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for item in arr {
        if let Some(s) = item.as_str() {
            let trimmed = s.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                result.push(trimmed.to_string());
            }
        }
    }
    result
}

pub fn normalize_settings(input: Option<&Value>) -> AppSettings {
    let obj = input.and_then(|v| v.as_object());
    let get = |key: &str| obj.and_then(|m| m.get(key));

    let raw_api_url = trim_str(get("syncthingApiUrl"), "");
    let syncthing_api_url = raw_api_url.trim_end_matches('/').to_string();

    let raw_folder_id = trim_str(get("syncthingFolderId"), "");
    let syncthing_folder_id = if raw_folder_id.is_empty() {
        DEFAULT_SYNCTHING_FOLDER_ID.to_string()
    } else {
        raw_folder_id
    };

    let symlink_targets = get("symlinkTargets")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let map = item.as_object()?;
                    let name = map.get("name")?.as_str()?.trim().to_string();
                    let target_path = map.get("targetPath")?.as_str()?.trim().to_string();
                    Some(SymlinkTarget { name, target_path })
                })
                .collect()
        })
        .unwrap_or_default();

    let syncthing_sync_mode = normalize_sync_mode(get("syncthingSyncMode").and_then(|v| v.as_str())).to_string();

    let auto_check_updates = get("autoCheckUpdates")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    AppSettings {
        vscode_path: trim_str(get("vscodePath"), ""),
        android_studio_path: trim_str(get("androidStudioPath"), ""),
        antigravity_path: trim_str(get("antigravityPath"), ""),
        antigravity_agent_path: trim_str(get("antigravityAgentPath"), ""),
        claude_desktop_path: trim_str(get("claudeDesktopPath"), ""),
        figma_path: trim_str(get("figmaPath"), ""),
        figma_url: trim_str(get("figmaUrl"), "https://www.figma.com"),
        obsidian_path: trim_str(get("obsidianPath"), ""),
        obsidian_vault: trim_str(get("obsidianVault"), ""),
        scrcpy_path: trim_str(get("scrcpyPath"), ""),
        reakit_path: trim_str(get("reakitPath"), ""),
        symlink_targets,
        syncthing_path: trim_str(get("syncthingPath"), ""),
        syncthing_api_url,
        syncthing_root_path: trim_str(get("syncthingRootPath"), ""),
        syncthing_folder_id,
        syncthing_sync_mode,
        syncthing_device_ids: normalize_string_list(get("syncthingDeviceIds")),
        syncthing_enabled_projects: normalize_string_list(get("syncthingEnabledProjects")),
        auto_check_updates,
    }
}

pub fn normalize_workspace_config(input: Option<&Value>) -> WorkspaceConfig {
    let obj = input.and_then(|v| v.as_object());
    let projects = obj
        .and_then(|m| m.get("projects"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let settings = normalize_settings(obj.and_then(|m| m.get("settings")));
    WorkspaceConfig { projects, settings }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn trims_values_and_drops_blank_entries() {
        let input = json!({
            "vscodePath": "   code  ",
            "androidStudioPath": "  studio64  ",
            "antigravityPath": "  antigravity-ide  ",
            "antigravityAgentPath": "  antigravity  ",
            "claudeDesktopPath": "  claude-desktop  ",
        });
        let got = normalize_settings(Some(&input));
        assert_eq!(got.vscode_path, "code");
        assert_eq!(got.android_studio_path, "studio64");
        assert_eq!(got.antigravity_path, "antigravity-ide");
        assert_eq!(got.antigravity_agent_path, "antigravity");
        assert_eq!(got.claude_desktop_path, "claude-desktop");
        assert_eq!(got.figma_url, "https://www.figma.com");
        assert!(got.auto_check_updates);
    }

    #[test]
    fn falls_back_for_non_object_input() {
        assert_eq!(normalize_settings(None), AppSettings::default());
        assert_eq!(normalize_settings(Some(&Value::Null)), AppSettings::default());
    }

    #[test]
    fn normalizes_syncthing_settings_and_deduplicates_lists() {
        let input = json!({
            "syncthingPath": "  /usr/bin/syncthing  ",
            "syncthingApiUrl": "  http://127.0.0.1:8384/  ",
            "syncthingRootPath": "  /home/peter/BAProjects  ",
            "syncthingFolderId": "  custom-folder  ",
            "syncthingSyncMode": "selected",
            "syncthingDeviceIds": [" DEV-1 ", "", "DEV-1", "DEV-2"],
            "syncthingEnabledProjects": [" Wallet ", "Wallet", "  ", "PayApp"],
        });
        let got = normalize_settings(Some(&input));
        assert_eq!(got.syncthing_path, "/usr/bin/syncthing");
        assert_eq!(got.syncthing_api_url, "http://127.0.0.1:8384");
        assert_eq!(got.syncthing_root_path, "/home/peter/BAProjects");
        assert_eq!(got.syncthing_folder_id, "custom-folder");
        assert_eq!(got.syncthing_sync_mode, "selected");
        assert_eq!(got.syncthing_device_ids, vec!["DEV-1", "DEV-2"]);
        assert_eq!(got.syncthing_enabled_projects, vec!["Wallet", "PayApp"]);
    }

    #[test]
    fn preserves_auto_check_updates_bool_and_defaults_true() {
        assert!(!normalize_settings(Some(&json!({"autoCheckUpdates": false}))).auto_check_updates);
        assert!(normalize_settings(Some(&json!({"autoCheckUpdates": true}))).auto_check_updates);
        assert!(normalize_settings(Some(&json!({"autoCheckUpdates": "false"}))).auto_check_updates);
    }

    #[test]
    fn workspace_config_keeps_projects_and_normalizes_settings() {
        let cfg = normalize_workspace_config(Some(&json!({
            "projects": [{"path": "C:\\repo"}],
            "settings": {}
        })));
        assert_eq!(cfg.projects.len(), 1);
        assert_eq!(cfg.settings, AppSettings::default());
    }
}
