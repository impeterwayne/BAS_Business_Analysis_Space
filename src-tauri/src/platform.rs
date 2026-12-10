use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const IS_WIN: bool = cfg!(target_os = "windows");
pub const IS_MAC: bool = cfg!(target_os = "macos");
pub const IS_LINUX: bool = cfg!(target_os = "linux");

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn local_data_dir() -> PathBuf {
    if IS_WIN {
        if let Ok(v) = std::env::var("LOCALAPPDATA") {
            if !v.trim().is_empty() {
                return PathBuf::from(v);
            }
        }
        return home_dir().join("AppData").join("Local");
    }
    if IS_MAC {
        return home_dir().join("Library").join("Application Support");
    }
    if let Ok(v) = std::env::var("XDG_DATA_HOME") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    home_dir().join(".local").join("share")
}

pub fn roaming_config_dir() -> PathBuf {
    if IS_WIN {
        if let Ok(v) = std::env::var("APPDATA") {
            if !v.trim().is_empty() {
                return PathBuf::from(v);
            }
        }
        return home_dir().join("AppData").join("Roaming");
    }
    if IS_MAC {
        return home_dir().join("Library").join("Application Support");
    }
    if let Ok(v) = std::env::var("XDG_CONFIG_HOME") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    home_dir().join(".config")
}

pub fn exe_name(name: &str) -> String {
    if IS_WIN {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

pub fn python_default_command() -> &'static str {
    if IS_WIN { "python" } else { "python3" }
}

pub fn venv_executable(venv_dir: &Path, name: &str) -> PathBuf {
    if IS_WIN {
        venv_dir.join("Scripts").join(format!("{name}.exe"))
    } else {
        venv_dir.join("bin").join(name)
    }
}

pub fn configure_hidden_std(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd;
}

pub fn configure_hidden_tokio(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd;
}

pub fn find_all_on_path(command: &str) -> Vec<PathBuf> {
    if command.trim().is_empty() {
        return Vec::new();
    }
    match which::which_all(command) {
        Ok(iter) => iter.collect(),
        Err(_) => Vec::new(),
    }
}

pub fn find_on_path(command: &str, prefer_scripts: bool) -> Option<String> {
    let matches = find_all_on_path(command);
    if matches.is_empty() {
        return None;
    }
    if !IS_WIN {
        return matches
            .into_iter()
            .find(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned());
    }
    let scripts = matches.iter().find(|p| {
        p.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
            .unwrap_or(false)
    });
    let exes = matches.iter().find(|p| {
        p.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("exe"))
            .unwrap_or(false)
    });
    let resolved = if prefer_scripts {
        scripts.or(exes)
    } else {
        exes.or(scripts)
    }
    .or_else(|| matches.first())?;
    if resolved.exists() {
        Some(resolved.to_string_lossy().into_owned())
    } else {
        None
    }
}

pub fn first_existing(candidates: &[PathBuf]) -> Option<String> {
    candidates
        .iter()
        .find(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn android_sdk_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                dirs.push(PathBuf::from(v));
            }
        }
    }
    if IS_WIN {
        dirs.push(local_data_dir().join("Android").join("Sdk"));
    } else if IS_MAC {
        dirs.push(home_dir().join("Library").join("Android").join("sdk"));
    } else {
        dirs.push(home_dir().join("Android").join("Sdk"));
        dirs.push(home_dir().join("Android").join("sdk"));
    }
    dirs
}

fn compare_dotted_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> Vec<u64> {
        s.trim_start_matches(['v', 'V'])
            .split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let pa = parse(a);
    let pb = parse(b);
    let max_len = pa.len().max(pb.len());
    for i in 0..max_len {
        let va = *pa.get(i).unwrap_or(&0);
        let vb = *pb.get(i).unwrap_or(&0);
        if va != vb {
            return va.cmp(&vb);
        }
    }
    std::cmp::Ordering::Equal
}

fn newest_nvm_bin_dir() -> Option<PathBuf> {
    let root = home_dir().join(".nvm").join("versions").join("node");
    let entries = fs::read_dir(&root).ok()?;
    let mut versions: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            let trimmed = name.trim_start_matches(['v', 'V']);
            trimmed.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
        })
        .collect();
    versions.sort_by(|a, b| compare_dotted_versions(a, b));
    versions.last().map(|v| root.join(v).join("bin"))
}

pub fn unix_bin_dirs() -> Vec<PathBuf> {
    if IS_WIN {
        return Vec::new();
    }
    let home = home_dir();
    let mut out = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/snap/bin"),
        home.join(".local").join("bin"),
    ];
    let optional = [
        Some(home.join(".volta").join("bin")),
        Some(home.join(".bun").join("bin")),
        Some(home.join("Library").join("pnpm")),
        Some(home.join(".local").join("share").join("mise").join("shims")),
        Some(home.join(".asdf").join("shims")),
        newest_nvm_bin_dir(),
    ];
    for dir in optional.into_iter().flatten() {
        if dir.exists() {
            out.push(dir);
        }
    }
    out
}

