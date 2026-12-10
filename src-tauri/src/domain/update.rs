use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::LazyLock;

pub const DEFAULT_GITHUB_OWNER: &str = "impeterwayne";
pub const DEFAULT_GITHUB_REPO: &str = "BAS_Business_Analysis_Space";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSemver {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Vec<String>,
    pub normalized: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppReleaseAsset {
    pub id: u64,
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub size_approximate: bool,
    pub download_url: String,
    pub content_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub name: String,
    pub body: String,
    pub html_url: String,
    pub published_at: String,
    pub assets: Vec<AppReleaseAsset>,
    pub recommended_asset: Option<AppReleaseAsset>,
    pub update_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AtomReleaseEntry {
    pub name: String,
    pub published_at: String,
    pub body: String,
}

static RE_SEMVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$").unwrap());
static RE_META_EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(blockmap|sha256|sha512|sig|asc)$").unwrap());
static RE_LATEST_YML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^latest.*\.ya?ml$").unwrap());
static RE_ARCH_UNIV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[._-])universal(?:$|[._-])").unwrap());
static RE_ARCH_ARM64: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[._-])(arm64|aarch64)(?:$|[._-])").unwrap());
static RE_ARCH_X64: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[._-])(x64|x86_64|amd64)(?:$|[._-])").unwrap());
static RE_HUMAN_SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(\d+(?:\.\d+)?)\s*(Bytes|B|KB|MB|GB)$").unwrap());
static RE_TAG_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^https?://github\.com/[^/]+/[^/]+/releases/tag/([^/?#]+)").unwrap());
static RE_LI_BLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<li\b[\s\S]*?</li>").unwrap());
static RE_HREF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)href="([^"]+)""#).unwrap());
static RE_SIZE_IN_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)>\s*(\d+(?:\.\d+)?\s*(?:Bytes|B|KB|MB|GB))\s*<").unwrap());
static RE_SIZE_ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(\d+(?:\.\d+)?\s*(?:Bytes|B|KB|MB|GB))\b").unwrap());
static RE_XML_ENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(?:#(\d+)|#x([0-9a-fA-F]+)|([a-zA-Z]+));").unwrap());
static RE_A_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<a\b[^>]*href="([^"]*)"[^>]*>([\s\S]*?)</a>"#).unwrap());
static RE_H_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<h[1-6]\b[^>]*>([\s\S]*?)</h[1-6]>").unwrap());
static RE_CODE_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<code\b[^>]*>([\s\S]*?)</code>").unwrap());
static RE_BOLD_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<(?:strong|b)\b[^>]*>([\s\S]*?)</(?:strong|b)>").unwrap());
static RE_LI_OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<li\b[^>]*>").unwrap());
static RE_LI_CLOSE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</li>").unwrap());
static RE_BR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>").unwrap());
static RE_BLOCK_TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</?(?:p|div|ul|ol|blockquote|pre)\b[^>]*>").unwrap());
static RE_ANY_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static RE_SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]+").unwrap());
static RE_MANY_NL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").unwrap());
static RE_ATOM_ENTRY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<entry\b[\s\S]*?</entry>").unwrap());
static RE_ATOM_LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<link\b[^>]*href="([^"]+)"[^>]*>"#).unwrap());
static RE_ATOM_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<id>([\s\S]*?)</id>").unwrap());
static RE_ATOM_TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<title\b[^>]*>([\s\S]*?)</title>").unwrap());
static RE_ATOM_UPDATED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<updated\b[^>]*>([\s\S]*?)</updated>").unwrap());
static RE_ATOM_CONTENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<content\b([^>]*)>([\s\S]*?)</content>").unwrap());
static RE_TYPE_HTML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)type\s*=\s*"html""#).unwrap());

pub fn current_node_platform() -> &'static str {
    if cfg!(target_os = "windows") {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    }
}

pub fn current_node_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        "x86" => "ia32",
        other => other,
    }
}

