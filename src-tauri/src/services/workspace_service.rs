use rand::Rng;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::domain::project::{
    extract_play_store_package_name, infer_app_name_from_package, parse_benchmark_flows,
};
use crate::domain::settings::{normalize_settings, AppSettings};
use crate::services::workspace_store::WorkspaceConfigStore;

pub type ProjectChangedCallback = Arc<dyn Fn(&str) + Send + Sync>;

pub struct WorkspaceService {
    store: Arc<WorkspaceConfigStore>,
    on_project_changed: RwLock<Option<ProjectChangedCallback>>,
}

static RE_APK_EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(apk|xapk|apks)$").unwrap());
static RE_LINKS_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)(## 2\. Links & Resources[\s\S]*?\| :--- \| :--- \| :--- \|\r?\n)").unwrap()
});
static RE_COMP_SECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)## 5\. Competitor Apps").unwrap());

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn random_suffix() -> String {
    let mut rng = rand::rng();
    let chars: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..5)
        .map(|_| chars[rng.random_range(0..chars.len())] as char)
        .collect()
}

fn path_basename(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn enrich_competitor_from_disk(project_path: &str, comp: &mut Map<String, Value>) -> bool {
    let mut changed = false;
    let jadx_status = comp.get("jadxStatus").and_then(|v| v.as_str()).unwrap_or("");
    let jadx_source = comp.get("jadxSourcePath").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let apk_path = comp.get("apkPath").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let pkg_name = comp.get("packageName").and_then(|v| v.as_str()).unwrap_or("").to_string();

    // 1. Detect JADX source directory
    if jadx_status != "ready" || jadx_source.is_empty() {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if !jadx_source.is_empty() {
            candidates.push(PathBuf::from(&jadx_source));
        }
        if !apk_path.is_empty() {
            let ap = Path::new(&apk_path);
            if let Some(p1) = ap.parent() {
                if let Some(p2) = p1.parent() {
                    candidates.push(p2.join("jadx_src"));
                }
                candidates.push(p1.join("..").join("jadx_src"));
                candidates.push(p1.join("jadx_src"));
            }
        }
        if !project_path.is_empty() && !pkg_name.is_empty() {
            let pp = Path::new(project_path);
            candidates.push(pp.join("workspaces").join(&pkg_name).join("jadx_src"));
            candidates.push(pp.join(".reakit").join("workspaces").join(&pkg_name).join("jadx_src"));
            candidates.push(pp.join(&pkg_name).join("jadx_src"));
        }

        for dir in candidates {
            if let Ok(mut entries) = fs::read_dir(&dir) {
                if entries.next().is_some() {
                    comp.insert("jadxStatus".into(), Value::String("ready".into()));
                    comp.insert(
                        "jadxSourcePath".into(),
                        Value::String(dir.to_string_lossy().into_owned()),
                    );
                    changed = true;
                    break;
                }
            }
        }
    }

    // 2. Detect APK if missing
    if apk_path.is_empty() && !project_path.is_empty() && !pkg_name.is_empty() {
        let pp = Path::new(project_path);
        let candidate_dirs = [
            pp.join("workspaces").join(&pkg_name).join("apks"),
            pp.join(".reakit").join("workspaces").join(&pkg_name).join("apks"),
            pp.join(&pkg_name).join("apks"),
        ];
        for dir in candidate_dirs {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let apk_files: Vec<String> = entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|f| RE_APK_EXT.is_match(f))
                .collect();
            if apk_files.is_empty() {
                continue;
            }
            let primary = apk_files
                .iter()
                .find(|f| !f.to_lowercase().contains("config") && f.to_lowercase().ends_with(".apk"))
                .cloned()
                .unwrap_or_else(|| apk_files[0].clone());
            let full = dir.join(&primary);
            if let Ok(meta) = fs::metadata(&full) {
                comp.insert("apkPath".into(), Value::String(full.to_string_lossy().into_owned()));
                comp.insert("apkName".into(), Value::String(primary));
                comp.insert("apkSize".into(), Value::from(meta.len()));
                if comp.get("apkAddedAt").and_then(|v| v.as_i64()).unwrap_or(0) == 0 {
                    comp.insert("apkAddedAt".into(), Value::from(now_ms()));
                }
                changed = true;
                break;
            }
        }
    }

    changed
}

