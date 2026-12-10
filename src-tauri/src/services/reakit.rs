use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::platform::{
    apply_launch_args_tokio, build_cmd_launch, configure_hidden_tokio, find_on_path, open_path_in_os,
    LaunchSpec, IS_WIN,
};
use crate::runtimes::AppPaths;

static RE_APK_EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(apk|xapk|apks)$").unwrap());
static RE_LOADED_CLASSES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Loaded classes:\s*(\d+)(?:,\s*methods:\s*(\d+))?").unwrap());
static RE_DECOMPILE_DONE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Decompilation complete for .*\(([\d,]+)\s*source files\)").unwrap());

#[derive(Debug, Clone)]
pub struct ReaExecutableInfo {
    pub file: String,
    pub args_prefix: Vec<String>,
    pub rea_dir: Option<PathBuf>,
    pub is_batch: bool,
}

#[derive(Debug, Clone)]
pub struct ReaCommandResult {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

#[derive(Debug, Clone)]
pub struct DecodeProgress {
    pub stage: String,
    pub percent: u32,
    pub detail: String,
    pub elapsed_sec: u64,
}

fn format_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, ch) in s.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn resolve_rea_executable(paths: &AppPaths, custom_path: Option<&str>) -> ReaExecutableInfo {
    if let Some(raw) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
        let p = Path::new(raw);
        if p.exists() {
            if p.is_file() {
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                let dir = p.parent().map(Path::to_path_buf);
                if ext == "py" {
                    return ReaExecutableInfo {
                        file: paths.python_command(),
                        args_prefix: vec![raw.to_string()],
                        rea_dir: dir,
                        is_batch: false,
                    };
                }
                if IS_WIN && (ext == "bat" || ext == "cmd") {
                    return ReaExecutableInfo {
                        file: raw.to_string(),
                        args_prefix: Vec::new(),
                        rea_dir: dir,
                        is_batch: true,
                    };
                }
                return ReaExecutableInfo {
                    file: raw.to_string(),
                    args_prefix: Vec::new(),
                    rea_dir: dir,
                    is_batch: false,
                };
            }
            if p.is_dir() {
                let py_path = p.join("rea.py");
                let bat_path = p.join("rea.bat");
                if py_path.exists() {
                    return ReaExecutableInfo {
                        file: paths.python_command(),
                        args_prefix: vec![py_path.to_string_lossy().into_owned()],
                        rea_dir: Some(p.to_path_buf()),
                        is_batch: false,
                    };
                }
                if IS_WIN && bat_path.exists() {
                    return ReaExecutableInfo {
                        file: bat_path.to_string_lossy().into_owned(),
                        args_prefix: Vec::new(),
                        rea_dir: Some(p.to_path_buf()),
                        is_batch: true,
                    };
                }
            }
        }
    }

    let cwd = std::env::current_dir().unwrap_or_default();
    let candidate_dirs = vec![
        paths.toolkits_dir().join("ReaKit"),
        paths.resource_dir.join("toolkits").join("ReaKit"),
        paths.resource_dir.join("ReaKit"),
        cwd.join("toolkits").join("ReaKit"),
        cwd.join("ReaKit"),
        cwd.join("..").join("ReaKit"),
    ];
    for dir in candidate_dirs {
        if !dir.exists() {
            continue;
        }
        let py_path = dir.join("rea.py");
        if py_path.exists() {
            return ReaExecutableInfo {
                file: paths.python_command(),
                args_prefix: vec![py_path.to_string_lossy().into_owned()],
                rea_dir: Some(dir),
                is_batch: false,
            };
        }
        let bat_path = dir.join("rea.bat");
        if IS_WIN && bat_path.exists() {
            return ReaExecutableInfo {
                file: bat_path.to_string_lossy().into_owned(),
                args_prefix: Vec::new(),
                rea_dir: Some(dir),
                is_batch: true,
            };
        }
    }

    if let Some(exe) = find_on_path("rea", false) {
        let p = Path::new(&exe);
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let is_batch = IS_WIN && (ext == "bat" || ext == "cmd");
        return ReaExecutableInfo {
            file: exe.clone(),
            args_prefix: Vec::new(),
            rea_dir: p.parent().map(Path::to_path_buf),
            is_batch,
        };
    }

    ReaExecutableInfo {
        file: "rea".to_string(),
        args_prefix: Vec::new(),
        rea_dir: None,
        is_batch: false,
    }
}