pub fn fix_unix_path() {
    if IS_WIN {
        return;
    }
    let shell_path = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| if IS_MAC { "/bin/zsh" } else { "/bin/bash" }.to_string());
    let marker = "__BA_SPACE_PATH__";
    let shell_base = Path::new(&shell_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let path_expr = if shell_base == "fish" {
        "(string join : $PATH)"
    } else {
        "\"$PATH\""
    };

    let mut resolved = String::new();
    if let Ok(output) = Command::new(&shell_path)
        .args(["-ilc", &format!("printf '{marker}%s{marker}' {path_expr}")])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    {
        if let Ok(text) = String::from_utf8(output.stdout) {
            if let Some(start) = text.find(marker) {
                let rest = &text[start + marker.len()..];
                if let Some(end) = rest.find(marker) {
                    resolved = rest[..end].to_string();
                }
            }
        }
    }

    let cur_path = std::env::var("PATH").unwrap_or_default();
    let mut seen = HashSet::new();
    let mut parts = Vec::new();

    for p in resolved
        .split(':')
        .chain(cur_path.split(':'))
        .map(str::to_string)
        .chain(unix_bin_dirs().into_iter().map(|d| d.to_string_lossy().into_owned()))
    {
        if !p.is_empty() && seen.insert(p.clone()) {
            parts.push(p);
        }
    }
    std::env::set_var("PATH", parts.join(":"));
}

#[derive(Debug, Clone)]
pub struct LaunchSpec {
    pub file: String,
    pub args: Vec<String>,
    pub windows_verbatim_args: bool,
}

fn quote_cmd_arg(a: &str) -> String {
    let needs_quote = a.is_empty()
        || a.chars().any(|c| {
            c.is_whitespace()
                || matches!(c, '"' | '&' | '(' | ')' | '^' | '|' | '<' | '>' | '%' | '!' | ',' | ';' | '=')
        });
    if needs_quote {
        format!("\"{}\"", a.replace('"', "\"\""))
    } else {
        a.to_string()
    }
}

pub fn build_cmd_launch(script: &str, args: &[String]) -> LaunchSpec {
    let mut all = Vec::with_capacity(1 + args.len());
    all.push(quote_cmd_arg(script));
    for a in args {
        all.push(quote_cmd_arg(a));
    }
    let command_line = all.join(" ");
    LaunchSpec {
        file: "cmd.exe".to_string(),
        args: vec![
            "/d".to_string(),
            "/s".to_string(),
            "/c".to_string(),
            format!("\"{command_line}\""),
        ],
        windows_verbatim_args: true,
    }
}

pub fn build_launch(exe: &str, args: &[String]) -> LaunchSpec {
    let ext = Path::new(exe)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    if IS_WIN && (ext == "cmd" || ext == "bat") {
        return build_cmd_launch(exe, args);
    }
    if IS_MAC && ext == "app" {
        let mut out_args = vec!["-a".to_string(), exe.to_string()];
        out_args.extend(args.iter().cloned());
        return LaunchSpec {
            file: "open".to_string(),
            args: out_args,
            windows_verbatim_args: false,
        };
    }
    LaunchSpec {
        file: exe.to_string(),
        args: args.to_vec(),
        windows_verbatim_args: false,
    }
}

pub fn apply_launch_args_std(cmd: &mut Command, launch: &LaunchSpec) {
    #[cfg(windows)]
    if launch.windows_verbatim_args {
        use std::os::windows::process::CommandExt;
        for arg in &launch.args {
            cmd.raw_arg(arg);
        }
        return;
    }
    cmd.args(&launch.args);
}

pub fn apply_launch_args_tokio(cmd: &mut tokio::process::Command, launch: &LaunchSpec) {
    #[cfg(windows)]
    if launch.windows_verbatim_args {
        for arg in &launch.args {
            cmd.raw_arg(arg);
        }
        return;
    }
    cmd.args(&launch.args);
}

pub fn spawn_detached(
    launch: &LaunchSpec,
    cwd: Option<&Path>,
    hide_window: bool,
) -> Result<(), String> {
    let mut cmd = Command::new(&launch.file);
    apply_launch_args_std(&mut cmd, launch);
    if let Some(dir) = cwd {
        if dir.exists() {
            cmd.current_dir(dir);
        }
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if hide_window {
        configure_hidden_std(&mut cmd);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                let _ = libc_setsid();
                Ok(())
            });
        }
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(unix)]
fn libc_setsid() -> i32 {
    extern "C" {
        fn setsid() -> i32;
    }
    unsafe { setsid() }
}

/// Strip Windows verbatim path prefixes (`\\?\C:\...` and `\\?\UNC\...`) so paths
/// returned by `fs::canonicalize()` or Tauri's `resource_dir()` work reliably with
/// Win32 tools, `PATH`/`JAVA_HOME`, Node/Python/Java, and frontend path joining.
pub fn simplify_windows_path(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return PathBuf::from(rest);
        }
    }
    path
}

pub fn canonicalize_clean(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .map(simplify_windows_path)
        .unwrap_or_else(|_| simplify_windows_path(path.to_path_buf()))
}