fn upsert_resource_row(content: &str, label: &str, row: &str, insert_after_labels: &[&str]) -> String {
    let label_re = Regex::new(&format!(r"(?i)\| {} \|[^\r\n]*\|", regex::escape(label))).unwrap();
    if label_re.is_match(content) {
        return label_re.replace(content, row).into_owned();
    }
    for after in insert_after_labels {
        let after_re = Regex::new(&format!(r"(?i)(\| {} \|[^\r\n]*\|)", regex::escape(after))).unwrap();
        if let Some(m) = after_re.find(content) {
            let mut out = String::with_capacity(content.len() + row.len() + 2);
            out.push_str(&content[..m.end()]);
            out.push('\n');
            out.push_str(row);
            out.push_str(&content[m.end()..]);
            return out;
        }
    }
    if let Some(m) = RE_LINKS_HEADER.find(content) {
        let mut out = String::with_capacity(content.len() + row.len() + 2);
        out.push_str(&content[..m.end()]);
        out.push_str(row);
        out.push('\n');
        out.push_str(&content[m.end()..]);
        return out;
    }
    content.to_string()
}

impl WorkspaceService {
    pub fn new(store: Arc<WorkspaceConfigStore>) -> Self {
        Self {
            store,
            on_project_changed: RwLock::new(None),
        }
    }

    pub fn set_on_project_changed(&self, cb: ProjectChangedCallback) {
        let mut guard = self.on_project_changed.write().unwrap();
        *guard = Some(cb);
    }

    fn notify_project_changed(&self, project_path: &str) {
        if project_path.is_empty() {
            return;
        }
        let cb = self.on_project_changed.read().unwrap().clone();
        if let Some(f) = cb {
            f(project_path);
        }
    }

    pub fn get_workspaces(&self) -> Vec<Value> {
        // First enrich from disk if any changes exist.
        let mut any_changed = false;
        let mut projects = self.store.read_config(|cfg| cfg.projects.clone());
        for proj in &mut projects {
            let Some(proj_obj) = proj.as_object_mut() else {
                continue;
            };
            let proj_path = proj_obj
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(comps) = proj_obj.get_mut("competitors").and_then(|v| v.as_array_mut()) {
                for comp in comps {
                    if let Some(comp_obj) = comp.as_object_mut() {
                        if enrich_competitor_from_disk(&proj_path, comp_obj) {
                            any_changed = true;
                        }
                    }
                }
            }
        }
        if any_changed {
            self.store.write_config(|cfg| {
                cfg.projects = projects.clone();
            });
        }
        projects.sort_by(|a, b| {
            let ta = a.get("addedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            let tb = b.get("addedAt").and_then(|v| v.as_i64()).unwrap_or(0);
            tb.cmp(&ta)
        });
        projects
    }

    pub fn get_settings(&self) -> AppSettings {
        self.store.read_config(|cfg| cfg.settings.clone())
    }

    pub fn update_settings(&self, next_settings: &Value) -> AppSettings {
        let normalized = normalize_settings(Some(next_settings));
        self.store.write_config(|cfg| {
            cfg.settings = normalized.clone();
        });
        normalized
    }

    pub fn add_project(&self, project_path: &str) -> Value {
        self.store.write_config(|cfg| {
            if let Some(existing) = cfg
                .projects
                .iter()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            {
                let name = existing
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| path_basename(project_path));
                return json!({
                    "error": "Project already added",
                    "path": project_path,
                    "name": name,
                });
            }
            let project = json!({
                "path": project_path,
                "name": path_basename(project_path),
                "addedAt": now_ms(),
            });
            cfg.projects.push(project.clone());
            project
        })
    }

    pub fn remove_project(&self, project_path: &str) -> bool {
        self.store.write_config(|cfg| {
            cfg.projects
                .retain(|p| p.get("path").and_then(|v| v.as_str()) != Some(project_path));
        });
        true
    }