pub fn parse_semver(raw: &str) -> Option<ParsedSemver> {
    let trimmed = raw.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    if trimmed.is_empty() {
        return None;
    }
    let without_build = trimmed.split('+').next().unwrap_or("");
    let cap = RE_SEMVER.captures(without_build)?;
    let major: u64 = cap[1].parse().ok()?;
    let minor: u64 = cap[2].parse().ok()?;
    let patch: u64 = cap[3].parse().ok()?;
    let prerelease: Vec<String> = cap
        .get(4)
        .map(|m| m.as_str().split('.').filter(|s| !s.is_empty()).map(str::to_string).collect())
        .unwrap_or_default();
    let normalized = if prerelease.is_empty() {
        format!("{major}.{minor}.{patch}")
    } else {
        format!("{major}.{minor}.{patch}-{}", prerelease.join("."))
    };
    Some(ParsedSemver {
        major,
        minor,
        patch,
        prerelease,
        normalized,
    })
}

fn compare_prerelease_id(a: &str, b: &str) -> Ordering {
    let a_num = a.chars().all(|c| c.is_ascii_digit()) && !a.is_empty();
    let b_num = b.chars().all(|c| c.is_ascii_digit()) && !b.is_empty();
    match (a_num, b_num) {
        (true, true) => a.parse::<u64>().unwrap_or(0).cmp(&b.parse::<u64>().unwrap_or(0)),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => a.cmp(b),
    }
}

pub fn compare_versions(a: &str, b: &str) -> i8 {
    let pa = parse_semver(a);
    let pb = parse_semver(b);
    let (Some(pa), Some(pb)) = (pa, pb) else {
        return match (parse_semver(a), parse_semver(b)) {
            (None, None) => 0,
            (None, Some(_)) => -1,
            (Some(_), None) => 1,
            _ => 0,
        };
    };

    for ord in [
        pa.major.cmp(&pb.major),
        pa.minor.cmp(&pb.minor),
        pa.patch.cmp(&pb.patch),
    ] {
        if ord != Ordering::Equal {
            return if ord == Ordering::Greater { 1 } else { -1 };
        }
    }

    match (pa.prerelease.is_empty(), pb.prerelease.is_empty()) {
        (true, true) => return 0,
        (true, false) => return 1,
        (false, true) => return -1,
        (false, false) => {}
    }

    let max_len = pa.prerelease.len().max(pb.prerelease.len());
    for i in 0..max_len {
        match (pa.prerelease.get(i), pb.prerelease.get(i)) {
            (None, Some(_)) => return -1,
            (Some(_), None) => return 1,
            (Some(ai), Some(bi)) => {
                let ord = compare_prerelease_id(ai, bi);
                if ord != Ordering::Equal {
                    return if ord == Ordering::Greater { 1 } else { -1 };
                }
            }
            (None, None) => {}
        }
    }
    0
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    let (Some(l), Some(c)) = (parse_semver(latest), parse_semver(current)) else {
        return false;
    };
    compare_versions(&l.normalized, &c.normalized) > 0
}

pub fn is_installable_release_asset(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    if RE_META_EXT.is_match(trimmed) {
        return false;
    }
    if RE_LATEST_YML.is_match(trimmed) {
        return false;
    }
    if trimmed.eq_ignore_ascii_case("RELEASES") {
        return false;
    }
    true
}

fn detect_asset_arch(lower_name: &str) -> Option<&'static str> {
    if RE_ARCH_UNIV.is_match(lower_name) {
        return Some("universal");
    }
    if RE_ARCH_ARM64.is_match(lower_name) {
        return Some("arm64");
    }
    if RE_ARCH_X64.is_match(lower_name) {
        return Some("x64");
    }
    None
}

