use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

pub const DEFAULT_SYNCTHING_FOLDER_ID: &str = "bas-projects";
pub const SYNCTHING_MANIFEST_REL_PATH: &str = ".bas/project-sync.json";

const PORTABLE_PROJECT_FIELDS: &[&str] = &[
    "figmaUrl",
    "firebaseUrl",
    "planeUrl",
    "legacyPrdUrl",
    "legacyChecklistUrl",
    "checklistScope",
];

const LOCAL_COMPETITOR_FIELDS: &[&str] = &[
    "apkPath",
    "apkName",
    "apkSize",
    "apkAddedAt",
    "jadxSourcePath",
    "jadxStatus",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncthingConfigXml {
    pub address: String,
    pub api_key: String,
    pub tls: bool,
    pub api_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncthingPathsOutput {
    pub config_file: Option<String>,
    pub default_sync_dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableCompetitor {
    pub id: String,
    pub name: String,
    pub url: String,
    pub icon_url: String,
    pub package_name: String,
    pub platform: String,
    pub notes: String,
    pub analysis_mode: String,
    pub added_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableProjectSection {
    pub name: String,
    pub figma_url: String,
    pub firebase_url: String,
    pub plane_url: String,
    pub legacy_prd_url: String,
    pub legacy_checklist_url: String,
    pub checklist_scope: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableProjectManifest {
    pub schema_version: u32,
    pub updated_at: i64,
    pub project: PortableProjectSection,
    pub competitors: Vec<PortableCompetitor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSyncConflict {
    pub relative_path: String,
    pub original_relative_path: String,
    pub timestamp: String,
    pub device_prefix: String,
    pub is_manifest_conflict: bool,
}

#[derive(Debug, Clone)]
pub struct MergeManifestResult {
    pub project: Value,
    pub changed: bool,
    pub competitors_changed: bool,
}

static RE_GUI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<gui\b([^>]*)>([\s\S]*?)</gui>").unwrap());
static RE_TLS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\btls\s*=\s*["']([^"']*)["']"#).unwrap());
static RE_ADDR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<address>([\s\S]*?)</address>").unwrap());
static RE_APIKEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<apikey>([\s\S]*?)</apikey>").unwrap());
static RE_WILDCARD_ADDR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:0\.0\.0\.0|\*|\[::\]|\[0:0:0:0:0:0:0:0\])?:(\d+)$").unwrap()
});
static RE_CONFIG_FILE_LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*Configuration file:\s*(.*)$").unwrap());
static RE_DEFAULT_SYNC_LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*Default sync folder directory:\s*(.*)$").unwrap());
static RE_NEXT_LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9 /_-]+:\s*$").unwrap());
static RE_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)syncthing\s+(v[^\s]+)").unwrap());
static RE_DRIVE_ROOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z]:/$").unwrap());
static RE_STIGNORE_INC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*#include\s+\.stignore-bas\s*$").unwrap());
static RE_CONFLICT_STAMP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.sync-conflict-(\d{8}-\d{6})(?:-([^./\\]+))?").unwrap());
static RE_CONFLICT_ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.sync-conflict-([^/\\]+)").unwrap());

pub fn normalize_sync_mode(mode: Option<&str>) -> &'static str {
    if mode == Some("selected") {
        "selected"
    } else {
        "all"
    }
}

fn decode_basic_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

pub fn normalize_gui_address(raw_address: &str) -> String {
    let addr = raw_address.trim();
    if addr.is_empty() || addr.starts_with('/') {
        return String::new();
    }
    if let Some(cap) = RE_WILDCARD_ADDR.captures(addr) {
        return format!("127.0.0.1:{}", &cap[1]);
    }
    addr.to_string()
}

