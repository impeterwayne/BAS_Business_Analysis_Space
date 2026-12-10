use regex::Regex;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use crate::platform::{home_dir, is_any_os_absolute, normalize_fs_path, safe_remove_path};
use crate::runtimes::AppPaths;

pub const MOBILERUN_SERVER_NAME: &str = "mobilerun";
pub const MOBILERUN_PACKAGE: &str = "@impeterwayne/mobilerun-mcp@latest";
pub const FIGMA_SERVER_NAME: &str = "figma-mcp-android";
pub const FIGMA_PACKAGE: &str = "@impeterwayne/figma-mcp-android@latest";

const AGENTS_MD_START: &str = "<!-- bakit:orchestrate:start -->";
const AGENTS_MD_END: &str = "<!-- bakit:orchestrate:end -->";

static RE_AGENTS_MD_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)<!-- bakit:orchestrate:start -->[\s\S]*?<!-- bakit:orchestrate:end -->\r?\n?").unwrap()
});

pub fn get_antigravity_mcp_config_path() -> PathBuf {
    let gemini_dir = home_dir().join(".gemini");
    let current_dir = gemini_dir.join("config");
    if current_dir.exists() {
        current_dir.join("mcp_config.json")
    } else {
        gemini_dir.join("antigravity").join("mcp_config.json")
    }
}

fn workspace_mobilerun_config_path(project_path: &str) -> PathBuf {
    Path::new(project_path)
        .join(".agents")
        .join("plugins")
        .join("mobilerun")
        .join("mcp_config.json")
}

fn workspace_figma_config_path(project_path: &str) -> PathBuf {
    Path::new(project_path)
        .join(".agents")
        .join("plugins")
        .join("figma")
        .join("mcp_config.json")
}

fn read_mcp_config(config_path: &Path) -> Result<Value, String> {
    if !config_path.exists() {
        return Ok(json!({ "mcpServers": {} }));
    }
    let raw = fs::read_to_string(config_path).map_err(|e| e.to_string())?;
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    if stripped.trim().is_empty() {
        return Ok(json!({ "mcpServers": {} }));
    }
    let mut cfg: Value = serde_json::from_str(stripped).map_err(|e| e.to_string())?;
    if !cfg.get("mcpServers").map(|v| v.is_object()).unwrap_or(false) {
        cfg["mcpServers"] = Value::Object(Map::new());
    }
    Ok(cfg)
}

fn write_mcp_config(config_path: &Path, cfg: &Value) -> Result<(), String> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if config_path.exists() {
        let bak = PathBuf::from(format!("{}.bak", config_path.display()));
        let _ = fs::copy(config_path, bak);
    }
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?
    );
    fs::write(config_path, text).map_err(|e| e.to_string())
}

fn npx_server_entry(paths: &AppPaths, existing: Option<&Value>, pkg: &str) -> Value {
    let launch = paths.npx_launch(&["-y", pkg]);
    let mut obj = existing
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    obj.insert("command".into(), Value::String(launch.command));
    obj.insert(
        "args".into(),
        Value::Array(launch.args.into_iter().map(Value::String).collect()),
    );
    if let Some(launch_env) = launch.env {
        let mut env_obj = obj
            .get("env")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        for (k, v) in launch_env {
            env_obj.insert(k, Value::String(v));
        }
        obj.insert("env".into(), Value::Object(env_obj));
    }
    Value::Object(obj)
}

fn is_stale_entry(entry: &Value) -> bool {
    let Some(command) = entry.get("command").and_then(|v| v.as_str()) else {
        return false;
    };
    let mut files = vec![command.to_string()];
    if let Some(args) = entry.get("args").and_then(|v| v.as_array()) {
        for a in args {
            if let Some(s) = a.as_str() {
                if s.ends_with("npx-cli.js") {
                    files.push(s.to_string());
                }
            }
        }
    }
    files
        .into_iter()
        .any(|f| is_any_os_absolute(&f) && !Path::new(&f).exists())
}

fn repair_server_entry(paths: &AppPaths, config_path: &Path, server_name: &str, pkg: &str) -> Result<bool, String> {
    let mut cfg = read_mcp_config(config_path)?;
    let Some(entry) = cfg
        .get("mcpServers")
        .and_then(|m| m.get(server_name))
        .cloned()
    else {
        return Ok(false);
    };
    if is_stale_entry(&entry) {
        let repaired = npx_server_entry(paths, Some(&entry), pkg);
        cfg["mcpServers"][server_name] = repaired;
        write_mcp_config(config_path, &cfg)?;
    }
    Ok(true)
}