pub async fn execute_rea_command<F>(
    paths: &AppPaths,
    args: &[String],
    cwd: Option<&Path>,
    custom_path: Option<&str>,
    timeout_dur: Duration,
    on_line: Option<Arc<F>>,
) -> ReaCommandResult
where
    F: Fn(&str, bool) + Send + Sync + 'static,
{
    let exe_info = resolve_rea_executable(paths, custom_path);
    let working_dir = cwd
        .map(Path::to_path_buf)
        .or(exe_info.rea_dir.clone())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());

    let launch = if exe_info.is_batch {
        build_cmd_launch(&exe_info.file, args)
    } else {
        let mut full_args = exe_info.args_prefix.clone();
        full_args.extend(args.iter().cloned());
        LaunchSpec {
            file: exe_info.file.clone(),
            args: full_args,
            windows_verbatim_args: false,
        }
    };

    let mut base_env: HashMap<String, String> = std::env::vars().collect();
    base_env.insert("PYTHONUNBUFFERED".into(), "1".into());
    base_env.insert("PYTHONIOENCODING".into(), "utf-8".into());
    base_env.insert("PYTHONDONTWRITEBYTECODE".into(), "1".into());
    let env = paths.with_bundled_runtimes(&base_env);

    let mut cmd = Command::new(&launch.file);
    apply_launch_args_tokio(&mut cmd, &launch);
    cmd.current_dir(&working_dir)
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_hidden_tokio(&mut cmd);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            return ReaCommandResult {
                success: false,
                stdout: String::new(),
                stderr: err.to_string(),
                exit_code: 1,
            };
        }
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let on_line_out = on_line.clone();
    let on_line_err = on_line;

    let stdout_task = tokio::spawn(async move {
        let mut acc = String::new();
        if let Some(out) = stdout_pipe {
            let mut reader = BufReader::new(out).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                acc.push_str(&line);
                acc.push('\n');
                if !line.trim().is_empty() {
                    if let Some(cb) = &on_line_out {
                        cb(&line, false);
                    }
                }
            }
        }
        acc
    });

    let stderr_task = tokio::spawn(async move {
        let mut acc = String::new();
        if let Some(err) = stderr_pipe {
            let mut reader = BufReader::new(err).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                acc.push_str(&line);
                acc.push('\n');
                if !line.trim().is_empty() {
                    if let Some(cb) = &on_line_err {
                        cb(&line, true);
                    }
                }
            }
        }
        acc
    });

    match tokio::time::timeout(timeout_dur, child.wait()).await {
        Ok(Ok(status)) => {
            let stdout = stdout_task.await.unwrap_or_default();
            let stderr = stderr_task.await.unwrap_or_default();
            let code = status.code().unwrap_or(0);
            ReaCommandResult {
                success: code == 0,
                stdout,
                stderr,
                exit_code: code,
            }
        }
        Ok(Err(err)) => {
            let stdout = stdout_task.await.unwrap_or_default();
            let mut stderr = stderr_task.await.unwrap_or_default();
            stderr.push('\n');
            stderr.push_str(&err.to_string());
            ReaCommandResult {
                success: false,
                stdout,
                stderr,
                exit_code: 1,
            }
        }
        Err(_) => {
            let _ = child.kill().await;
            let stdout = stdout_task.await.unwrap_or_default();
            let mut stderr = stderr_task.await.unwrap_or_default();
            stderr.push_str("\n[Execution timed out]");
            ReaCommandResult {
                success: false,
                stdout,
                stderr,
                exit_code: -1,
            }
        }
    }
}

pub fn find_workspace_roots(project_path: Option<&str>) -> Vec<PathBuf> {
    let Some(pp) = project_path.filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let p = Path::new(pp);
    if !p.exists() {
        return Vec::new();
    }
    [p.join("workspaces"), p.join(".reakit").join("workspaces")]
        .into_iter()
        .filter(|r| r.exists())
        .collect()
}

pub fn resolve_workspace_root(project_path: Option<&str>) -> Option<PathBuf> {
    let pp = project_path.filter(|s| !s.is_empty())?;
    let p = Path::new(pp);
    if !p.exists() {
        return None;
    }
    Some(p.join("workspaces"))
}

fn find_primary_apk(apks_dir: &Path) -> Option<(PathBuf, String, u64)> {
    let entries = fs::read_dir(apks_dir).ok()?;
    let files: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|f| RE_APK_EXT.is_match(f))
        .collect();
    if files.is_empty() {
        return None;
    }
    let primary = files
        .iter()
        .find(|f| !f.to_lowercase().contains("config") && f.to_lowercase().ends_with(".apk"))
        .cloned()
        .unwrap_or_else(|| files[0].clone());
    let full = apks_dir.join(&primary);
    let size = fs::metadata(&full).map(|m| m.len()).unwrap_or(0);
    Some((full, primary, size))
}