pub fn score_asset_for_platform(asset_name: &str, platform: &str, arch: &str) -> i32 {
    let lower = asset_name.to_lowercase();
    let mut score: i32 = 0;

    if platform == "win32" {
        if lower.ends_with(".exe") {
            if lower.contains("setup") {
                score = 100;
            } else if !lower.contains("portable") {
                score = 80;
            } else {
                score = 60;
            }
        } else if lower.ends_with(".msi") {
            score = 50;
        }
    } else if platform == "darwin" {
        if lower.ends_with(".dmg") {
            score = 90;
        } else if lower.ends_with(".zip") {
            score = 75;
        } else if lower.ends_with(".pkg") {
            score = 65;
        }
    } else if platform == "linux" {
        if lower.ends_with(".appimage") {
            score = 95;
        } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            score = 70;
        } else if lower.ends_with(".deb") || lower.ends_with(".rpm") {
            score = 60;
        }
    }

    if score <= 0 {
        return 0;
    }

    if let Some(asset_arch) = detect_asset_arch(&lower) {
        if asset_arch == "universal" {
            score += 5;
        } else if !arch.is_empty() {
            if asset_arch == arch {
                score += 15;
            } else {
                score -= 50;
            }
        }
    }

    score
}

pub fn select_release_asset(
    assets: Vec<AppReleaseAsset>,
    platform: &str,
    arch: &str,
) -> (Option<AppReleaseAsset>, Vec<AppReleaseAsset>) {
    let mut scored: Vec<(i32, usize, AppReleaseAsset)> = assets
        .into_iter()
        .filter(|a| is_installable_release_asset(&a.name))
        .enumerate()
        .map(|(idx, asset)| {
            let s = score_asset_for_platform(&asset.name, platform, arch);
            (s, idx, asset)
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let recommended = scored
        .first()
        .filter(|(s, _, _)| *s > 0)
        .map(|(_, _, a)| a.clone());
    let all = scored.into_iter().map(|(_, _, a)| a).collect();
    (recommended, all)
}

pub fn parse_human_file_size(text: &str) -> u64 {
    let Some(cap) = RE_HUMAN_SIZE.captures(text.trim()) else {
        return 0;
    };
    let Ok(val) = cap[1].parse::<f64>() else {
        return 0;
    };
    if !val.is_finite() || val < 0.0 {
        return 0;
    }
    let power: u32 = match cap[2].to_uppercase().as_str() {
        "B" | "BYTES" => 0,
        "KB" => 1,
        "MB" => 2,
        "GB" => 3,
        _ => return 0,
    };
    (val * 1024_f64.powi(power as i32)).round() as u64
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex_str, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

pub fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn extract_tag_from_release_url(url: &str) -> String {
    let Some(cap) = RE_TAG_URL.captures(url.trim()) else {
        return String::new();
    };
    percent_decode(&cap[1]).trim().to_string()
}

pub fn parse_expanded_assets_html(
    html: &str,
    repo_owner: &str,
    repo_repo: &str,
    tag_name: &str,
) -> Vec<AppReleaseAsset> {
    if html.is_empty() || repo_owner.is_empty() || repo_repo.is_empty() || tag_name.is_empty() {
        return Vec::new();
    }
    let prefix_raw = format!("/{repo_owner}/{repo_repo}/releases/download/{tag_name}/").to_lowercase();
    let prefix_encoded = format!(
        "/{repo_owner}/{repo_repo}/releases/download/{}/",
        percent_encode_component(tag_name)
    )
    .to_lowercase();

    let blocks: Vec<&str> = {
        let found: Vec<&str> = RE_LI_BLOCK.find_iter(html).map(|m| m.as_str()).collect();
        if found.is_empty() { vec![html] } else { found }
    };

    let mut seen = HashSet::new();
    let mut assets = Vec::new();

    for block in blocks {
        for cap in RE_HREF.captures_iter(block) {
            let href = cap[1].split('?').next().unwrap_or("").split('#').next().unwrap_or("");
            let href_lower = href.to_lowercase();
            let raw_file_name = if href_lower.starts_with(&prefix_encoded) {
                &href[prefix_encoded.len()..]
            } else if href_lower.starts_with(&prefix_raw) {
                &href[prefix_raw.len()..]
            } else {
                continue;
            };
            if raw_file_name.is_empty() || raw_file_name.contains('/') {
                continue;
            }
            let name = percent_decode(raw_file_name);
            if name.is_empty() || !seen.insert(name.clone()) {
                continue;
            }
            let size = RE_SIZE_IN_TAG
                .captures(block)
                .or_else(|| RE_SIZE_ANY.captures(block))
                .map(|c| parse_human_file_size(&c[1]))
                .unwrap_or(0);

            assets.push(AppReleaseAsset {
                id: 0,
                name,
                size,
                size_approximate: true,
                download_url: format!("https://github.com{href}"),
                content_type: String::new(),
            });
        }
    }

    assets
}

pub fn decode_xml_entities(input: &str) -> String {
    RE_XML_ENT
        .replace_all(input, |caps: &Captures| {
            if let Some(dec) = caps.get(1) {
                if let Some(ch) = dec.as_str().parse::<u32>().ok().and_then(char::from_u32) {
                    return ch.to_string();
                }
            } else if let Some(hex_m) = caps.get(2) {
                if let Some(ch) = u32::from_str_radix(hex_m.as_str(), 16).ok().and_then(char::from_u32) {
                    return ch.to_string();
                }
            } else if let Some(named) = caps.get(3) {
                match named.as_str() {
                    "amp" => return "&".to_string(),
                    "lt" => return "<".to_string(),
                    "gt" => return ">".to_string(),
                    "quot" => return "\"".to_string(),
                    "apos" => return "'".to_string(),
                    "nbsp" => return " ".to_string(),
                    _ => {}
                }
            }
            caps[0].to_string()
        })
        .to_string()
}

pub fn html_snippet_to_markdown(html: &str) -> String {
    if html.is_empty() {
        return String::new();
    }
    let mut text = html.replace("\r\n", "\n").replace('\r', "\n");

    text = RE_A_TAG
        .replace_all(&text, |caps: &Captures| {
            let href = decode_xml_entities(&caps[1]).trim().to_string();
            let inner = RE_ANY_TAG.replace_all(&caps[2], "");
            let label = decode_xml_entities(&inner).trim().to_string();
            if (href.starts_with("http://") || href.starts_with("https://")) && !label.is_empty() {
                format!("[{label}]({href})")
            } else if !label.is_empty() {
                label
            } else {
                href
            }
        })
        .to_string();

    text = RE_H_TAG
        .replace_all(&text, |caps: &Captures| {
            let heading = RE_ANY_TAG.replace_all(&caps[1], "").trim().to_string();
            if heading.is_empty() { "\n".to_string() } else { format!("\n### {heading}\n") }
        })
        .to_string();

    text = RE_CODE_TAG
        .replace_all(&text, |caps: &Captures| {
            let code = RE_ANY_TAG.replace_all(&caps[1], "").trim().to_string();
            if code.is_empty() { String::new() } else { format!("`{code}`") }
        })
        .to_string();

    text = RE_BOLD_TAG
        .replace_all(&text, |caps: &Captures| {
            let bold = RE_ANY_TAG.replace_all(&caps[1], "").trim().to_string();
            if bold.is_empty() { String::new() } else { format!("**{bold}**") }
        })
        .to_string();

    text = RE_LI_OPEN.replace_all(&text, "\n- ").to_string();
    text = RE_LI_CLOSE.replace_all(&text, "").to_string();
    text = RE_BR.replace_all(&text, "\n").to_string();
    text = RE_BLOCK_TAGS.replace_all(&text, "\n").to_string();
    text = RE_ANY_TAG.replace_all(&text, "").to_string();
    text = decode_xml_entities(&text);

    let joined = text
        .lines()
        .map(|l| RE_SPACES.replace_all(l, " ").trim().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    RE_MANY_NL.replace_all(&joined, "\n\n").trim().to_string()
}

pub fn parse_releases_atom_entry(xml: &str, tag_name: &str) -> Option<AtomReleaseEntry> {
    if xml.is_empty() || tag_name.is_empty() {
        return None;
    }
    let target_lower = tag_name.trim().to_lowercase();
    for entry_m in RE_ATOM_ENTRY.find_iter(xml) {
        let entry = entry_m.as_str();
        let link_tag = RE_ATOM_LINK
            .captures(entry)
            .map(|c| extract_tag_from_release_url(&decode_xml_entities(&c[1])))
            .unwrap_or_default();
        let id_tag = RE_ATOM_ID
            .captures(entry)
            .map(|c| {
                let decoded = decode_xml_entities(&c[1]);
                decoded.trim().rsplit('/').next().unwrap_or("").to_string()
            })
            .unwrap_or_default();

        if link_tag.to_lowercase() != target_lower && id_tag.to_lowercase() != target_lower {
            continue;
        }

        let name = RE_ATOM_TITLE
            .captures(entry)
            .map(|c| decode_xml_entities(&c[1]).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| tag_name.to_string());
        let published_at = RE_ATOM_UPDATED
            .captures(entry)
            .map(|c| decode_xml_entities(&c[1]).trim().to_string())
            .unwrap_or_default();

        let mut body = String::new();
        if let Some(cap) = RE_ATOM_CONTENT.captures(entry) {
            let attrs = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            let raw_content = decode_xml_entities(&cap[2]).trim().to_string();
            if !raw_content.is_empty() && raw_content != "No content." {
                if RE_TYPE_HTML.is_match(attrs) {
                    body = html_snippet_to_markdown(&raw_content);
                } else {
                    body = raw_content;
                }
            }
        }

        return Some(AtomReleaseEntry {
            name,
            published_at,
            body,
        });
    }
    None
}

pub fn parse_github_release(
    raw_release: &Value,
    current_version: &str,
    platform: &str,
    arch: &str,
) -> AppReleaseInfo {
    let tag_name = raw_release
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let version = parse_semver(&tag_name)
        .map(|s| s.normalized)
        .unwrap_or_else(|| {
            tag_name
                .strip_prefix('v')
                .or_else(|| tag_name.strip_prefix('V'))
                .unwrap_or(&tag_name)
                .to_string()
        });

    let mapped_assets: Vec<AppReleaseAsset> = raw_release
        .get("assets")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|asset| {
                    let name = asset.get("name")?.as_str()?.to_string();
                    let download_url = asset
                        .get("browser_download_url")
                        .or_else(|| asset.get("downloadUrl"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())?
                        .to_string();
                    let id = asset.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                    let size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                    let size_approximate = asset
                        .get("sizeApproximate")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let content_type = asset
                        .get("content_type")
                        .or_else(|| asset.get("contentType"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    Some(AppReleaseAsset {
                        id,
                        name,
                        size,
                        size_approximate,
                        download_url,
                        content_type,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let (recommended_asset, assets) = select_release_asset(mapped_assets, platform, arch);
    let name = raw_release
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&tag_name)
        .to_string();

    AppReleaseInfo {
        tag_name,
        version: version.clone(),
        name,
        body: raw_release.get("body").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        html_url: raw_release.get("html_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        published_at: raw_release.get("published_at").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        assets,
        recommended_asset,
        update_available: is_newer_version(&version, current_version),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_and_compares_semver() {
        let v = parse_semver(" 2.0.0-beta.1+build42 ").unwrap();
        assert_eq!(v.major, 2);
        assert_eq!(v.prerelease, vec!["beta", "1"]);
        assert_eq!(v.normalized, "2.0.0-beta.1");
        assert!(parse_semver("not-a-version").is_none());

        assert_eq!(compare_versions("1.8.2", "v1.8.2"), 0);
        assert_eq!(compare_versions("1.9.0", "1.9.0-beta.1"), 1);
        assert_eq!(compare_versions("1.9.0-beta.10", "1.9.0-beta.2"), 1);
        assert_eq!(compare_versions("1.9.0-1", "1.9.0-alpha"), -1);
        assert!(is_newer_version("v1.8.3", "1.8.2"));
        assert!(!is_newer_version("v1.8.2", "1.8.2"));
    }

    #[test]
    fn selects_best_release_asset_per_platform() {
        let mk = |name: &str| AppReleaseAsset {
            id: 0,
            name: name.into(),
            size: 1000,
            size_approximate: false,
            download_url: format!("https://github.com/x/y/releases/download/v1/{name}"),
            content_type: String::new(),
        };
        let assets = vec![
            mk("latest.yml"),
            mk("BA.Space-1.8.3-Setup.exe.blockmap"),
            mk("BA.Space-1.8.3-Portable.exe"),
            mk("BA.Space-1.8.3-Setup.exe"),
            mk("BA.Space-1.8.3-mac-arm64.dmg"),
            mk("BA.Space-1.8.3-mac-x64.dmg"),
            mk("BA.Space-1.8.3-linux-x64.tar.gz"),
            mk("BA.Space-1.8.3-linux-x64.AppImage"),
        ];
        assert_eq!(select_release_asset(assets.clone(), "win32", "x64").0.unwrap().name, "BA.Space-1.8.3-Setup.exe");
        assert_eq!(select_release_asset(assets.clone(), "darwin", "arm64").0.unwrap().name, "BA.Space-1.8.3-mac-arm64.dmg");
        assert_eq!(select_release_asset(assets.clone(), "darwin", "x64").0.unwrap().name, "BA.Space-1.8.3-mac-x64.dmg");
        assert_eq!(select_release_asset(assets, "linux", "x64").0.unwrap().name, "BA.Space-1.8.3-linux-x64.AppImage");
    }

    #[test]
    fn parses_expanded_assets_and_atom() {
        assert_eq!(parse_human_file_size("380 MB"), 380 * 1024 * 1024);
        assert_eq!(
            extract_tag_from_release_url("https://github.com/org/repo/releases/tag/v2.0.0%2B1?foo=bar"),
            "v2.0.0+1"
        );
        let html = r#"<ul><li><a href="/impeterwayne/BAS_Business_Analysis_Space/releases/download/v1.8.2/BA-Space-1.8.2-linux-x86_64.AppImage">App</a><span>380 MB</span></li></ul>"#;
        let assets = parse_expanded_assets_html(html, "impeterwayne", "BAS_Business_Analysis_Space", "v1.8.2");
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].size, 380 * 1024 * 1024);

        let atom = r#"<feed><entry><id>tag:github.com,2008:Repository/1/v1.8.0</id><updated>2026-11-22T00:20:41Z</updated><link href="https://github.com/impeterwayne/BAS_Business_Analysis_Space/releases/tag/v1.8.0"/><title>Release 1.8.0</title><content type="html">&lt;h2&gt;What&#39;s Changed&lt;/h2&gt;&lt;ul&gt;&lt;li&gt;&lt;strong&gt;Updater&lt;/strong&gt; (&lt;code&gt;app.ts&lt;/code&gt;) &lt;a href=&quot;https://github.com&quot;&gt;link&lt;/a&gt;&lt;/li&gt;&lt;/ul&gt;</content></entry></feed>"#;
        let entry = parse_releases_atom_entry(atom, "v1.8.0").unwrap();
        assert_eq!(entry.name, "Release 1.8.0");
        assert!(entry.body.contains("### What's Changed"));
        assert!(entry.body.contains("- **Updater** (`app.ts`) [link](https://github.com)"));

        let parsed = parse_github_release(
            &json!({
                "tag_name": "v1.9.0",
                "name": "Release 1.9.0",
                "assets": [{ "id": 2, "name": "BA-Space-1.9.0-linux-x64.AppImage", "size": 1024, "browser_download_url": "https://github.com/x/y/releases/download/v1.9.0/BA-Space-1.9.0-linux-x64.AppImage" }]
            }),
            "1.8.2",
            "linux",
            "x64",
        );
        assert!(parsed.update_available);
        assert_eq!(parsed.recommended_asset.unwrap().name, "BA-Space-1.9.0-linux-x64.AppImage");
    }
}
