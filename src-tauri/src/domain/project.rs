use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedAppInfo {
    pub app_name: String,
    pub package_name: String,
    pub icon_url: String,
}

static RE_ID_PARAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[?&]id=([a-zA-Z0-9_.]+)").unwrap());
static RE_RAW_PKG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-zA-Z][a-zA-Z0-9_]*(\.[a-zA-Z][a-zA-Z0-9_]*)+$").unwrap());
static RE_HTML_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static RE_DEC_ENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&#(\d+);").unwrap());
static RE_HEX_ENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)&#x([0-9a-f]+);").unwrap());
static RE_GPLAY_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*[-–—|]\s*(?:Apps on Google Play|Ứng dụng trên Google Play|Google Play Store|Google Play|Apps bei Google Play|Applications sur Google Play|Aplicaciones en Google Play).*$").unwrap()
});
static RE_WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static RE_PROMO_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+[./]\d+\s+[-–—]?\s*").unwrap());
static RE_SEP_TAGLINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([^-:–—|]+)\s*[-:–—|]\s*(.+)$").unwrap());
static RE_VI_DIACRITICS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[àáảãạăắằẳẵặâấầẩẫậèéẻẽẹêếềểễệìíỉĩịòóỏõọôốồổỗộơớờởỡợùúủũụưứừửữựỳýỷỹỵđ]").unwrap()
});
static RE_CAMEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([a-z])([A-Z])").unwrap());
static RE_DASH_UNDERSCORE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[-_]+").unwrap());

static RE_IMG_ICON_1: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<img[^>]+(?:alt=["']Icon image["']|itemprop=["']image["'])[^>]+src=["']([^"']+)["']"#).unwrap()
});
static RE_IMG_ICON_2: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<img[^>]+src=["']([^"']+)["'][^>]+(?:alt=["']Icon image["']|itemprop=["']image["'])"#).unwrap()
});
static RE_OG_IMG_1: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<meta[^>]*property=["']og:image["'][^>]*content=["']([^"']+)["']"#).unwrap()
});
static RE_OG_IMG_2: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<meta[^>]*content=["']([^"']+)["'][^>]*property=["']og:image["']"#).unwrap()
});
static RE_TW_IMG_1: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<meta[^>]*name=["']twitter:image["'][^>]*content=["']([^"']+)["']"#).unwrap()
});
static RE_TW_IMG_2: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<meta[^>]*content=["']([^"']+)["'][^>]*name=["']twitter:image["']"#).unwrap()
});
static RE_LINK_ICON_1: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<link[^>]+rel=["'](?:apple-touch-icon(?:-precomposed)?|icon|shortcut icon)["'][^>]+href=["']([^"']+)["']"#).unwrap()
});
static RE_LINK_ICON_2: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<link[^>]+href=["']([^"']+)["'][^>]+rel=["'](?:apple-touch-icon(?:-precomposed)?|icon|shortcut icon)["']"#).unwrap()
});

static RE_H1: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<h1[^>]*>([\s\S]*?)</h1>").unwrap());
static RE_OG_TITLE_1: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<meta[^>]*property=["']og:title["'][^>]*content=["']([^"']+)["']"#).unwrap()
});
static RE_OG_TITLE_2: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<meta[^>]*content=["']([^"']+)["'][^>]*property=["']og:title["']"#).unwrap()
});
static RE_TW_TITLE_1: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<meta[^>]*name=["']twitter:title["'][^>]*content=["']([^"']+)["']"#).unwrap()
});
static RE_TW_TITLE_2: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<meta[^>]*content=["']([^"']+)["'][^>]*name=["']twitter:title["']"#).unwrap()
});
static RE_TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<title[^>]*>([^<]+)</title>").unwrap());
static RE_STORE_PKG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)/store/apps/details\?id=([a-zA-Z0-9_.]+)").unwrap());
static RE_ITEM_ID_PKG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)data-item-id=["']([a-zA-Z0-9_.]+)["']"#).unwrap());
static RE_LEADING_BULLET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\s*\-•\d.)>:#]+").unwrap());
static RE_SLUG_STRIP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\w\s-]").unwrap());
static RE_SLUG_DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s_]+").unwrap());