pub fn normalize_fs_path(raw: &str) -> PathBuf {
    let simplified = simplify_windows_path(PathBuf::from(raw));
    if IS_WIN {
        let s = simplified.to_string_lossy();
        if s.starts_with(r"\\?\") && s.contains('/') {
            return PathBuf::from(s.replace('/', "\\"));
        }
    }
    simplified
}

pub fn same_fs_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| -> String {
        let abs = canonicalize_clean(p);
        let s = abs.to_string_lossy().into_owned();
        if IS_WIN { s.to_lowercase() } else { s }
    };
    norm(a) == norm(b)
}

pub fn normalize_path_for_compare(p: &Path) -> String {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    let clean = lexically_clean(&abs);
    let s = clean.to_string_lossy().into_owned();
    if IS_WIN { s.to_lowercase() } else { s }
}

pub fn lexically_clean(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn open_external_url(url: &str, allow_custom_schemes: bool) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Invalid URL".to_string());
    }
    if !allow_custom_schemes
        && !trimmed.to_ascii_lowercase().starts_with("http://")
        && !trimmed.to_ascii_lowercase().starts_with("https://")
    {
        return Err("Unsupported URL scheme".to_string());
    }
    open::that_detached(trimmed).map_err(|e| e.to_string())
}

pub fn open_path_in_os(target: &Path) -> Result<(), String> {
    open::that_detached(target).map_err(|e| e.to_string())
}

pub fn reveal_in_file_manager(target: &Path) -> Result<(), String> {
    if IS_WIN {
        let mut cmd = Command::new("explorer.exe");
        cmd.arg(format!("/select,{}", target.display()));
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    } else if IS_MAC {
        Command::new("open")
            .args(["-R", &target.to_string_lossy()])
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    } else {
        let dir = if target.is_file() {
            target.parent().unwrap_or(target)
        } else {
            target
        };
        open::that_detached(dir).map_err(|e| e.to_string())
    }
}

pub fn copy_path_recursive(from: &Path, to: &Path) -> Result<(), String> {
    if !from.exists() {
        return Ok(());
    }
    let meta = fs::metadata(from).map_err(|e| e.to_string())?;
    if meta.is_dir() {
        fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_path_recursive(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(from, to).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn clear_readonly_attributes(target: &Path) {
    let Ok(meta) = fs::symlink_metadata(target) else {
        return;
    };
    if !IS_WIN && meta.file_type().is_symlink() {
        return;
    }
    let mut perms = meta.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = perms.mode();
        let next = (mode & 0o7777) | if meta.is_dir() { 0o700 } else { 0o200 };
        perms.set_mode(next);
        let _ = fs::set_permissions(target, perms);
    }
    #[cfg(windows)]
    {
        perms.set_readonly(false);
        let _ = fs::set_permissions(target, perms);
    }
    if meta.is_dir() {
        if let Ok(entries) = fs::read_dir(target) {
            for entry in entries.flatten() {
                clear_readonly_attributes(&entry.path());
            }
        }
    }
}

pub fn safe_remove_path(target: &Path) -> Result<(), String> {
    let Ok(meta) = fs::symlink_metadata(target) else {
        return Ok(());
    };
    let remove_once = || -> std::io::Result<()> {
        if meta.file_type().is_symlink() || meta.is_file() {
            fs::remove_file(target).or_else(|_| fs::remove_dir(target))
        } else {
            fs::remove_dir_all(target)
        }
    };
    match remove_once() {
        Ok(()) => Ok(()),
        Err(_) => {
            clear_readonly_attributes(target);
            remove_once().map_err(|e| e.to_string())
        }
    }
}

pub fn path_delimiter() -> &'static str {
    if IS_WIN { ";" } else { ":" }
}

pub fn is_any_os_absolute(file: &str) -> bool {
    if file.starts_with('/') {
        return true;
    }
    let bytes = file.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/') {
        return true;
    }
    file.starts_with("\\\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplifies_windows_verbatim_paths() {
        assert_eq!(
            simplify_windows_path(PathBuf::from(r"\\?\C:\Users\Peter\AppData\Local\BA Space")),
            PathBuf::from(r"C:\Users\Peter\AppData\Local\BA Space")
        );
        assert_eq!(
            simplify_windows_path(PathBuf::from(r"\\?\UNC\server\share\BA Space")),
            PathBuf::from(r"\\server\share\BA Space")
        );
        assert_eq!(
            simplify_windows_path(PathBuf::from(r"\\?\Volume{1234}\foo")),
            PathBuf::from(r"\\?\Volume{1234}\foo")
        );
        assert_eq!(
            simplify_windows_path(PathBuf::from("/usr/lib/BA Space")),
            PathBuf::from("/usr/lib/BA Space")
        );
        assert_eq!(
            normalize_fs_path(r"\\?\C:\Users\Peter\BA Space\toolkits\BAKit/agents"),
            PathBuf::from(r"C:\Users\Peter\BA Space\toolkits\BAKit/agents")
        );
    }
}