pub fn parse_syncthing_config_xml(xml_content: &str) -> Option<SyncthingConfigXml> {
    let gui_cap = RE_GUI.captures(xml_content)?;
    let gui_attrs = gui_cap.get(1).map(|m| m.as_str()).unwrap_or("");
    let gui_body = gui_cap.get(2).map(|m| m.as_str()).unwrap_or("");

    let tls = RE_TLS
        .captures(gui_attrs)
        .map(|c| c[1].trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let address = RE_ADDR
        .captures(gui_body)
        .map(|c| decode_basic_xml_entities(&c[1]).trim().to_string())
        .unwrap_or_default();
    let api_key = RE_APIKEY
        .captures(gui_body)
        .map(|c| decode_basic_xml_entities(&c[1]).trim().to_string())
        .unwrap_or_default();

    if api_key.is_empty() {
        return None;
    }

    let normalized_addr = normalize_gui_address(&address);
    let protocol = if tls { "https" } else { "http" };
    let api_url = if normalized_addr.is_empty() {
        String::new()
    } else {
        format!("{protocol}://{normalized_addr}")
    };

    Some(SyncthingConfigXml {
        address,
        api_key,
        tls,
        api_url,
    })
}

fn extract_labeled_path_value(stdout: &str, label_regex: &Regex) -> Option<String> {
    let lines: Vec<&str> = stdout.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let Some(cap) = label_regex.captures(line) else {
            continue;
        };
        let inline_val = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        if !inline_val.is_empty() {
            return Some(inline_val.to_string());
        }
        for next_raw in lines.iter().skip(i + 1) {
            let next_line = next_raw.trim();
            if next_line.is_empty() || RE_NEXT_LABEL.is_match(next_line) {
                break;
            }
            return Some(next_line.to_string());
        }
    }
    None
}

pub fn parse_syncthing_paths_output(stdout: &str) -> SyncthingPathsOutput {
    SyncthingPathsOutput {
        config_file: extract_labeled_path_value(stdout, &RE_CONFIG_FILE_LABEL),
        default_sync_dir: extract_labeled_path_value(stdout, &RE_DEFAULT_SYNC_LABEL),
    }
}

pub fn parse_syncthing_version_output(stdout: &str) -> Option<String> {
    RE_VERSION.captures(stdout).map(|c| c[1].to_string())
}

pub fn normalize_slash_path(raw_path: &str) -> String {
    let mut p = raw_path.trim().replace('\\', "/");
    if p.is_empty() {
        return String::new();
    }
    while p.len() > 1 && p.ends_with('/') && !RE_DRIVE_ROOT.is_match(&p) {
        p.pop();
    }
    p
}

pub fn get_project_folder_in_sync_root(
    sync_root_path: &str,
    project_path: &str,
    case_insensitive: bool,
) -> Option<String> {
    let norm_root = normalize_slash_path(sync_root_path);
    let norm_proj = normalize_slash_path(project_path);
    if norm_root.is_empty() || norm_proj.is_empty() {
        return None;
    }

    let cmp_root = if case_insensitive {
        norm_root.to_lowercase()
    } else {
        norm_root.clone()
    };
    let cmp_proj = if case_insensitive {
        norm_proj.to_lowercase()
    } else {
        norm_proj.clone()
    };

    if cmp_proj == cmp_root {
        return None;
    }

    let root_with_slash = if cmp_root.ends_with('/') {
        cmp_root.clone()
    } else {
        format!("{cmp_root}/")
    };
    if !cmp_proj.starts_with(&root_with_slash) {
        return None;
    }

    let prefix_chars = if norm_root.ends_with('/') {
        norm_root.chars().count()
    } else {
        norm_root.chars().count() + 1
    };
    let remainder: String = norm_proj.chars().skip(prefix_chars).collect();
    if remainder.is_empty() || remainder.contains('/') || remainder == "." || remainder == ".." {
        return None;
    }
    Some(remainder)
}

pub fn sanitize_enabled_projects(enabled_projects: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for item in enabled_projects {
        let trimmed = item.trim();
        if trimmed.is_empty()
            || trimmed.contains('/')
            || trimmed.contains('\\')
            || trimmed == "."
            || trimmed == ".."
            || trimmed.contains("..")
        {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            result.push(trimmed.to_string());
        }
    }
    result.sort();
    result
}

