use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use crate::platform::{find_on_path, home_dir, local_data_dir, IS_MAC, IS_WIN};

pub struct DiscoverSpec {
    pub match_fn: fn(&str) -> bool,
    pub executables: &'static [&'static str],
}

static RE_AGY_IDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)antigravity[\s._-]*ide").unwrap());
static RE_AGY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)antigravity").unwrap());
static RE_CLI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bcli\b|[-_]cli").unwrap());
static RE_EXEC_TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""(?:[^"\\]|\\.)*"|\S+"#).unwrap());
static RE_ENV_ASSIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*=").unwrap());
static RE_DESKTOP_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^Name=(.*)$").unwrap());
static RE_DESKTOP_EXEC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^Exec=(.*)$").unwrap());

fn is_antigravity_ide(name: &str) -> bool {
    RE_AGY_IDE.is_match(name)
}

fn is_antigravity_agent(name: &str) -> bool {
    RE_AGY.is_match(name) && !is_antigravity_ide(name) && !RE_CLI.is_match(name)
}

pub fn antigravity_ide_spec() -> DiscoverSpec {
    DiscoverSpec {
        match_fn: is_antigravity_ide,
        executables: if IS_WIN {
            &["Antigravity IDE.exe", "antigravity-ide.exe", "bin\\antigravity-ide.cmd"]
        } else if IS_MAC {
            &[]
        } else {
            &["bin/antigravity-ide", "antigravity-ide"]
        },
    }
}

pub fn antigravity_agent_spec() -> DiscoverSpec {
    DiscoverSpec {
        match_fn: is_antigravity_agent,
        executables: if IS_WIN {
            &["Antigravity.exe", "antigravity.exe"]
        } else if IS_MAC {
            &[]
        } else {
            &["antigravity"]
        },
    }
}

fn mtime_ms(p: &Path) -> u128 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn subdirs(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| {
            let p = e.path();
            p.is_dir()
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

pub fn install_parent_dirs() -> Vec<PathBuf> {
    let home = home_dir();
    let program_files = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".to_string());
    let program_files_x86 =
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".to_string());
    let user_dirs = vec![
        home.join("Tools"),
        home.join("tools"),
        home.join("Applications"),
        home.join("Apps"),
        home.join("apps"),
        home.join("Programs"),
        home.join("opt"),
        home.join("Downloads"),
        home.clone(),
    ];

    let mut out = Vec::new();
    if IS_WIN {
        out.push(local_data_dir().join("Programs"));
        out.push(local_data_dir());
        out.push(PathBuf::from(program_files));
        out.push(PathBuf::from(program_files_x86));
    } else if IS_MAC {
        out.push(PathBuf::from("/Applications"));
    } else {
        out.push(local_data_dir());
        out.push(PathBuf::from("/opt"));
        out.push(PathBuf::from("/usr/share"));
        out.push(PathBuf::from("/usr/local/share"));
        out.push(PathBuf::from("/usr/lib"));
    }
    out.extend(user_dirs);
    out
}

fn executable_in(root: &Path, spec: &DiscoverSpec) -> Option<PathBuf> {
    if IS_MAC {
        if root.to_string_lossy().to_ascii_lowercase().ends_with(".app") {
            return Some(root.to_path_buf());
        }
        let bundle = subdirs(root)
            .into_iter()
            .find(|name| name.to_ascii_lowercase().ends_with(".app") && (spec.match_fn)(name))?;
        return Some(root.join(bundle));
    }
    let mut dirs = vec![root.to_path_buf()];
    for sub in subdirs(root) {
        dirs.push(root.join(sub));
    }
    for dir in dirs {
        for rel in spec.executables {
            let exe = dir.join(rel);
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

fn scan_install_dirs(spec: &DiscoverSpec) -> Vec<String> {
    let mut hits: Vec<(PathBuf, u128)> = Vec::new();
    let mut seen_parents = HashSet::new();
    for parent in install_parent_dirs() {
        if !seen_parents.insert(parent.clone()) {
            continue;
        }
        for name in subdirs(&parent) {
            if !(spec.match_fn)(&name) {
                continue;
            }
            let root = parent.join(&name);
            if let Some(exe) = executable_in(&root, spec) {
                hits.push((exe, mtime_ms(&root)));
            }
        }
    }
    hits.sort_by(|a, b| b.1.cmp(&a.1));
    hits.into_iter()
        .map(|(p, _)| p.to_string_lossy().into_owned())
        .collect()
}

fn desktop_entry_dirs() -> Vec<PathBuf> {
    let home = home_dir();
    let data_home = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("share"));
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());

    let mut dirs = vec![data_home.join("applications")];
    for d in data_dirs.split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(d).join("applications"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    dirs.push(PathBuf::from("/var/lib/snapd/desktop/applications"));
    dirs
}

pub fn exec_program(exec_line: &str) -> Option<String> {
    for m in RE_EXEC_TOKEN.find_iter(exec_line) {
        let mut token = m.as_str().to_string();
        if token.starts_with('"') && token.ends_with('"') && token.len() >= 2 {
            token = token[1..token.len() - 1].to_string();
        }
        let mut unescaped = String::with_capacity(token.len());
        let mut chars = token.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(next) = chars.next() {
                    unescaped.push(next);
                }
            } else {
                unescaped.push(c);
            }
        }
        if unescaped == "env" || RE_ENV_ASSIGN.is_match(&unescaped) {
            continue;
        }
        if !unescaped.is_empty() {
            return Some(unescaped);
        }
    }
    None
}

fn scan_desktop_entries(spec: &DiscoverSpec) -> Vec<String> {
    if IS_WIN || IS_MAC {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut seen_dirs = HashSet::new();
    for dir in desktop_entry_dirs() {
        if !seen_dirs.insert(dir.clone()) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if !file_name.ends_with(".desktop") {
                continue;
            }
            let Ok(content) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let name = RE_DESKTOP_NAME
                .captures(&content)
                .map(|c| c[1].trim().to_string())
                .unwrap_or_default();
            let stem = file_name.trim_end_matches(".desktop");
            if !(spec.match_fn)(stem) && !(spec.match_fn)(&name) {
                continue;
            }
            let Some(exec_line) = RE_DESKTOP_EXEC.captures(&content).map(|c| c[1].to_string()) else {
                continue;
            };
            let Some(program) = exec_program(&exec_line) else {
                continue;
            };
            let exe = if Path::new(&program).is_absolute() {
                Some(program)
            } else {
                find_on_path(&program, false)
            };
            if let Some(exe_path) = exe {
                if Path::new(&exe_path).is_file() {
                    found.push(exe_path);
                }
            }
        }
    }
    found
}

pub fn discover_installs(spec: &DiscoverSpec) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in scan_install_dirs(spec).into_iter().chain(scan_desktop_entries(spec)) {
        if seen.insert(p.clone()) {
            out.push(p);
        }
    }
    out
}