pub fn get_competitor_reakit_status(
    project_path: Option<&str>,
    package_name: Option<&str>,
    apk_path: Option<&str>,
    jadx_source_path: Option<&str>,
) -> Value {
    let mut has_apk = false;
    let mut out_apk_path: Option<String> = None;
    let mut out_apk_name: Option<String> = None;
    let mut out_apk_size: Option<u64> = None;
    let mut has_jadx = false;
    let mut out_jadx_path: Option<String> = None;
    let mut out_jadx_count: Option<usize> = None;

    let pkg = package_name.map(str::trim).filter(|s| !s.is_empty());
    let mut roots = find_workspace_roots(project_path);

    if let Some(ap) = apk_path.filter(|s| !s.is_empty()) {
        if let Some(apks_parent) = Path::new(ap).parent() {
            if apks_parent
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.eq_ignore_ascii_case("apks"))
                .unwrap_or(false)
            {
                if let Some(ws_root) = apks_parent.parent().and_then(|p| p.parent()) {
                    if ws_root.exists() {
                        roots.push(ws_root.to_path_buf());
                    }
                }
            }
        }
    }

    let mut target_dir: Option<PathBuf> = None;
    if let Some(p) = pkg {
        for r in &roots {
            let cand = r.join(p);
            if cand.exists() {
                target_dir = Some(cand);
                break;
            }
        }
    }
    if target_dir.is_none() {
        if let Some(ap) = apk_path.filter(|s| !s.is_empty()) {
            if let Some(apks_parent) = Path::new(ap).parent() {
                if apks_parent
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| s.eq_ignore_ascii_case("apks"))
                    .unwrap_or(false)
                {
                    if let Some(pkg_dir) = apks_parent.parent() {
                        if pkg_dir.exists() {
                            target_dir = Some(pkg_dir.to_path_buf());
                        }
                    }
                }
            }
        }
    }

    // 1. APK status
    if let Some(ap) = apk_path.filter(|s| !s.is_empty() && Path::new(s).exists()) {
        if let Ok(meta) = fs::metadata(ap) {
            has_apk = true;
            out_apk_path = Some(ap.to_string());
            out_apk_name = Path::new(ap)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned());
            out_apk_size = Some(meta.len());
        }
    } else if let Some(td) = &target_dir {
        if let Some((full, name, size)) = find_primary_apk(&td.join("apks")) {
            has_apk = true;
            out_apk_path = Some(full.to_string_lossy().into_owned());
            out_apk_name = Some(name);
            out_apk_size = Some(size);
        }
    }

    // 2. JADX status
    let check_jadx_dir = |dir: &Path| -> Option<(String, usize)> {
        let count = fs::read_dir(dir).ok()?.count();
        (count > 0).then(|| (dir.to_string_lossy().into_owned(), count))
    };

    let mut found_jadx: Option<(String, usize)> = None;
    if let Some(jp) = jadx_source_path.filter(|s| !s.is_empty()) {
        found_jadx = check_jadx_dir(Path::new(jp));
    }
    if found_jadx.is_none() {
        if let Some(ap) = apk_path.filter(|s| !s.is_empty()) {
            if let Some(p1) = Path::new(ap).parent() {
                if let Some(p2) = p1.parent() {
                    found_jadx = check_jadx_dir(&p2.join("jadx_src"));
                }
                if found_jadx.is_none() {
                    found_jadx = check_jadx_dir(&p1.join("..").join("jadx_src"));
                }
                if found_jadx.is_none() {
                    found_jadx = check_jadx_dir(&p1.join("jadx_src"));
                }
            }
        }
    }
    if found_jadx.is_none() {
        if let Some(td) = &target_dir {
            found_jadx = check_jadx_dir(&td.join("jadx_src"));
        }
    }
    if found_jadx.is_none() {
        if let Some(p) = pkg {
            for r in &roots {
                if let Some(hit) = check_jadx_dir(&r.join(p).join("jadx_src")) {
                    found_jadx = Some(hit);
                    break;
                }
            }
        }
    }
    if let Some((jp, cnt)) = found_jadx {
        has_jadx = true;
        out_jadx_path = Some(jp);
        out_jadx_count = Some(cnt);
    }

    let mut map = serde_json::Map::new();
    map.insert("hasApk".into(), Value::Bool(has_apk));
    if let Some(v) = out_apk_path { map.insert("apkPath".into(), Value::String(v)); }
    if let Some(v) = out_apk_name { map.insert("apkName".into(), Value::String(v)); }
    if let Some(v) = out_apk_size { map.insert("apkSize".into(), Value::from(v)); }
    map.insert("hasJadx".into(), Value::Bool(has_jadx));
    if let Some(v) = out_jadx_path { map.insert("jadxSourcePath".into(), Value::String(v)); }
    if let Some(v) = out_jadx_count { map.insert("jadxFileCount".into(), Value::from(v)); }
    Value::Object(map)
}