    pub fn update_project_metadata(&self, project_path: &str, metadata: &Value) -> Value {
        let res = self.store.write_config(|cfg| {
            let Some(proj) = cfg
                .projects
                .iter_mut()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            else {
                return None;
            };
            let Some(proj_obj) = proj.as_object_mut() else {
                return None;
            };
            if let Some(meta) = metadata.as_object() {
                if let Some(name) = meta.get("name").and_then(|v| v.as_str()) {
                    proj_obj.insert("name".into(), Value::String(name.trim().to_string()));
                }
                for field in [
                    "figmaUrl",
                    "firebaseUrl",
                    "planeUrl",
                    "legacyPrdUrl",
                    "legacyChecklistUrl",
                    "checklistScope",
                ] {
                    if let Some(val) = meta.get(field) {
                        let s = val.as_str().unwrap_or("").trim().to_string();
                        proj_obj.insert(field.into(), Value::String(s));
                    }
                }
                if let Some(apks) = meta.get("apkFiles").and_then(|v| v.as_array()) {
                    proj_obj.insert("apkFiles".into(), Value::Array(apks.clone()));
                }
                if let Some(comps) = meta.get("competitors").and_then(|v| v.as_array()) {
                    proj_obj.insert("competitors".into(), Value::Array(comps.clone()));
                }
            }
            Some(Value::Object(proj_obj.clone()))
        });

        match res {
            Some(project) => {
                self.notify_project_changed(project_path);
                json!({ "success": true, "project": project })
            }
            None => json!({ "success": false, "error": "Project not found" }),
        }
    }