pub fn generate_stignore_bas(mode: Option<&str>, enabled_projects: &[String]) -> String {
    let normalized_mode = normalize_sync_mode(mode);
    let mut lines: Vec<String> = vec![
        "// Managed by BA Space — do not edit manually".to_string(),
        "/*/docs/.obsidian/workspace*.json".to_string(),
        "/*/docs/.obsidian/cache".to_string(),
        "**/.DS_Store".to_string(),
        "**/Thumbs.db".to_string(),
        "!/.stignore-bas".to_string(),
    ];

    if normalized_mode == "all" {
        lines.extend([
            "!/*/docs".to_string(),
            "!/*/docs/**".to_string(),
            "!/*/.bas".to_string(),
            "!/*/.bas/**".to_string(),
            "/*/*".to_string(),
        ]);
    } else {
        for proj in sanitize_enabled_projects(enabled_projects) {
            lines.push(format!("!/{proj}/docs"));
            lines.push(format!("!/{proj}/docs/**"));
            lines.push(format!("!/{proj}/.bas"));
            lines.push(format!("!/{proj}/.bas/**"));
            lines.push(format!("/{proj}/*"));
            lines.push(format!("!/{proj}"));
        }
        lines.push("*".to_string());
    }

    format!("{}\n", lines.join("\n"))
}

pub fn ensure_stignore_include(existing_content: &str) -> String {
    if existing_content.lines().any(|line| RE_STIGNORE_INC.is_match(line)) {
        return existing_content.to_string();
    }
    if existing_content.trim().is_empty() {
        return "#include .stignore-bas\n".to_string();
    }
    if existing_content.ends_with('\n') {
        format!("{existing_content}#include .stignore-bas\n")
    } else {
        format!("{existing_content}\n#include .stignore-bas\n")
    }
}

pub fn normalize_portable_competitor(comp: &Value) -> Option<PortableCompetitor> {
    let map = comp.as_object()?;
    let name = map.get("name").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    if name.is_empty() {
        return None;
    }
    let str_field = |k: &str| {
        map.get(k)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let platform = {
        let p = str_field("platform");
        if p.is_empty() { "Android".to_string() } else { p }
    };
    let analysis_mode = if map.get("analysisMode").and_then(|v| v.as_str()) == Some("hybrid") {
        "hybrid".to_string()
    } else {
        "code-only".to_string()
    };
    let added_at = map
        .get("addedAt")
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(0);

    Some(PortableCompetitor {
        id: str_field("id"),
        name: name.to_string(),
        url: str_field("url"),
        icon_url: str_field("iconUrl"),
        package_name: str_field("packageName"),
        platform,
        notes: str_field("notes"),
        analysis_mode,
        added_at,
    })
}

pub fn normalize_portable_project_section(project: Option<&Value>) -> PortableProjectSection {
    let map = project.and_then(|v| v.as_object());
    let str_field = |k: &str| {
        map.and_then(|m| m.get(k))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    PortableProjectSection {
        name: str_field("name"),
        figma_url: str_field("figmaUrl"),
        firebase_url: str_field("firebaseUrl"),
        plane_url: str_field("planeUrl"),
        legacy_prd_url: str_field("legacyPrdUrl"),
        legacy_checklist_url: str_field("legacyChecklistUrl"),
        checklist_scope: str_field("checklistScope"),
    }
}

pub fn build_portable_project_manifest(project: &Value, now_ms: i64) -> PortableProjectManifest {
    let competitors = project
        .get("competitors")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(normalize_portable_competitor).collect())
        .unwrap_or_default();

    PortableProjectManifest {
        schema_version: 1,
        updated_at: now_ms,
        project: normalize_portable_project_section(Some(project)),
        competitors,
    }
}

pub fn portable_manifest_equals(a: &Value, b: &Value) -> bool {
    if !a.is_object() || !b.is_object() {
        return false;
    }
    let proj_a = normalize_portable_project_section(a.get("project"));
    let proj_b = normalize_portable_project_section(b.get("project"));
    if proj_a != proj_b {
        return false;
    }
    let comps_a: Vec<PortableCompetitor> = a
        .get("competitors")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(normalize_portable_competitor).collect())
        .unwrap_or_default();
    let comps_b: Vec<PortableCompetitor> = b
        .get("competitors")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(normalize_portable_competitor).collect())
        .unwrap_or_default();
    comps_a == comps_b
}