pub async fn download_competitor_apk(
    paths: &AppPaths,
    project_path: Option<&str>,
    package_name: &str,
    custom_path: Option<&str>,
) -> Value {
    let pkg = package_name.trim();
    if pkg.is_empty() {
        return json!({ "success": false, "error": "Package name is required for download" });
    }
    let Some(workspace_root) = resolve_workspace_root(project_path) else {
        return json!({
            "success": false,
            "error": "Open a project first: APKs are downloaded into the project folder"
        });
    };
    let _ = fs::create_dir_all(&workspace_root);

    let args = vec![
        "download".to_string(),
        "--target".to_string(),
        pkg.to_string(),
        "--workspace".to_string(),
        workspace_root.to_string_lossy().into_owned(),
    ];
    let res = execute_rea_command::<fn(&str, bool)>(
        paths,
        &args,
        Some(&workspace_root),
        custom_path,
        Duration::from_secs(300),
        None,
    )
    .await;

    let apks_dir = workspace_root.join(pkg).join("apks");
    if let Some((full_path, name, size)) = find_primary_apk(&apks_dir) {
        return json!({
            "success": true,
            "apkPath": full_path.to_string_lossy(),
            "apkName": name,
            "apkSize": size,
            "stdout": res.stdout,
            "stderr": res.stderr,
        });
    }

    let err_msg = if !res.stderr.trim().is_empty() {
        res.stderr.trim().to_string()
    } else if !res.stdout.trim().is_empty() {
        res.stdout.trim().to_string()
    } else {
        "Download finished, but no APK package was found on disk".to_string()
    };

    json!({
        "success": false,
        "error": err_msg,
        "stdout": res.stdout,
        "stderr": res.stderr,
    })
}

