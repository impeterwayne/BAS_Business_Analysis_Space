use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::platform::{
    copy_path_recursive, exe_name, find_on_path, path_delimiter, python_default_command,
    safe_remove_path, IS_MAC, IS_WIN,
};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub resource_dir: PathBuf,
    pub dev_repo_dir: Option<PathBuf>,
    pub user_data_dir: PathBuf,
    pub is_packaged: bool,
}

impl AppPaths {
    pub fn toolkits_dir(&self) -> PathBuf {
        let bundled = self.resource_dir.join("toolkits");
        if self.is_packaged && bundled.exists() {
            return bundled;
        }
        if let Some(repo) = &self.dev_repo_dir {
            let dev = repo.join("toolkits");
            if dev.exists() {
                return dev;
            }
        }
        if bundled.exists() {
            return bundled;
        }
        std::env::current_dir().unwrap_or_default().join("toolkits")
    }

    pub fn obsidian_config_template_dir(&self) -> PathBuf {
        let bundled = self.resource_dir.join("obsidian-config");
        if self.is_packaged && bundled.exists() {
            return bundled;
        }
        if let Some(repo) = &self.dev_repo_dir {
            let dev = repo.join("resources").join("obsidian-config");
            if dev.exists() {
                return dev;
            }
        }
        if bundled.exists() {
            return bundled;
        }
        std::env::current_dir()
            .unwrap_or_default()
            .join("resources")
            .join("obsidian-config")
    }