pub fn merge_portable_project_manifest(local_project: &Value, manifest: &Value) -> MergeManifestResult {
    let mut base = local_project
        .as_object()
        .cloned()
        .unwrap_or_else(Map::new);

    let Some(manifest_obj) = manifest.as_object() else {
        return MergeManifestResult {
            project: Value::Object(base),
            changed: false,
            competitors_changed: false,
        };
    };

    let mut changed = false;
    let mut competitors_changed = false;

    if let Some(remote_project) = manifest_obj.get("project").and_then(|v| v.as_object()) {
        if let Some(r_name) = remote_project.get("name").and_then(|v| v.as_str()) {
            let trimmed = r_name.trim();
            let cur_name = base.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !trimmed.is_empty() && trimmed != cur_name {
                base.insert("name".to_string(), Value::String(trimmed.to_string()));
                changed = true;
            }
        }

        for &field in PORTABLE_PROJECT_FIELDS {
            if let Some(raw) = remote_project.get(field) {
                let next_val = raw.as_str().map(str::trim).unwrap_or("");
                let prev_val = base
                    .get(field)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                if next_val != prev_val {
                    base.insert(field.to_string(), Value::String(next_val.to_string()));
                    changed = true;
                }
            }
        }
    }

    let local_competitors: Vec<Value> = local_project
        .get("competitors")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    if let Some(remote_comps) = manifest_obj.get("competitors").and_then(|v| v.as_array()) {
        let mut by_id: HashMap<String, &Value> = HashMap::new();
        let mut by_pkg: HashMap<String, &Value> = HashMap::new();
        for c in &local_competitors {
            if let Some(id) = c.get("id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                by_id.insert(id.to_string(), c);
            }
            if let Some(pkg) = c.get("packageName").and_then(|v| v.as_str()) {
                let p = pkg.trim().to_lowercase();
                if !p.is_empty() {
                    by_pkg.insert(p, c);
                }
            }
        }

        let mut merged_competitors = Vec::new();
        for raw_remote in remote_comps {
            let Some(remote_comp) = normalize_portable_competitor(raw_remote) else {
                continue;
            };
            let matched_local = if !remote_comp.id.is_empty() {
                by_id.get(&remote_comp.id).copied()
            } else {
                None
            }
            .or_else(|| {
                if !remote_comp.package_name.is_empty() {
                    by_pkg.get(&remote_comp.package_name.to_lowercase()).copied()
                } else {
                    None
                }
            });

            let mut merged_map = serde_json::to_value(&remote_comp)
                .ok()
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();

            if remote_comp.id.is_empty() {
                if let Some(lid) = matched_local.and_then(|m| m.get("id")).and_then(|v| v.as_str()) {
                    merged_map.insert("id".to_string(), Value::String(lid.to_string()));
                }
            }
            if remote_comp.added_at == 0 {
                if let Some(lat) = matched_local.and_then(|m| m.get("addedAt")).and_then(|v| v.as_i64()) {
                    merged_map.insert("addedAt".to_string(), Value::from(lat));
                }
            }
            if let Some(local_obj) = matched_local.and_then(|m| m.as_object()) {
                for &lf in LOCAL_COMPETITOR_FIELDS {
                    if let Some(val) = local_obj.get(lf) {
                        let is_empty_str = val.as_str().map(|s| s.is_empty()).unwrap_or(false);
                        if !val.is_null() && !is_empty_str {
                            merged_map.insert(lf.to_string(), val.clone());
                        }
                    }
                }
            }

            merged_competitors.push(Value::Object(merged_map));
        }

        let prev_portable: Vec<PortableCompetitor> = local_competitors
            .iter()
            .filter_map(normalize_portable_competitor)
            .collect();
        let next_portable: Vec<PortableCompetitor> = merged_competitors
            .iter()
            .filter_map(normalize_portable_competitor)
            .collect();

        if prev_portable != next_portable {
            competitors_changed = true;
            changed = true;
        }
        base.insert("competitors".to_string(), Value::Array(merged_competitors));
    }

    MergeManifestResult {
        project: Value::Object(base),
        changed,
        competitors_changed,
    }
}

pub fn is_sync_conflict_file(file_path: &str) -> bool {
    if file_path.is_empty() {
        return false;
    }
    let normalized = file_path.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("");
    RE_CONFLICT_ANY.is_match(base)
}