fn is_globally_registered_mobilerun(global_config_path: &Path) -> bool {
    read_mcp_config(global_config_path)
        .ok()
        .and_then(|cfg| cfg.get("mcpServers")?.get(MOBILERUN_SERVER_NAME).cloned())
        .is_some()
}

pub fn get_mobilerun_mcp_status(paths: &AppPaths, project_path: &str) -> Value {
    let config_path = workspace_mobilerun_config_path(project_path);
    let global_config_path = get_antigravity_mcp_config_path();
    let global_registered = is_globally_registered_mobilerun(&global_config_path);
    match repair_server_entry(paths, &config_path, MOBILERUN_SERVER_NAME, MOBILERUN_PACKAGE) {
        Ok(registered) => json!({
            "registered": registered,
            "configPath": config_path.to_string_lossy(),
            "pythonPath": "npx",
            "globalRegistered": global_registered,
            "globalConfigPath": global_config_path.to_string_lossy(),
        }),
        Err(err) => json!({
            "registered": false,
            "configPath": config_path.to_string_lossy(),
            "pythonPath": Value::Null,
            "globalRegistered": global_registered,
            "globalConfigPath": global_config_path.to_string_lossy(),
            "error": format!("Invalid JSON in {}: {err}", config_path.display()),
        }),
    }
}

pub fn register_mobilerun_mcp(paths: &AppPaths, project_path: &str) -> Value {
    let config_path = workspace_mobilerun_config_path(project_path);
    let global_registered = is_globally_registered_mobilerun(&get_antigravity_mcp_config_path());
    let res: Result<(), String> = (|| {
        let plugin_dir = config_path.parent().ok_or("Invalid plugin dir")?;
        fs::create_dir_all(plugin_dir).map_err(|e| e.to_string())?;
        let plugin_json = json!({
            "name": "mobilerun",
            "description": "BAKit: drives a connected Android device for competitor app analysis (mobilerun MCP)."
        });
        fs::write(
            plugin_dir.join("plugin.json"),
            format!("{}\n", serde_json::to_string_pretty(&plugin_json).map_err(|e| e.to_string())?),
        )
        .map_err(|e| e.to_string())?;
        let mut cfg = read_mcp_config(&config_path)?;
        let existing = cfg.get("mcpServers").and_then(|m| m.get(MOBILERUN_SERVER_NAME)).cloned();
        cfg["mcpServers"][MOBILERUN_SERVER_NAME] = npx_server_entry(paths, existing.as_ref(), MOBILERUN_PACKAGE);
        write_mcp_config(&config_path, &cfg)
    })();

    match res {
        Ok(()) => json!({
            "success": true,
            "configPath": config_path.to_string_lossy(),
            "globalRegistered": global_registered,
        }),
        Err(err) => json!({
            "success": false,
            "error": err,
            "configPath": config_path.to_string_lossy(),
            "globalRegistered": global_registered,
        }),
    }
}

pub fn unregister_mobilerun_mcp(project_path: &str) -> Value {
    let plugin_dir = Path::new(project_path).join(".agents").join("plugins").join("mobilerun");
    match safe_remove_path(&plugin_dir) {
        Ok(()) => {
            if let Some(plugins_dir) = plugin_dir.parent() {
                if let Ok(mut entries) = fs::read_dir(plugins_dir) {
                    if entries.next().is_none() {
                        let _ = fs::remove_dir(plugins_dir);
                    }
                }
            }
            json!({
                "success": true,
                "configPath": plugin_dir.join("mcp_config.json").to_string_lossy(),
            })
        }
        Err(err) => json!({ "success": false, "error": err }),
    }
}

pub fn unregister_global_mobilerun_mcp() -> Value {
    let config_path = get_antigravity_mcp_config_path();
    let res: Result<(), String> = (|| {
        let mut cfg = read_mcp_config(&config_path)?;
        if let Some(servers) = cfg.get_mut("mcpServers").and_then(|v| v.as_object_mut()) {
            if servers.remove(MOBILERUN_SERVER_NAME).is_some() {
                write_mcp_config(&config_path, &cfg)?;
            }
        }
        Ok(())
    })();
    match res {
        Ok(()) => json!({ "success": true, "configPath": config_path.to_string_lossy() }),
        Err(err) => json!({ "success": false, "error": err, "configPath": config_path.to_string_lossy() }),
    }
}