pub async fn decompile_competitor_jadx<F>(
    paths: &AppPaths,
    project_path: Option<&str>,
    package_name: Option<&str>,
    apk_path: Option<&str>,
    custom_path: Option<&str>,
    on_progress: Arc<F>,
) -> Value
where
    F: Fn(DecodeProgress) + Send + Sync + 'static,
{
    let pkg = package_name.map(str::trim).unwrap_or("");
    let raw_apk = apk_path.map(str::trim).unwrap_or("");
    if pkg.is_empty() && raw_apk.is_empty() {
        return json!({ "success": false, "error": "Package name or APK path is required for decompilation" });
    }
    let Some(workspace_root) = resolve_workspace_root(project_path) else {
        return json!({
            "success": false,
            "error": "Open a project first: APKs are decoded into the project folder"
        });
    };

    let target_pkg = if !pkg.is_empty() {
        pkg.to_string()
    } else {
        let base = Path::new(raw_apk)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "target".to_string());
        RE_APK_EXT.replace(&base, "").into_owned()
    };

    let target_dir = workspace_root.join(&target_pkg);
    let apks_dir = target_dir.join("apks");
    let start_time = Instant::now();

    let state = Arc::new(Mutex::new((
        "preparing".to_string(),
        10u32,
        "Preparing workspace and APK build...".to_string(),
    )));

    let report = {
        let state = state.clone();
        let on_progress = on_progress.clone();
        Arc::new(move |stage: &str, percent: u32, detail: String| {
            let (st, pct, det) = {
                let mut g = state.lock().unwrap();
                g.0 = stage.to_string();
                g.1 = g.1.max(percent);
                g.2 = detail;
                g.clone()
            };
            on_progress(DecodeProgress {
                stage: st,
                percent: pct,
                detail: det,
                elapsed_sec: start_time.elapsed().as_secs(),
            });
        })
    };

    report("preparing", 10, "Preparing workspace and APK build...".to_string());

    let _ = fs::create_dir_all(&apks_dir);
    if !raw_apk.is_empty() && Path::new(raw_apk).exists() {
        if let Some(fname) = Path::new(raw_apk).file_name() {
            let dest = apks_dir.join(fname);
            if !dest.exists() {
                let _ = fs::copy(raw_apk, dest);
            }
        }
    }

    let args = vec![
        "decode".to_string(),
        "--target".to_string(),
        target_pkg.clone(),
        "--workspace".to_string(),
        workspace_root.to_string_lossy().into_owned(),
    ];

    let hb_state = state.clone();
    let hb_cb = on_progress.clone();
    let heartbeat = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            interval.tick().await;
            let (st, pct, det) = {
                let mut g = hb_state.lock().unwrap();
                match g.0.as_str() {
                    "decompiling" | "analyzing" if g.1 < 84 => g.1 = (g.1 + 2).min(84),
                    "writing" if g.1 < 94 => g.1 = (g.1 + 1).min(94),
                    "preparing" | "starting" if g.1 < 30 => g.1 = (g.1 + 3).min(30),
                    _ => {}
                }
                g.clone()
            };
            hb_cb(DecodeProgress {
                stage: st,
                percent: pct,
                detail: det,
                elapsed_sec: start_time.elapsed().as_secs(),
            });
        }
    });

    let line_report = report.clone();
    let line_handler = Arc::new(move |line: &str, _is_stderr: bool| {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        if trimmed.contains("Extracting split archive") {
            line_report("extracting", 18, "Extracting split APK archives...".into());
        } else if trimmed.contains("Running JADX on") {
            line_report("starting", 25, "Starting JADX decompiler...".into());
        } else if trimmed.contains("loading ...") || trimmed.contains("INFO  - loading") {
            line_report("loading", 35, "Loading DEX bytecode & classes...".into());
        } else if let Some(cap) = RE_LOADED_CLASSES.captures(trimmed) {
            let cls = cap[1].parse::<u64>().unwrap_or(0);
            let msg = if let Some(m) = cap.get(2) {
                let mth = m.as_str().parse::<u64>().unwrap_or(0);
                format!(
                    "Loaded {} classes ({} methods)",
                    format_thousands(cls),
                    format_thousands(mth)
                )
            } else {
                format!("Loaded {} classes", format_thousands(cls))
            };
            line_report("analyzing", 48, msg);
        } else if trimmed.contains("processing ...") || trimmed.contains("INFO  - processing") {
            line_report("decompiling", 56, "Decompiling classes to Java/Kotlin...".into());
        } else if trimmed.contains("writing ...") || trimmed.contains("INFO  - writing") {
            line_report("writing", 86, "Writing source files and layouts...".into());
        } else if let Some(cap) = RE_DECOMPILE_DONE.captures(trimmed) {
            line_report("finalizing", 96, format!("Extracted {} source files", &cap[1]));
        }
    });

    let res = execute_rea_command(
        paths,
        &args,
        Some(&workspace_root),
        custom_path,
        Duration::from_secs(600),
        Some(line_handler),
    )
    .await;

    heartbeat.abort();

    let jadx_dir = target_dir.join("jadx_src");
    if let Ok(mut entries) = fs::read_dir(&jadx_dir) {
        if entries.next().is_some() {
            report("completed", 100, "Decompilation completed successfully!".into());
            return json!({
                "success": true,
                "jadxSourcePath": jadx_dir.to_string_lossy(),
                "stdout": res.stdout,
                "stderr": res.stderr,
            });
        }
    }

    let fail_error = if !res.stderr.trim().is_empty() {
        res.stderr.trim().to_string()
    } else if !res.stdout.trim().is_empty() {
        res.stdout.trim().to_string()
    } else {
        "JADX decompilation failed to generate source files".to_string()
    };
    on_progress(DecodeProgress {
        stage: "failed".into(),
        percent: 0,
        detail: fail_error.clone(),
        elapsed_sec: start_time.elapsed().as_secs(),
    });

    json!({
        "success": false,
        "error": fail_error,
        "stdout": res.stdout,
        "stderr": res.stderr,
    })
}

pub fn open_jadx_source(
    jadx_source_path: Option<&str>,
    project_path: Option<&str>,
    package_name: Option<&str>,
) -> Value {
    let mut resolved = jadx_source_path.map(str::trim).unwrap_or("").to_string();
    if resolved.is_empty() || !Path::new(&resolved).exists() {
        let status = get_competitor_reakit_status(project_path, package_name, None, None);
        if let Some(p) = status.get("jadxSourcePath").and_then(|v| v.as_str()) {
            resolved = p.to_string();
        }
    }
    if !resolved.is_empty() && Path::new(&resolved).exists() {
        match open_path_in_os(Path::new(&resolved)) {
            Ok(()) => return json!({ "success": true, "path": resolved }),
            Err(e) => return json!({ "success": false, "error": e }),
        }
    }
    json!({ "success": false, "error": "JADX source directory not found" })
}
