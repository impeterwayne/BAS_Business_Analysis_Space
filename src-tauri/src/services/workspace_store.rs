use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::domain::settings::{normalize_workspace_config, WorkspaceConfig};
use crate::platform::roaming_config_dir;

pub struct WorkspaceConfigStore {
    config_path: PathBuf,
    config: RwLock<WorkspaceConfig>,
}

impl WorkspaceConfigStore {
    pub fn new(config_path: PathBuf) -> Self {
        Self {
            config_path,
            config: RwLock::new(WorkspaceConfig::default()),
        }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    /// If Tauri's `workspaces.json` doesn't exist yet, copy an existing Electron config if present
    /// so existing BA Space users keep their projects and settings seamlessly.
    fn migrate_legacy_electron_config_if_needed(&self) {
        if self.config_path.exists() {
            return;
        }
        let roaming = roaming_config_dir();
        let candidates = [
            roaming.join("ba-space").join("workspaces.json"),
            roaming.join("BA Space").join("workspaces.json"),
        ];
        for legacy in candidates {
            if legacy != self.config_path && legacy.is_file() {
                if let Some(parent) = self.config_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if fs::copy(&legacy, &self.config_path).is_ok() {
                    break;
                }
            }
        }
    }

    pub fn load_config(&self) -> WorkspaceConfig {
        self.migrate_legacy_electron_config_if_needed();
        let loaded = if self.config_path.exists() {
            match fs::read_to_string(&self.config_path) {
                Ok(raw) => match serde_json::from_str::<Value>(&raw) {
                    Ok(val) => normalize_workspace_config(Some(&val)),
                    Err(err) => {
                        eprintln!("Failed to parse workspaces.json: {err}");
                        WorkspaceConfig::default()
                    }
                },
                Err(err) => {
                    eprintln!("Failed to read workspaces.json: {err}");
                    WorkspaceConfig::default()
                }
            }
        } else {
            WorkspaceConfig::default()
        };

        let mut guard = self.config.write().unwrap();
        *guard = loaded.clone();
        loaded
    }

    pub fn read_config<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&WorkspaceConfig) -> R,
    {
        let guard = self.config.read().unwrap();
        f(&guard)
    }

    pub fn write_config<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut WorkspaceConfig) -> R,
    {
        let mut guard = self.config.write().unwrap();
        let result = f(&mut guard);
        self.save_locked(&guard);
        result
    }

    fn save_locked(&self, cfg: &WorkspaceConfig) {
        if let Some(parent) = self.config_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match serde_json::to_string_pretty(cfg) {
            Ok(serialized) => {
                let tmp = self.config_path.with_extension("json.tmp");
                if fs::write(&tmp, &serialized).is_ok() {
                    if fs::rename(&tmp, &self.config_path).is_err() {
                        let _ = fs::write(&self.config_path, &serialized);
                        let _ = fs::remove_file(&tmp);
                    }
                } else if let Err(err) = fs::write(&self.config_path, &serialized) {
                    eprintln!("Failed to save workspaces.json: {err}");
                }
            }
            Err(err) => eprintln!("Failed to serialize workspaces.json: {err}"),
        }
    }
}
