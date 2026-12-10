use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

use crate::platform::{lexically_clean, normalize_path_for_compare};

fn read_link_or_junction(link_path: &Path) -> Option<PathBuf> {
    if let Ok(target) = fs::read_link(link_path) {
        return Some(target);
    }
    #[cfg(windows)]
    if let Ok(target) = junction::get_target(link_path) {
        return Some(target);
    }
    None
}

fn is_link_or_junction(link_path: &Path) -> bool {
    if let Ok(meta) = fs::symlink_metadata(link_path) {
        if meta.file_type().is_symlink() {
            return true;
        }
        #[cfg(windows)]
        if junction::exists(link_path).unwrap_or(false) {
            return true;
        }
    }
    false
}

pub fn create_dir_link_or_junction(target: &Path, link_path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        junction::create(target, link_path).map_err(|e| e.to_string())
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link_path).map_err(|e| e.to_string())
    }
}

pub fn remove_link_or_junction(link_path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        if junction::exists(link_path).unwrap_or(false) {
            return junction::delete(link_path)
                .or_else(|_| fs::remove_dir(link_path))
                .map_err(|e| e.to_string());
        }
        fs::remove_file(link_path)
            .or_else(|_| fs::remove_dir(link_path))
            .map_err(|e| e.to_string())
    }
    #[cfg(unix)]
    {
        fs::remove_file(link_path)
            .or_else(|_| fs::remove_dir(link_path))
            .map_err(|e| e.to_string())
    }
}

pub fn check_symlink_status(project_path: &str, name: &str, target_path: &str) -> Value {
    let link_path = Path::new(project_path).join(name);
    let Ok(stats) = fs::symlink_metadata(&link_path) else {
        return json!({ "exists": false, "pointsToTarget": false });
    };

    if let Some(current_target) = read_link_or_junction(&link_path) {
        let resolved_current = if current_target.is_absolute() {
            current_target
        } else {
            Path::new(project_path).join(current_target)
        };
        let norm_current = normalize_path_for_compare(&resolved_current);
        let norm_target = normalize_path_for_compare(Path::new(target_path));
        if norm_current == norm_target {
            json!({ "exists": true, "pointsToTarget": true })
        } else {
            json!({
                "exists": true,
                "pointsToTarget": false,
                "currentTarget": lexically_clean(&resolved_current).to_string_lossy()
            })
        }
    } else {
        let is_link = is_link_or_junction(&link_path);
        json!({
            "exists": true,
            "isRealDirectory": !is_link && stats.is_dir(),
            "pointsToTarget": false
        })
    }
}

pub fn create_symlink(project_path: &str, name: &str, target_path: &str) -> Value {
    let link_path = Path::new(project_path).join(name);
    if fs::symlink_metadata(&link_path).is_ok() {
        if is_link_or_junction(&link_path) || read_link_or_junction(&link_path).is_some() {
            if let Err(e) = remove_link_or_junction(&link_path) {
                return json!({ "success": false, "error": e });
            }
        } else {
            return json!({
                "success": false,
                "error": format!("A real file or folder already exists at \"{name}\". Please delete or rename it first.")
            });
        }
    }

    match create_dir_link_or_junction(Path::new(target_path), &link_path) {
        Ok(()) => json!({ "success": true }),
        Err(err) => json!({ "success": false, "error": err }),
    }
}

pub fn delete_symlink(project_path: &str, name: &str) -> Value {
    let link_path = Path::new(project_path).join(name);
    if fs::symlink_metadata(&link_path).is_err() {
        return json!({ "success": true });
    }
    if is_link_or_junction(&link_path) || read_link_or_junction(&link_path).is_some() {
        match remove_link_or_junction(&link_path) {
            Ok(()) => json!({ "success": true }),
            Err(err) => json!({ "success": false, "error": err }),
        }
    } else {
        json!({
            "success": false,
            "error": format!("Refusing to delete: \"{name}\" is a real file or folder, not a symlink.")
        })
    }
}

pub fn scan_symlinks(project_path: &str) -> Value {
    if project_path.is_empty() {
        return json!([]);
    }
    let Ok(entries) = fs::read_dir(project_path) else {
        return json!([]);
    };
    let mut discovered = Vec::new();
    for entry in entries.flatten() {
        let link_path = entry.path();
        if let Some(target) = read_link_or_junction(&link_path) {
            let resolved = if target.is_absolute() {
                target
            } else {
                Path::new(project_path).join(target)
            };
            discovered.push(json!({
                "name": entry.file_name().to_string_lossy(),
                "targetPath": lexically_clean(&resolved).to_string_lossy(),
            }));
        }
    }
    Value::Array(discovered)
}