static KNOWN_PACKAGES: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    HashMap::from([
        ("com.mservice.momotransaction", "MoMo"),
        ("com.mservice.momotransfer", "MoMo"),
        ("com.zing.zalo", "Zalo"),
        ("com.shopee.vn", "Shopee"),
        ("com.vnpay.mpos", "VNPAY"),
        ("org.telegram.messenger", "Telegram"),
        ("com.spotify.music", "Spotify"),
        ("com.whatsapp", "WhatsApp"),
        ("com.grabtaxi.passenger", "Grab"),
        ("com.facebook.katana", "Facebook"),
        ("com.google.android.youtube", "YouTube"),
        ("com.instagram.android", "Instagram"),
        ("com.tiki.app.home", "Tiki"),
        ("com.lazada.android", "Lazada"),
    ])
});

pub fn extract_play_store_package_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains("://") {
        if let Ok(parsed) = Url::parse(trimmed) {
            for (k, v) in parsed.query_pairs() {
                if k == "id" && !v.trim().is_empty() {
                    return v.trim().to_string();
                }
            }
        }
    }
    if let Some(cap) = RE_ID_PARAM.captures(trimmed) {
        return cap[1].trim().to_string();
    }
    if RE_RAW_PKG.is_match(trimmed) {
        return trimmed.to_string();
    }
    String::new()
}

pub fn clean_store_app_name(raw_title: &str, fallback_name: &str) -> String {
    if raw_title.is_empty() {
        return fallback_name.to_string();
    }

    let mut cleaned = RE_HTML_TAG.replace_all(raw_title, "").to_string();
    cleaned = cleaned
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");

    cleaned = RE_DEC_ENT
        .replace_all(&cleaned, |caps: &Captures| {
            caps[1]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| caps[0].to_string())
        })
        .to_string();

    cleaned = RE_HEX_ENT
        .replace_all(&cleaned, |caps: &Captures| {
            u32::from_str_radix(&caps[1], 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| caps[0].to_string())
        })
        .to_string();

    cleaned = RE_GPLAY_SUFFIX.replace(&cleaned, "").to_string();
    cleaned = RE_WS.replace_all(&cleaned, " ").trim().to_string();
    cleaned = RE_PROMO_PREFIX.replace(&cleaned, "").to_string();

    if let Some(cap) = RE_SEP_TAGLINE.captures(&cleaned) {
        let main_part = cap[1].trim().to_string();
        let tag_part = cap[2].trim();
        if RE_VI_DIACRITICS.is_match(tag_part) {
            cleaned = main_part;
        }
    }

    if RE_VI_DIACRITICS.is_match(&cleaned) {
        if !fallback_name.is_empty() && !RE_VI_DIACRITICS.is_match(fallback_name) {
            return fallback_name.to_string();
        }
        let latin_words: Vec<&str> = cleaned
            .split_whitespace()
            .filter(|w| !RE_VI_DIACRITICS.is_match(w))
            .collect();
        if !latin_words.is_empty() {
            cleaned = latin_words.join(" ");
        }
    }

    if cleaned.is_empty() {
        fallback_name.to_string()
    } else {
        cleaned
    }
}