pub fn parse_sync_conflict_file(relative_path: &str) -> Option<ParsedSyncConflict> {
    if relative_path.is_empty() {
        return None;
    }
    let normalized = relative_path.replace('\\', "/").trim_start_matches('/').to_string();
    let mut parts: Vec<&str> = normalized.split('/').collect();
    let base = parts.pop()?;
    if !RE_CONFLICT_ANY.is_match(base) {
        return None;
    }

    let mut timestamp = String::new();
    let mut device_prefix = String::new();
    let original_base: String;

    if let Some(cap) = RE_CONFLICT_STAMP.captures(base) {
        timestamp = cap.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
        device_prefix = cap.get(2).map(|m| m.as_str().to_string()).unwrap_or_default();
        original_base = RE_CONFLICT_STAMP.replace(base, "").to_string();
    } else if let Some(conflict_idx) = base.to_lowercase().find(".sync-conflict-") {
        if let Some(dot_idx) = base.rfind('.') {
            if dot_idx > conflict_idx {
                original_base = format!("{}{}", &base[..conflict_idx], &base[dot_idx..]);
            } else {
                original_base = base[..conflict_idx].to_string();
            }
        } else {
            original_base = base[..conflict_idx].to_string();
        }
    } else {
        original_base = base.to_string();
    }

    let mut orig_parts: Vec<&str> = parts.into_iter().filter(|s| !s.is_empty()).collect();
    if !original_base.is_empty() {
        orig_parts.push(&original_base);
    }
    let original_relative_path = orig_parts.join("/");
    let is_manifest_conflict = original_relative_path == SYNCTHING_MANIFEST_REL_PATH;

    Some(ParsedSyncConflict {
        relative_path: normalized,
        original_relative_path,
        timestamp,
        device_prefix,
        is_manifest_conflict,
    })
}