fn find_global_figma_config() -> Option<PathBuf> {
    let config_path = get_antigravity_mcp_config_path();
    let cfg = read_mcp_config(&config_path).ok()?;
    let servers = cfg.get("mcpServers")?.as_object()?;
    let found = servers.iter().any(|(name, entry)| {
        if entry.get("disabled").and_then(|v| v.as_bool()).unwrap_or(false) {
            return false;
        }
        let cmd = entry.get("command").and_then(|v| v.as_str()).unwrap_or("");
        let args = entry
            .get("args")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let combined = format!("{cmd} {args}");
        name == FIGMA_SERVER_NAME || combined.contains("figma-mcp-android")
    });
    found.then_some(config_path)
}

pub fn get_figma_mcp_status(paths: &AppPaths, project_path: &str) -> Value {
    let config_path = workspace_figma_config_path(project_path);
    let global_config = find_global_figma_config();
    let global_registered = global_config.is_some();
    let global_str = global_config.as_ref().map(|p| p.to_string_lossy().into_owned());
    match repair_server_entry(paths, &config_path, FIGMA_SERVER_NAME, FIGMA_PACKAGE) {
        Ok(registered) => json!({
            "registered": registered,
            "configPath": config_path.to_string_lossy(),
            "globalRegistered": global_registered,
            "globalConfigPath": global_str,
        }),
        Err(err) => json!({
            "registered": false,
            "configPath": config_path.to_string_lossy(),
            "globalRegistered": global_registered,
            "globalConfigPath": global_str,
            "error": format!("Invalid JSON in {}: {err}", config_path.display()),
        }),
    }
}

pub fn register_figma_mcp(paths: &AppPaths, project_path: &str) -> Value {
    let config_path = workspace_figma_config_path(project_path);
    if let Some(global_cfg) = find_global_figma_config() {
        return json!({
            "success": true,
            "skipped": true,
            "configPath": config_path.to_string_lossy(),
            "globalConfigPath": global_cfg.to_string_lossy(),
        });
    }
    let res: Result<(), String> = (|| {
        let plugin_dir = config_path.parent().ok_or("Invalid plugin dir")?;
        fs::create_dir_all(plugin_dir).map_err(|e| e.to_string())?;
        let plugin_json = json!({
            "name": "figma",
            "description": "BAKit: reads the Figma design open in Figma Desktop (figma-mcp-android plugin bridge) for BA analysis."
        });
        fs::write(
            plugin_dir.join("plugin.json"),
            format!("{}\n", serde_json::to_string_pretty(&plugin_json).map_err(|e| e.to_string())?),
        )
        .map_err(|e| e.to_string())?;
        let mut cfg = read_mcp_config(&config_path)?;
        let existing = cfg.get("mcpServers").and_then(|m| m.get(FIGMA_SERVER_NAME)).cloned();
        cfg["mcpServers"][FIGMA_SERVER_NAME] = npx_server_entry(paths, existing.as_ref(), FIGMA_PACKAGE);
        write_mcp_config(&config_path, &cfg)
    })();

    match res {
        Ok(()) => json!({
            "success": true,
            "skipped": false,
            "configPath": config_path.to_string_lossy(),
            "globalConfigPath": Value::Null,
        }),
        Err(err) => json!({
            "success": false,
            "error": err,
            "configPath": config_path.to_string_lossy(),
        }),
    }
}

pub fn unregister_figma_mcp(project_path: &str) -> Value {
    let plugin_dir = Path::new(project_path).join(".agents").join("plugins").join("figma");
    match safe_remove_path(&plugin_dir) {
        Ok(()) => {
            if let Some(plugins_dir) = plugin_dir.parent() {
                if let Ok(mut entries) = fs::read_dir(plugins_dir) {
                    if entries.next().is_none() {
                        let _ = fs::remove_dir(plugins_dir);
                    }
                }
            }
            json!({
                "success": true,
                "configPath": plugin_dir.join("mcp_config.json").to_string_lossy(),
                "globalConfigPath": find_global_figma_config().map(|p| p.to_string_lossy().into_owned()),
            })
        }
        Err(err) => json!({ "success": false, "error": err }),
    }
}

