use serde_json::{json, Value};
use std::fs;

use crate::platform::{copy_path_recursive, normalize_fs_path, safe_remove_path};
use crate::runtimes::AppPaths;

pub fn get_default_toolkit_sources(paths: &AppPaths) -> Value {
    json!({
        "bakitPath": paths.toolkits_dir().join("BAKit").to_string_lossy()
    })
}

pub fn check_toolkit_status(project_path: &str, name: &str, source_path: Option<&str>) -> Value {
    let target_path = normalize_fs_path(project_path).join(name);
    if let Some(src) = source_path.filter(|s| !s.is_empty()) {
        let src_p = normalize_fs_path(src);
        if src_p.exists() {
            if src_p.is_dir() {
                if !target_path.exists() {
                    return json!({ "exists": false });
                }
                let Ok(entries) = fs::read_dir(&src_p) else {
                    return json!({ "exists": false });
                };
                let items: Vec<_> = entries.flatten().collect();
                if items.is_empty() {
                    return json!({ "exists": target_path.exists() });
                }
                for item in items {
                    if !target_path.join(item.file_name()).exists() {
                        return json!({ "exists": false });
                    }
                }
                return json!({ "exists": true });
            }
            return json!({ "exists": target_path.exists() });
        }
    }
    json!({ "exists": target_path.exists() })
}

pub fn deploy_toolkit(
    project_path: &str,
    name: &str,
    source_path: &str,
    preserve_existing: bool,
) -> Value {
    let src_p = normalize_fs_path(source_path);
    let dest_p = normalize_fs_path(project_path).join(name);

    if !src_p.exists() {
        return json!({
            "success": false,
            "error": format!("Source path does not exist: {source_path}")
        });
    }

    let result: Result<(), String> = (|| {
        if src_p.is_dir() {
            fs::create_dir_all(&dest_p).map_err(|e| e.to_string())?;
            for entry in fs::read_dir(&src_p).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                let item_src = entry.path();
                let item_dest = dest_p.join(entry.file_name());
                if item_dest.exists() {
                    if preserve_existing {
                        continue;
                    }
                    safe_remove_path(&item_dest)?;
                }
                copy_path_recursive(&item_src, &item_dest)?;
            }
        } else {
            if let Some(parent) = dest_p.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            if dest_p.exists() {
                safe_remove_path(&dest_p)?;
            }
            fs::copy(&src_p, &dest_p).map_err(|e| e.to_string())?;
        }
        Ok(())
    })();

    match result {
        Ok(()) => json!({ "success": true }),
        Err(err) => json!({ "success": false, "error": err }),
    }
}

pub fn remove_toolkit(project_path: &str, name: &str, source_path: Option<&str>) -> Value {
    let dest_p = normalize_fs_path(project_path).join(name);
    let result: Result<(), String> = (|| {
        if let Some(src) = source_path.filter(|s| !s.is_empty()) {
            let src_p = normalize_fs_path(src);
            if src_p.exists() && src_p.is_dir() {
                if dest_p.exists() {
                    for entry in fs::read_dir(&src_p).map_err(|e| e.to_string())? {
                        let entry = entry.map_err(|e| e.to_string())?;
                        let item_dest = dest_p.join(entry.file_name());
                        if item_dest.exists() {
                            safe_remove_path(&item_dest)?;
                        }
                    }
                    if let Ok(mut rem) = fs::read_dir(&dest_p) {
                        if rem.next().is_none() {
                            let _ = safe_remove_path(&dest_p);
                        }
                    }
                }
                return Ok(());
            }
        }
        if dest_p.exists() {
            safe_remove_path(&dest_p)?;
        }
        Ok(())
    })();

    match result {
        Ok(()) => json!({ "success": true }),
        Err(err) => json!({ "success": false, "error": err }),
    }
}