pub fn find_sync_conflicts(relative_paths: &[String]) -> Vec<ParsedSyncConflict> {
    let mut conflicts: Vec<ParsedSyncConflict> = relative_paths
        .iter()
        .filter_map(|p| parse_sync_conflict_file(p))
        .collect();
    conflicts.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    conflicts
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_syncthing_config_xml() {
        let http_xml = r#"<configuration><gui enabled="true" tls="false"><address>127.0.0.1:8384</address><apikey>abc123key</apikey></gui></configuration>"#;
        assert_eq!(
            parse_syncthing_config_xml(http_xml),
            Some(SyncthingConfigXml {
                address: "127.0.0.1:8384".into(),
                api_key: "abc123key".into(),
                tls: false,
                api_url: "http://127.0.0.1:8384".into(),
            })
        );

        let tls_xml = r#"<configuration><gui enabled="true" tls="true"><address>0.0.0.0:8385</address><apikey>secret&amp;key</apikey></gui></configuration>"#;
        assert_eq!(
            parse_syncthing_config_xml(tls_xml),
            Some(SyncthingConfigXml {
                address: "0.0.0.0:8385".into(),
                api_key: "secret&key".into(),
                tls: true,
                api_url: "https://127.0.0.1:8385".into(),
            })
        );

        let ipv6_xml = r#"<configuration><gui tls="false"><address>[::]:8384</address><apikey>xyz</apikey></gui></configuration>"#;
        assert_eq!(parse_syncthing_config_xml(ipv6_xml).unwrap().api_url, "http://127.0.0.1:8384");
        assert!(parse_syncthing_config_xml("<configuration></configuration>").is_none());
    }

    #[test]
    fn parses_paths_and_version_output() {
        let v2 = "Configuration file:\n\t/home/peter/.local/state/syncthing/config.xml\n\nDefault sync folder directory:\n\t/home/peter/Sync\n";
        let p = parse_syncthing_paths_output(v2);
        assert_eq!(p.config_file.as_deref(), Some("/home/peter/.local/state/syncthing/config.xml"));
        assert_eq!(p.default_sync_dir.as_deref(), Some("/home/peter/Sync"));
        assert_eq!(
            parse_syncthing_version_output(r#"syncthing v2.1.7 "Hafnium Hornet" (go1.27.3 linux-amd64)"#).as_deref(),
            Some("v2.1.7")
        );
    }

    #[test]
    fn project_folder_in_sync_root_direct_children_only() {
        assert_eq!(get_project_folder_in_sync_root("/home/user/BAS", "/home/user/BAS/WalletApp", false).as_deref(), Some("WalletApp"));
        assert_eq!(get_project_folder_in_sync_root("/home/user/BAS/", "/home/user/BAS/WalletApp/", false).as_deref(), Some("WalletApp"));
        assert_eq!(get_project_folder_in_sync_root("D:\\BAS_Projects", "d:\\bas_projects\\WalletApp", true).as_deref(), Some("WalletApp"));
        assert_eq!(get_project_folder_in_sync_root("/home/user/BAS", "/home/user/BAS", false), None);
        assert_eq!(get_project_folder_in_sync_root("/home/user/BAS", "/home/user/BAS/nested/WalletApp", false), None);
    }

    #[test]
    fn generates_stignore_and_include() {
        let selected = generate_stignore_bas(
            Some("selected"),
            &["Zeta".into(), "Alpha".into(), "Alpha".into(), "../bad".into(), "sub/dir".into()],
        );
        assert!(selected.contains("!/Alpha/docs\n!/Alpha/docs/**\n!/Alpha/.bas\n!/Alpha/.bas/**\n/Alpha/*\n!/Alpha\n"));
        assert!(selected.ends_with("!/Zeta\n*\n"));
        assert!(!selected.contains("bad"));

        let all_mode = generate_stignore_bas(Some("all"), &["Alpha".into()]);
        assert!(all_mode.ends_with("!/*/docs\n!/*/docs/**\n!/*/.bas\n!/*/.bas/**\n/*/*\n"));

        assert_eq!(ensure_stignore_include(""), "#include .stignore-bas\n");
        assert_eq!(ensure_stignore_include("*.tmp"), "*.tmp\n#include .stignore-bas\n");
        let existing = "#include .stignore-bas\n*.log\n";
        assert_eq!(ensure_stignore_include(existing), existing);
    }

    #[test]
    fn builds_and_merges_portable_manifest() {
        let local = json!({
            "name": "WalletApp",
            "path": "/home/user/BAS/WalletApp",
            "figmaUrl": "https://www.figma.com/old",
            "apkFiles": [{"id": "local_apk", "path": "/local/our.apk", "name": "our.apk", "size": 100}],
            "competitors": [{
                "id": "comp_1",
                "name": "MoMo",
                "packageName": "com.mservice.momotransfer",
                "apkPath": "/local/momo.apk",
                "jadxSourcePath": "/local/jadx_src",
                "jadxStatus": "ready"
            }]
        });
        let remote = json!({
            "schemaVersion": 1,
            "updatedAt": 5000,
            "project": {"name": "WalletApp", "figmaUrl": "https://www.figma.com/new"},
            "competitors": [{
                "id": "comp_1",
                "name": "MoMo Updated",
                "packageName": "com.mservice.momotransfer",
                "notes": "qr, transfer",
                "analysisMode": "hybrid"
            }]
        });
        let merged = merge_portable_project_manifest(&local, &remote);
        assert!(merged.changed);
        assert!(merged.competitors_changed);
        assert_eq!(merged.project["figmaUrl"], "https://www.figma.com/new");
        assert_eq!(merged.project["competitors"][0]["apkPath"], "/local/momo.apk");
        assert_eq!(merged.project["competitors"][0]["name"], "MoMo Updated");
        let second = merge_portable_project_manifest(&merged.project, &remote);
        assert!(!second.changed);
    }

    #[test]
    fn finds_and_parses_sync_conflicts() {
        assert!(is_sync_conflict_file("docs/PRD.sync-conflict-20261125-140000-ABCD123.md"));
        assert!(!is_sync_conflict_file("docs/PRD.md"));
        let conflicts = find_sync_conflicts(&[
            "docs/PRD.md".into(),
            "docs/PRD.sync-conflict-20261125-140000-ABCD123.md".into(),
            ".bas\\project-sync.sync-conflict-20261125-140500-DEV2.json".into(),
        ]);
        assert_eq!(conflicts.len(), 2);
        assert!(conflicts[0].is_manifest_conflict);
        assert_eq!(conflicts[0].original_relative_path, ".bas/project-sync.json");
        assert_eq!(conflicts[1].original_relative_path, "docs/PRD.md");
    }
}