pub fn get_agents_md_block_status(project_path: &str, source_path: &str) -> Value {
    let agents_md_path = normalize_fs_path(project_path).join("AGENTS.md");
    let src = normalize_fs_path(source_path);
    let source_exists = src.exists();
    if !agents_md_path.exists() {
        return json!({
            "installed": false,
            "current": false,
            "sourceExists": source_exists,
            "agentsMdPath": agents_md_path.to_string_lossy(),
        });
    }
    let content = fs::read_to_string(&agents_md_path).unwrap_or_default();
    let Some(m) = RE_AGENTS_MD_BLOCK.find(&content) else {
        return json!({
            "installed": false,
            "current": false,
            "sourceExists": source_exists,
            "agentsMdPath": agents_md_path.to_string_lossy(),
        });
    };
    let current = source_exists
        && fs::read_to_string(&src)
            .map(|s| m.as_str().contains(s.trim()))
            .unwrap_or(false);
    json!({
        "installed": true,
        "current": current,
        "sourceExists": source_exists,
        "agentsMdPath": agents_md_path.to_string_lossy(),
    })
}

pub fn apply_agents_md_block(project_path: &str, source_path: &str) -> Value {
    let agents_md_path = normalize_fs_path(project_path).join("AGENTS.md");
    let src = normalize_fs_path(source_path);
    if !src.exists() {
        return json!({
            "success": false,
            "error": format!("Source not found: {source_path}"),
            "agentsMdPath": agents_md_path.to_string_lossy(),
        });
    }
    let src_content = match fs::read_to_string(&src) {
        Ok(c) => c,
        Err(err) => {
            return json!({
                "success": false,
                "error": err.to_string(),
                "agentsMdPath": agents_md_path.to_string_lossy(),
            });
        }
    };
    let block = format!("{AGENTS_MD_START}\n{}\n{AGENTS_MD_END}\n", src_content.trim());
    let created = !agents_md_path.exists();
    let existing = if created {
        String::new()
    } else {
        fs::read_to_string(&agents_md_path).unwrap_or_default()
    };

    let next = if RE_AGENTS_MD_BLOCK.is_match(&existing) {
        RE_AGENTS_MD_BLOCK.replace(&existing, block.as_str()).into_owned()
    } else if !existing.trim().is_empty() {
        format!("{block}\n{existing}")
    } else {
        block
    };

    match fs::write(&agents_md_path, next) {
        Ok(()) => json!({
            "success": true,
            "created": created,
            "agentsMdPath": agents_md_path.to_string_lossy(),
        }),
        Err(err) => json!({
            "success": false,
            "error": err.to_string(),
            "agentsMdPath": agents_md_path.to_string_lossy(),
        }),
    }
}

pub fn remove_agents_md_block(project_path: &str) -> Value {
    let agents_md_path = normalize_fs_path(project_path).join("AGENTS.md");
    if !agents_md_path.exists() {
        return json!({
            "success": true,
            "deleted": false,
            "agentsMdPath": agents_md_path.to_string_lossy(),
        });
    }
    let existing = match fs::read_to_string(&agents_md_path) {
        Ok(c) => c,
        Err(err) => {
            return json!({
                "success": false,
                "error": err.to_string(),
                "agentsMdPath": agents_md_path.to_string_lossy(),
            });
        }
    };
    let rest = RE_AGENTS_MD_BLOCK.replace(&existing, "");
    let rest_trimmed = rest.trim_start();
    if rest_trimmed.trim().is_empty() {
        match fs::remove_file(&agents_md_path) {
            Ok(()) => json!({
                "success": true,
                "deleted": true,
                "agentsMdPath": agents_md_path.to_string_lossy(),
            }),
            Err(err) => json!({
                "success": false,
                "error": err.to_string(),
                "agentsMdPath": agents_md_path.to_string_lossy(),
            }),
        }
    } else {
        match fs::write(&agents_md_path, rest_trimmed) {
            Ok(()) => json!({
                "success": true,
                "deleted": false,
                "agentsMdPath": agents_md_path.to_string_lossy(),
            }),
            Err(err) => json!({
                "success": false,
                "error": err.to_string(),
                "agentsMdPath": agents_md_path.to_string_lossy(),
            }),
        }
    }
}