    pub fn runtimes_root(&self) -> Option<PathBuf> {
        let runtime_key = format!(
            "{}-{}",
            if IS_WIN { "win" } else if IS_MAC { "mac" } else { "linux" },
            crate::domain::update::current_node_arch()
        );
        let mut candidates = vec![
            self.resource_dir.join("runtimes").join(&runtime_key),
            self.resource_dir.join("runtimes"),
        ];
        if let Some(repo) = &self.dev_repo_dir {
            candidates.push(repo.join("runtimes").join(&runtime_key));
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("runtimes").join(&runtime_key));
        }
        candidates.into_iter().find(|d| d.exists())
    }

    pub fn bundled_scrcpy_dir(&self) -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(root) = self.runtimes_root() {
            candidates.push(root.join("scrcpy"));
            candidates.push(root.join("platform-tools"));
        }
        candidates.push(
            self.toolkits_dir()
                .join("ReaKit")
                .join("core")
                .join("scrcpy_cli")
                .join("vendor")
                .join("scrcpy"),
        );
        candidates.into_iter().find(|d| d.exists())
    }

    pub fn bundled_adb(&self) -> Option<PathBuf> {
        let p = self.bundled_scrcpy_dir()?.join(exe_name("adb"));
        p.exists().then_some(p)
    }

    pub fn bundled_scrcpy(&self) -> Option<PathBuf> {
        let p = self.bundled_scrcpy_dir()?.join(exe_name("scrcpy"));
        p.exists().then_some(p)
    }

    pub fn bundled_scrcpy_server(&self) -> Option<PathBuf> {
        let dir = self.bundled_scrcpy_dir()?;
        let plain = dir.join("scrcpy-server");
        if plain.exists() {
            return Some(plain);
        }
        let jar = dir.join("scrcpy-server.jar");
        jar.exists().then_some(jar)
    }

    fn bundled_python_bin_dir(&self) -> Option<PathBuf> {
        let root = self.runtimes_root()?;
        Some(if IS_WIN {
            root.join("python")
        } else {
            root.join("python").join("bin")
        })
    }

    pub fn bundled_python(&self) -> Option<PathBuf> {
        let dir = self.bundled_python_bin_dir()?;
        let p = dir.join(if IS_WIN { "python.exe" } else { "python3" });
        p.exists().then_some(p)
    }

    pub fn bundled_java_home(&self) -> Option<PathBuf> {
        let root = self.runtimes_root()?;
        let home = if IS_MAC {
            root.join("java").join("Contents").join("Home")
        } else {
            root.join("java")
        };
        let java_bin = home.join("bin").join(exe_name("java"));
        java_bin.exists().then_some(home)
    }

    pub fn python_command(&self) -> String {
        self.bundled_python()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| python_default_command().to_string())
    }

    fn node_bin_dir(node_dir: &Path) -> PathBuf {
        if IS_WIN {
            node_dir.to_path_buf()
        } else {
            node_dir.join("bin")
        }
    }

    fn node_executable(node_dir: &Path) -> PathBuf {
        Self::node_bin_dir(node_dir).join(exe_name("node"))
    }

    fn npx_cli(node_dir: &Path) -> PathBuf {
        if IS_WIN {
            node_dir.join("node_modules").join("npm").join("bin").join("npx-cli.js")
        } else {
            node_dir.join("lib").join("node_modules").join("npm").join("bin").join("npx-cli.js")
        }
    }

    pub fn bundled_node_dir(&self) -> Option<PathBuf> {
        let dir = self.runtimes_root()?.join("node");
        if Self::node_executable(&dir).exists() && Self::npx_cli(&dir).exists() {
            Some(dir)
        } else {
            None
        }
    }

    fn read_node_version(node_dir: &Path) -> String {
        fs::read_to_string(node_dir.join(".version"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }

    pub fn stable_node_dir(&self) -> Option<PathBuf> {
        let src = self.bundled_node_dir()?;
        if !self.is_packaged {
            return Some(src);
        }
        let runtimes_dir = self.user_data_dir.join("runtimes");
        let dest = runtimes_dir.join("node");
        let dest_ready = Self::node_executable(&dest).exists() && Self::npx_cli(&dest).exists();
        if dest_ready && Self::read_node_version(&dest) == Self::read_node_version(&src) {
            return Some(dest);
        }

        let staging = runtimes_dir.join("node.new");
        let old = runtimes_dir.join("node.old");
        let _ = safe_remove_path(&staging);
        let _ = safe_remove_path(&old);
        if fs::create_dir_all(&runtimes_dir).is_ok()
            && copy_path_recursive(&src, &staging).is_ok()
        {
            if dest.exists() {
                let _ = fs::rename(&dest, &old);
            }
            if fs::rename(&staging, &dest).is_ok() {
                let _ = safe_remove_path(&old);
                return Some(dest);
            }
        }
        let _ = safe_remove_path(&staging);
        dest_ready.then_some(dest)
    }

    pub fn with_bundled_runtimes(&self, base_env: &HashMap<String, String>) -> HashMap<String, String> {
        let mut out = base_env.clone();
        let java_home = self.bundled_java_home();
        let python_dir = self.bundled_python().and_then(|_| self.bundled_python_bin_dir());
        let scrcpy_dir = self.bundled_scrcpy_dir();
        let adb_path = self.bundled_adb();
        let scrcpy_server = self.bundled_scrcpy_server();

        let mut dirs: Vec<String> = Vec::new();
        if let Some(py) = &python_dir {
            dirs.push(py.to_string_lossy().into_owned());
            if IS_WIN {
                dirs.push(py.join("Scripts").to_string_lossy().into_owned());
            }
        }
        if let Some(jh) = &java_home {
            dirs.push(jh.join("bin").to_string_lossy().into_owned());
        }
        if let Some(sd) = &scrcpy_dir {
            dirs.push(sd.to_string_lossy().into_owned());
        }

        let mut fallback_dirs = Vec::new();
        if let Some(nd) = self.bundled_node_dir() {
            fallback_dirs.push(Self::node_bin_dir(&nd).to_string_lossy().into_owned());
        }

        if !dirs.is_empty() || !fallback_dirs.is_empty() {
            let path_key = out
                .keys()
                .find(|k| k.eq_ignore_ascii_case("PATH"))
                .cloned()
                .unwrap_or_else(|| "PATH".to_string());
            let mut parts = dirs;
            if let Some(existing) = out.get(&path_key).filter(|s| !s.is_empty()) {
                parts.push(existing.clone());
            }
            parts.extend(fallback_dirs);
            out.insert(path_key, parts.join(path_delimiter()));
        }

        if let Some(jh) = java_home {
            out.insert("JAVA_HOME".to_string(), jh.to_string_lossy().into_owned());
        }
        if let Some(adb) = adb_path {
            let existing = out.get("ADB_PATH").or_else(|| out.get("ADB")).cloned().unwrap_or_default();
            let stale = existing.is_empty()
                || !Path::new(&existing).exists()
                || existing.to_lowercase().contains("reakit");
            if stale {
                let s = adb.to_string_lossy().into_owned();
                out.insert("ADB_PATH".to_string(), s.clone());
                out.insert("ADB".to_string(), s);
            }
        }
        if let Some(srv) = scrcpy_server {
            let existing = out.get("SCRCPY_SERVER_PATH").cloned().unwrap_or_default();
            let stale = existing.is_empty()
                || !Path::new(&existing).exists()
                || existing.to_lowercase().contains("reakit");
            if stale {
                out.insert("SCRCPY_SERVER_PATH".to_string(), srv.to_string_lossy().into_owned());
                out.entry("SCRCPY_SERVER_VERSION".to_string())
                    .or_insert_with(|| "4.1".to_string());
            }
        }
        out
    }

    pub fn npx_launch(&self, npx_args: &[&str]) -> NpxLaunch {
        if let Some(node_dir) = self.stable_node_dir() {
            let cur_path = std::env::var("PATH").unwrap_or_default();
            let mut parts = vec![Self::node_bin_dir(&node_dir).to_string_lossy().into_owned()];
            if !cur_path.is_empty() {
                parts.push(cur_path);
            }
            let mut args = vec![Self::npx_cli(&node_dir).to_string_lossy().into_owned()];
            args.extend(npx_args.iter().map(|s| (*s).to_string()));
            let mut env = HashMap::new();
            env.insert("PATH".to_string(), parts.join(path_delimiter()));
            return NpxLaunch {
                command: Self::node_executable(&node_dir).to_string_lossy().into_owned(),
                args,
                env: Some(env),
            };
        }

        if IS_WIN {
            let mut args = vec!["/c".to_string(), "npx".to_string()];
            args.extend(npx_args.iter().map(|s| (*s).to_string()));
            return NpxLaunch {
                command: "cmd".to_string(),
                args,
                env: None,
            };
        }

        NpxLaunch {
            command: find_on_path("npx", false).unwrap_or_else(|| "npx".to_string()),
            args: npx_args.iter().map(|s| (*s).to_string()).collect(),
            env: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NpxLaunch {
    pub command: String,
    pub args: Vec<String>,
    pub env: Option<HashMap<String, String>>,
}