pub fn infer_app_name_from_package(package_name: &str) -> String {
    let pkg = package_name.trim().to_lowercase();
    if pkg.is_empty() {
        return String::new();
    }
    if let Some(known) = KNOWN_PACKAGES.get(pkg.as_str()) {
        return (*known).to_string();
    }

    let parts: Vec<&str> = pkg.split('.').filter(|p| !p.is_empty()).collect();
    let ignored: HashSet<&str> = HashSet::from([
        "com", "org", "net", "vn", "io", "co", "app", "apps", "android", "mobile", "client",
        "release", "free", "lite", "beta", "debug", "passenger", "music", "messenger", "home",
    ]);
    let target = parts
        .iter()
        .copied()
        .find(|p| !ignored.contains(p))
        .or_else(|| parts.last().copied())
        .unwrap_or("");
    if target.is_empty() {
        return String::new();
    }

    let spaced = RE_DASH_UNDERSCORE.replace_all(target, " ");
    let spaced = RE_CAMEL.replace_all(&spaced, "$1 $2");
    spaced
        .split(' ')
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

pub fn clean_html_url(raw_url: &str) -> String {
    raw_url
        .trim()
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

pub fn extract_app_icon_from_html(html: &str, base_url: &str) -> String {
    if html.is_empty() {
        return String::new();
    }
    let mut icon_url = RE_IMG_ICON_1
        .captures(html)
        .or_else(|| RE_IMG_ICON_2.captures(html))
        .or_else(|| RE_OG_IMG_1.captures(html))
        .or_else(|| RE_OG_IMG_2.captures(html))
        .or_else(|| RE_TW_IMG_1.captures(html))
        .or_else(|| RE_TW_IMG_2.captures(html))
        .or_else(|| RE_LINK_ICON_1.captures(html))
        .or_else(|| RE_LINK_ICON_2.captures(html))
        .map(|c| clean_html_url(&c[1]))
        .unwrap_or_default();

    if !icon_url.is_empty() && !base_url.is_empty() && (icon_url.starts_with('/') || !icon_url.contains("://")) {
        if let Ok(base) = Url::parse(base_url) {
            if let Ok(joined) = base.join(&icon_url) {
                icon_url = joined.to_string();
            }
        }
    }
    icon_url
}

pub fn get_domain_favicon(url_str: &str) -> String {
    let raw = url_str.trim();
    if raw.is_empty() {
        return String::new();
    }
    let candidate = if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let Ok(parsed) = Url::parse(&candidate) else {
        return String::new();
    };
    let Some(host_raw) = parsed.host_str() else {
        return String::new();
    };
    let host = host_raw.trim_start_matches("www.");
    if !host.is_empty() && !host.contains("google.com") {
        let mut out = Url::parse("https://www.google.com/s2/favicons").unwrap();
        out.query_pairs_mut()
            .append_pair("domain", host)
            .append_pair("sz", "128");
        return out.to_string();
    }
    String::new()
}

pub fn extract_app_info_from_html(
    html: &str,
    default_package_name: &str,
    fallback_name: &str,
    base_url: &str,
) -> ExtractedAppInfo {
    if html.is_empty() {
        return ExtractedAppInfo {
            app_name: fallback_name.to_string(),
            package_name: default_package_name.to_string(),
            icon_url: String::new(),
        };
    }

    let mut app_name = String::new();
    if let Some(cap) = RE_H1.captures(html) {
        app_name = clean_store_app_name(&cap[1], fallback_name);
    }
    if app_name.is_empty() {
        if let Some(cap) = RE_OG_TITLE_1.captures(html).or_else(|| RE_OG_TITLE_2.captures(html)) {
            app_name = clean_store_app_name(&cap[1], fallback_name);
        }
    }
    if app_name.is_empty() {
        if let Some(cap) = RE_TW_TITLE_1.captures(html).or_else(|| RE_TW_TITLE_2.captures(html)) {
            app_name = clean_store_app_name(&cap[1], fallback_name);
        }
    }
    if app_name.is_empty() {
        if let Some(cap) = RE_TITLE.captures(html) {
            app_name = clean_store_app_name(&cap[1], fallback_name);
        }
    }

    let mut package_name = default_package_name.to_string();
    if package_name.is_empty() {
        if let Some(cap) = RE_STORE_PKG.captures(html).or_else(|| RE_ITEM_ID_PKG.captures(html)) {
            package_name = cap[1].to_string();
        }
    }

    let icon_url = extract_app_icon_from_html(html, base_url);
    ExtractedAppInfo {
        app_name: if app_name.is_empty() { fallback_name.to_string() } else { app_name },
        package_name,
        icon_url,
    }
}

pub fn parse_benchmark_flows(notes: &str) -> Vec<String> {
    if notes.is_empty() {
        return Vec::new();
    }
    let mut flows = Vec::new();
    for line in notes.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let cleaned = RE_LEADING_BULLET.replace(line, "").trim().to_string();
        if cleaned.is_empty() {
            continue;
        }
        if cleaned.contains(',') || cleaned.contains(';') || cleaned.contains('|') {
            for part in cleaned.split(|c| c == ',' || c == ';' || c == '|') {
                let p = part.trim();
                if !p.is_empty() {
                    flows.push(p.to_string());
                }
            }
        } else {
            flows.push(cleaned);
        }
    }

    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for f in flows {
        let key = f.to_lowercase();
        if !f.is_empty() && seen.insert(key) {
            result.push(f);
        }
    }
    result
}

pub fn format_flow_slug(flow: &str) -> String {
    if flow.trim().is_empty() {
        return String::new();
    }
    let folded: String = flow
        .trim()
        .to_lowercase()
        .nfd()
        .filter(|c| !('\u{0300}'..='\u{036f}').contains(c))
        .collect();
    let replaced = folded.replace('đ', "d");
    let stripped = RE_SLUG_STRIP.replace_all(&replaced, "");
    RE_SLUG_DASH.replace_all(&stripped, "-").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_play_store_package_name() {
        assert_eq!(
            extract_play_store_package_name("https://play.google.com/store/apps/details?id=com.mservice.momotransaction"),
            "com.mservice.momotransaction"
        );
        assert_eq!(
            extract_play_store_package_name("https://play.google.com/store/apps/details?id=com.shopee.vn&hl=vi"),
            "com.shopee.vn"
        );
        assert_eq!(extract_play_store_package_name("market://details?id=com.zing.zalo"), "com.zing.zalo");
        assert_eq!(extract_play_store_package_name("com.spotify.music"), "com.spotify.music");
        assert_eq!(extract_play_store_package_name("https://example.com/not-play-store"), "");
    }

    #[test]
    fn cleans_store_app_name() {
        assert_eq!(clean_store_app_name("Shopee: Mua S&#7855;m Online - Apps on Google Play", ""), "Shopee");
        assert_eq!(clean_store_app_name("10.10 Shopee Thương Hiệu - Apps on Google Play", "Shopee"), "Shopee");
        assert_eq!(clean_store_app_name("MoMo-Trợ Thủ Tài Chính với AI - Ứng dụng trên Google Play", ""), "MoMo");
        assert_eq!(clean_store_app_name("Spotify – Nhạc và podcast | Google Play", ""), "Spotify");
        assert_eq!(clean_store_app_name("<b>Telegram</b> - Google Play Store", ""), "Telegram");
    }

    #[test]
    fn infers_app_name_from_package() {
        assert_eq!(infer_app_name_from_package("com.shopee.vn"), "Shopee");
        assert_eq!(infer_app_name_from_package("com.mservice.momotransfer"), "MoMo");
        assert_eq!(infer_app_name_from_package("vn.com.techcombank.mobile"), "Techcombank");
        assert_eq!(infer_app_name_from_package("com.super_wallet.client"), "Super Wallet");
    }

    #[test]
    fn extracts_app_info_and_icon_from_html() {
        let html = r#"<html><head><title>Shopee: Mua Sắm Online - Apps on Google Play</title></head><body><h1><span>Shopee: Mua Sắm Online</span></h1><a href="/store/apps/details?id=com.shopee.vn">Link</a><img src="https://play-lh.googleusercontent.com/icon=w240" alt="Icon image"></body></html>"#;
        let info = extract_app_info_from_html(html, "", "Shopee", "https://play.google.com");
        assert_eq!(info.app_name, "Shopee");
        assert_eq!(info.package_name, "com.shopee.vn");
        assert_eq!(info.icon_url, "https://play-lh.googleusercontent.com/icon=w240");

        let rel_icon = r#"<link rel="apple-touch-icon" href="/icons/apple-touch-180.png">"#;
        assert_eq!(
            extract_app_icon_from_html(rel_icon, "https://shopee.vn/app"),
            "https://shopee.vn/icons/apple-touch-180.png"
        );
        assert_eq!(
            get_domain_favicon("https://shopee.vn/detail"),
            "https://www.google.com/s2/favicons?domain=shopee.vn&sz=128"
        );
        assert_eq!(get_domain_favicon("https://play.google.com/store/apps/details?id=com.x"), "");
    }

    #[test]
    fn parses_benchmark_flows_and_slugs() {
        assert_eq!(
            parse_benchmark_flows("Onboarding KYC, QR payment flow, voucher redemption"),
            vec!["Onboarding KYC", "QR payment flow", "voucher redemption"]
        );
        assert_eq!(
            parse_benchmark_flows("1. User Registration & KYC\n2. QR Scan & Payment\n- Biometric"),
            vec!["User Registration & KYC", "QR Scan & Payment", "Biometric"]
        );
        assert_eq!(format_flow_slug("Chuyển tiền"), "chuyen-tien");
        assert_eq!(format_flow_slug("Đăng nhập OTP"), "dang-nhap-otp");
        assert_eq!(format_flow_slug("QR Scan & Payment!"), "qr-scan-payment");
    }
}