    pub fn add_project_apk(&self, project_path: &str, apk: &Value) -> Value {
        self.store.write_config(|cfg| {
            let Some(proj) = cfg
                .projects
                .iter_mut()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            else {
                return json!({ "success": false, "error": "Project not found" });
            };
            let Some(proj_obj) = proj.as_object_mut() else {
                return json!({ "success": false, "error": "Project not found" });
            };
            let apk_path = apk.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let apk_name = apk
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| path_basename(&apk_path));
            let apk_size = apk.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            let now = now_ms();
            let entry = json!({
                "id": format!("apk_{now}_{}", random_suffix()),
                "name": apk_name,
                "path": apk_path,
                "size": apk_size,
                "addedAt": now,
            });
            let apks = proj_obj
                .entry("apkFiles")
                .or_insert_with(|| Value::Array(Vec::new()));
            if !apks.is_array() {
                *apks = Value::Array(Vec::new());
            }
            let arr = apks.as_array_mut().unwrap();
            if let Some(existing) = arr
                .iter_mut()
                .find(|a| a.get("path").and_then(|v| v.as_str()) == Some(&apk_path))
            {
                if let (Some(ex_map), Some(new_map)) = (existing.as_object_mut(), entry.as_object()) {
                    for (k, v) in new_map {
                        ex_map.insert(k.clone(), v.clone());
                    }
                }
            } else {
                arr.insert(0, entry.clone());
            }
            let proj_clone = Value::Object(proj_obj.clone());
            json!({ "success": true, "project": proj_clone, "apk": entry })
        })
    }

    pub fn remove_project_apk(&self, project_path: &str, apk_id: &str) -> Value {
        self.store.write_config(|cfg| {
            let Some(proj) = cfg
                .projects
                .iter_mut()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            else {
                return json!({ "success": false, "error": "Project not found" });
            };
            let Some(proj_obj) = proj.as_object_mut() else {
                return json!({ "success": false, "error": "Project not found" });
            };
            if let Some(arr) = proj_obj.get_mut("apkFiles").and_then(|v| v.as_array_mut()) {
                arr.retain(|a| {
                    a.get("id").and_then(|v| v.as_str()) != Some(apk_id)
                        && a.get("path").and_then(|v| v.as_str()) != Some(apk_id)
                });
            }
            let proj_clone = Value::Object(proj_obj.clone());
            json!({ "success": true, "project": proj_clone })
        })
    }

    pub fn add_project_competitor(&self, project_path: &str, competitor: &Value) -> Value {
        let res = self.store.write_config(|cfg| {
            let Some(proj) = cfg
                .projects
                .iter_mut()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            else {
                return None;
            };
            let Some(proj_obj) = proj.as_object_mut() else {
                return None;
            };
            let get_str = |k: &str| {
                competitor
                    .get(k)
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default()
            };
            let comp_url = get_str("url");
            let pkg_name = {
                let p = get_str("packageName");
                if p.is_empty() { extract_play_store_package_name(&comp_url) } else { p }
            };
            let name = {
                let n = get_str("name");
                if !n.is_empty() {
                    n
                } else {
                    let inf = infer_app_name_from_package(&pkg_name);
                    if !inf.is_empty() { inf } else { "Android Competitor".to_string() }
                }
            };
            let now = now_ms();
            let id = {
                let raw_id = get_str("id");
                if raw_id.is_empty() {
                    format!("comp_{now}_{}", random_suffix())
                } else {
                    raw_id
                }
            };
            let apk_path = get_str("apkPath");
            let apk_name = {
                let n = get_str("apkName");
                if !n.is_empty() { n } else if !apk_path.is_empty() { path_basename(&apk_path) } else { String::new() }
            };
            let apk_size = competitor.get("apkSize").and_then(|v| v.as_u64()).unwrap_or(0);
            let analysis_mode = if competitor.get("analysisMode").and_then(|v| v.as_str()) == Some("hybrid") {
                "hybrid"
            } else {
                "code-only"
            };
            let added_at = competitor.get("addedAt").and_then(|v| v.as_i64()).unwrap_or(now);

            let entry = json!({
                "id": id,
                "name": name,
                "url": comp_url,
                "iconUrl": get_str("iconUrl"),
                "packageName": pkg_name,
                "platform": "Android",
                "apkPath": apk_path,
                "apkName": apk_name,
                "apkSize": apk_size,
                "jadxSourcePath": get_str("jadxSourcePath"),
                "jadxStatus": get_str("jadxStatus"),
                "notes": get_str("notes"),
                "analysisMode": analysis_mode,
                "addedAt": added_at,
            });

            let comps = proj_obj
                .entry("competitors")
                .or_insert_with(|| Value::Array(Vec::new()));
            if !comps.is_array() {
                *comps = Value::Array(Vec::new());
            }
            comps.as_array_mut().unwrap().push(entry.clone());
            Some((Value::Object(proj_obj.clone()), entry))
        });

        match res {
            Some((project, competitor)) => {
                self.notify_project_changed(project_path);
                json!({ "success": true, "project": project, "competitor": competitor })
            }
            None => json!({ "success": false, "error": "Project not found" }),
        }
    }

    pub fn update_project_competitor(&self, project_path: &str, competitor: &Value) -> Value {
        let res = self.store.write_config(|cfg| {
            let Some(proj) = cfg
                .projects
                .iter_mut()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            else {
                return Err("Project not found");
            };
            let Some(proj_obj) = proj.as_object_mut() else {
                return Err("Project not found");
            };
            let comps = proj_obj
                .entry("competitors")
                .or_insert_with(|| Value::Array(Vec::new()));
            if !comps.is_array() {
                *comps = Value::Array(Vec::new());
            }
            let arr = comps.as_array_mut().unwrap();
            let comp_id = competitor.get("id").and_then(|v| v.as_str());
            let comp_pkg = competitor.get("packageName").and_then(|v| v.as_str());

            let idx = comp_id
                .and_then(|id| arr.iter().position(|c| c.get("id").and_then(|v| v.as_str()) == Some(id)))
                .or_else(|| {
                    comp_pkg.and_then(|pkg| {
                        arr.iter().position(|c| c.get("packageName").and_then(|v| v.as_str()) == Some(pkg))
                    })
                });
            let Some(index) = idx else {
                return Err("Competitor not found");
            };

            let existing = arr[index].as_object().cloned().unwrap_or_default();
            let mut next = existing.clone();
            let incoming = competitor.as_object();

            let str_or_existing = |key: &str| -> String {
                if let Some(v) = incoming.and_then(|m| m.get(key)) {
                    v.as_str().map(|s| s.trim().to_string()).unwrap_or_default()
                } else {
                    existing
                        .get(key)
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                        .unwrap_or_default()
                }
            };

            let comp_url = str_or_existing("url");
            let pkg_name = if let Some(v) = incoming.and_then(|m| m.get("packageName")) {
                v.as_str().map(|s| s.trim().to_string()).unwrap_or_default()
            } else {
                let ex = existing.get("packageName").and_then(|v| v.as_str()).unwrap_or("");
                if !ex.is_empty() {
                    ex.to_string()
                } else {
                    extract_play_store_package_name(&comp_url)
                }
            };

            next.insert("name".into(), Value::String(str_or_existing("name")));
            next.insert("url".into(), Value::String(comp_url));
            next.insert("iconUrl".into(), Value::String(str_or_existing("iconUrl")));
            next.insert("packageName".into(), Value::String(pkg_name));
            next.insert("platform".into(), Value::String("Android".into()));
            next.insert("apkPath".into(), Value::String(str_or_existing("apkPath")));
            next.insert("apkName".into(), Value::String(str_or_existing("apkName")));
            if let Some(sz) = incoming.and_then(|m| m.get("apkSize")) {
                next.insert("apkSize".into(), sz.clone());
            } else if !next.contains_key("apkSize") {
                next.insert("apkSize".into(), Value::from(0));
            }
            next.insert("jadxSourcePath".into(), Value::String(str_or_existing("jadxSourcePath")));
            next.insert("jadxStatus".into(), Value::String(str_or_existing("jadxStatus")));
            next.insert("notes".into(), Value::String(str_or_existing("notes")));
            let analysis_mode = incoming
                .and_then(|m| m.get("analysisMode"))
                .and_then(|v| v.as_str())
                .or_else(|| existing.get("analysisMode").and_then(|v| v.as_str()))
                .unwrap_or("code-only");
            next.insert("analysisMode".into(), Value::String(analysis_mode.to_string()));

            enrich_competitor_from_disk(project_path, &mut next);
            let updated_comp = Value::Object(next);
            arr[index] = updated_comp.clone();
            Ok((Value::Object(proj_obj.clone()), updated_comp))
        });

        match res {
            Ok((project, comp)) => {
                self.notify_project_changed(project_path);
                json!({ "success": true, "project": project, "competitor": comp })
            }
            Err(err) => json!({ "success": false, "error": err }),
        }
    }

    pub fn link_competitor_apk(&self, project_path: &str, competitor_id: &str, apk: &Value) -> Value {
        self.store.write_config(|cfg| {
            let Some(proj) = cfg
                .projects
                .iter_mut()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            else {
                return json!({ "success": false, "error": "Project not found" });
            };
            let Some(proj_obj) = proj.as_object_mut() else {
                return json!({ "success": false, "error": "Project not found" });
            };
            let Some(arr) = proj_obj.get_mut("competitors").and_then(|v| v.as_array_mut()) else {
                return json!({ "success": false, "error": "Competitor not found" });
            };
            let Some(comp) = arr
                .iter_mut()
                .find(|c| c.get("id").and_then(|v| v.as_str()) == Some(competitor_id))
            else {
                return json!({ "success": false, "error": "Competitor not found" });
            };
            let Some(comp_obj) = comp.as_object_mut() else {
                return json!({ "success": false, "error": "Competitor not found" });
            };
            let apk_path = apk.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let apk_name = apk
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| if apk_path.is_empty() { String::new() } else { path_basename(&apk_path) });
            let apk_size = apk.get("size").and_then(|v| v.as_u64()).unwrap_or(0);

            comp_obj.insert("apkPath".into(), Value::String(apk_path));
            comp_obj.insert("apkName".into(), Value::String(apk_name));
            comp_obj.insert("apkSize".into(), Value::from(apk_size));
            comp_obj.insert("apkAddedAt".into(), Value::from(now_ms()));
            enrich_competitor_from_disk(project_path, comp_obj);

            let comp_clone = Value::Object(comp_obj.clone());
            let proj_clone = Value::Object(proj_obj.clone());
            json!({ "success": true, "project": proj_clone, "competitor": comp_clone })
        })
    }

    pub fn unlink_competitor_apk(&self, project_path: &str, competitor_id: &str) -> Value {
        self.store.write_config(|cfg| {
            let Some(proj) = cfg
                .projects
                .iter_mut()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            else {
                return json!({ "success": false, "error": "Project not found" });
            };
            let Some(proj_obj) = proj.as_object_mut() else {
                return json!({ "success": false, "error": "Project not found" });
            };
            let Some(arr) = proj_obj.get_mut("competitors").and_then(|v| v.as_array_mut()) else {
                return json!({ "success": false, "error": "Competitor not found" });
            };
            let Some(comp) = arr
                .iter_mut()
                .find(|c| c.get("id").and_then(|v| v.as_str()) == Some(competitor_id))
            else {
                return json!({ "success": false, "error": "Competitor not found" });
            };
            let Some(comp_obj) = comp.as_object_mut() else {
                return json!({ "success": false, "error": "Competitor not found" });
            };
            comp_obj.remove("apkPath");
            comp_obj.remove("apkName");
            comp_obj.remove("apkSize");
            comp_obj.remove("apkAddedAt");

            let comp_clone = Value::Object(comp_obj.clone());
            let proj_clone = Value::Object(proj_obj.clone());
            json!({ "success": true, "project": proj_clone, "competitor": comp_clone })
        })
    }

    pub fn remove_project_competitor(&self, project_path: &str, competitor_id: &str) -> Value {
        let res = self.store.write_config(|cfg| {
            let Some(proj) = cfg
                .projects
                .iter_mut()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            else {
                return None;
            };
            let Some(proj_obj) = proj.as_object_mut() else {
                return None;
            };
            if let Some(arr) = proj_obj.get_mut("competitors").and_then(|v| v.as_array_mut()) {
                arr.retain(|c| c.get("id").and_then(|v| v.as_str()) != Some(competitor_id));
            }
            Some(Value::Object(proj_obj.clone()))
        });
        match res {
            Some(project) => {
                self.notify_project_changed(project_path);
                json!({ "success": true, "project": project })
            }
            None => json!({ "success": false, "error": "Project not found" }),
        }
    }

    pub fn apply_synced_project_update(&self, project_path: &str, mut merged_project: Value) -> Value {
        if let Some(comps) = merged_project.get_mut("competitors").and_then(|v| v.as_array_mut()) {
            for comp in comps {
                if let Some(comp_obj) = comp.as_object_mut() {
                    enrich_competitor_from_disk(project_path, comp_obj);
                }
            }
        }
        let updated = self.store.write_config(|cfg| {
            let Some(idx) = cfg
                .projects
                .iter()
                .position(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
            else {
                return None;
            };
            cfg.projects[idx] = merged_project.clone();
            Some(cfg.projects[idx].clone())
        });
        match updated {
            Some(project) => {
                let _ = self.sync_ba_project_config(project_path);
                json!({ "success": true, "project": project })
            }
            None => json!({ "success": false, "error": "Project not found" }),
        }
    }

    pub fn sync_ba_project_config(&self, project_path: &str) -> Value {
        let project = self.store.read_config(|cfg| {
            cfg.projects
                .iter()
                .find(|p| p.get("path").and_then(|v| v.as_str()) == Some(project_path))
                .cloned()
        });
        let Some(project) = project else {
            return json!({ "success": false, "error": "Project not found" });
        };

        let config_dir = Path::new(project_path).join(".agents").join("config");
        let config_file = config_dir.join("ba-project-config.md");
        if let Err(e) = fs::create_dir_all(&config_dir) {
            return json!({ "success": false, "error": e.to_string() });
        }

        let proj_name = project
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Project");

        let mut content = if config_file.exists() {
            match fs::read_to_string(&config_file) {
                Ok(c) => c,
                Err(e) => return json!({ "success": false, "error": e.to_string() }),
            }
        } else {
            format!(
                "# BA Project Configuration\n\n| Field | Value |\n| :--- | :--- |\n| Project | {proj_name} |\n| Deliverable language | Vietnamese |\n\n## 1. Project Overview\n\n> **Description:** Requirements and benchmarks\n\n## 2. Links & Resources\n\n| Resource | URL | Note / Access |\n| :--- | :--- | :--- |\n| Figma | `https://figma.com` | Design mockups, design system |\n\n## 5. Competitor Apps\n\n| App | Package | Platform | Flows of interest | Account to use | Decoded source | Notes |\n| :--- | :--- | :--- | :--- | :--- | :--- | :--- |\n"
            )
        };

        let get_str = |k: &str| project.get(k).and_then(|v| v.as_str()).unwrap_or("").trim();

        if !get_str("figmaUrl").is_empty() {
            let row = format!("| Figma | `{}` | Design mockups, design system |", get_str("figmaUrl"));
            content = upsert_resource_row(&content, "Figma", &row, &[]);
        }
        if !get_str("firebaseUrl").is_empty() {
            let row = format!("| Firebase | `{}` | Analytics, Crashlytics, Remote Config |", get_str("firebaseUrl"));
            content = upsert_resource_row(&content, "Firebase", &row, &["Figma"]);
        }
        if !get_str("planeUrl").is_empty() {
            let row = format!("| Plane | `{}` | Project issues, sprints & tasks |", get_str("planeUrl"));
            content = upsert_resource_row(&content, "Plane", &row, &["Firebase", "Figma"]);
        }
        if !get_str("legacyPrdUrl").is_empty() {
            let row = format!(
                "| Legacy PRD | `{}` | Product Requirement Document (legacy) |",
                get_str("legacyPrdUrl")
            );
            content = upsert_resource_row(&content, "Legacy PRD", &row, &["Plane", "Firebase", "Figma"]);
        }
        if !get_str("legacyChecklistUrl").is_empty() {
            let row = format!(
                "| Legacy Checklist | `{}` | QA / Testing checklist (legacy) |",
                get_str("legacyChecklistUrl")
            );
            content = upsert_resource_row(
                &content,
                "Legacy Checklist",
                &row,
                &["Legacy PRD", "Firebase", "Figma"],
            );
        }
        if !get_str("checklistScope").is_empty() {
            let scope_raw = get_str("checklistScope");
            let modules = parse_benchmark_flows(scope_raw);
            let scope_str = if !modules.is_empty() {
                modules.join(", ")
            } else {
                scope_raw.replace(['\r', '\n', '|'], ", ").trim().to_string()
            };
            let row = format!(
                "| Target Checklist Scope | `{scope_str}` | Modules / feature groups for `/ba-checklist` (`docs/BA/checklist/`) |"
            );
            content = upsert_resource_row(
                &content,
                "Target Checklist Scope",
                &row,
                &["Legacy Checklist", "Legacy PRD", "Firebase", "Figma"],
            );
        }

        if let Some(comps) = project.get("competitors").and_then(|v| v.as_array()) {
            if !comps.is_empty() {
                let comp_rows: Vec<String> = comps
                    .iter()
                    .map(|c| {
                        let c_name = c.get("name").and_then(|v| v.as_str()).unwrap_or("App");
                        let c_pkg = c.get("packageName").and_then(|v| v.as_str()).unwrap_or("");
                        let c_notes = c.get("notes").and_then(|v| v.as_str()).unwrap_or("");
                        let parsed = parse_benchmark_flows(c_notes);
                        let flows_str = if !parsed.is_empty() {
                            parsed.join(", ")
                        } else if !c_notes.trim().is_empty() {
                            c_notes.replace(['\r', '\n', '|'], " ").trim().to_string()
                        } else {
                            "onboarding, main flow".to_string()
                        };
                        let mut note_parts = Vec::new();
                        if let Some(u) = c.get("url").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                            note_parts.push(u.to_string());
                        }
                        if let Some(a) = c.get("apkName").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                            note_parts.push(format!("APK: {a}"));
                        }
                        let decoded = if c.get("jadxStatus").and_then(|v| v.as_str()) == Some("ready") {
                            c.get("jadxSourcePath")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                                .map(|s| format!("`{s}`"))
                                .unwrap_or_else(|| "none".to_string())
                        } else {
                            "none".to_string()
                        };
                        format!(
                            "| {c_name} | `{c_pkg}` | Android | {flows_str} | guest | {decoded} | {} |",
                            note_parts.join(" | ")
                        )
                    })
                    .collect();

                let comp_table = format!(
                    "| App | Package | Platform | Flows of interest | Account to use | Decoded source | Notes |\n| :--- | :--- | :--- | :--- | :--- | :--- | :--- |\n{}",
                    comp_rows.join("\n")
                );

                if let Some(m) = RE_COMP_SECTION.find(&content) {
                    let after_start = m.end();
                    let next_heading_rel = content[after_start..].find("\n## ");
                    let section_end = match next_heading_rel {
                        Some(rel) => after_start + rel + 1,
                        None => content.len(),
                    };
                    let replacement = format!(
                        "## 5. Competitor Apps\n\nUsed by `competitor-app-analysis` / `/ba-competitor`. One row per app to benchmark.\n\n{comp_table}\n\n"
                    );
                    let mut out = String::with_capacity(content.len() + replacement.len());
                    out.push_str(&content[..m.start()]);
                    out.push_str(&replacement);
                    out.push_str(&content[section_end..]);
                    content = out;
                } else {
                    content.push_str(&format!("\n\n## 5. Competitor Apps\n\n{comp_table}\n"));
                }
            }
        }

        match fs::write(&config_file, content) {
            Ok(()) => json!({ "success": true, "path": config_file.to_string_lossy() }),
            Err(e) => json!({ "success": false, "error": e.to_string() }),
        }
    }
}
