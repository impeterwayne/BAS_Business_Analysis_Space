use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedAdbDevice {
    pub serial: String,
    pub state: String,
    pub product: String,
    pub model: String,
    pub transport_id: String,
    pub connection_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceEnrichment {
    pub manufacturer: String,
    pub model: String,
    pub android_version: String,
    pub sdk_version: String,
    pub screen_resolution: String,
    pub screen_density: String,
    pub battery_level: Option<i64>,
    pub battery_status: String,
    pub is_charging: bool,
    pub ip_address: Option<String>,
    pub mobilerun_portal_installed: bool,
}

impl Default for DeviceEnrichment {
    fn default() -> Self {
        Self {
            manufacturer: String::new(),
            model: String::new(),
            android_version: String::new(),
            sdk_version: String::new(),
            screen_resolution: String::new(),
            screen_density: String::new(),
            battery_level: None,
            battery_status: "Unknown".to_string(),
            is_charging: false,
            ip_address: None,
            mobilerun_portal_installed: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AaptBadging {
    pub package_name: String,
    pub launch_activity: String,
}

static RE_PHYS_SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)Physical size:\s*(\d+x\d+)").unwrap());
static RE_ANY_SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+x\d+)").unwrap());
static RE_PHYS_DENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)Physical density:\s*(\d+)").unwrap());
static RE_ANY_NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)").unwrap());
static RE_BAT_LEVEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)level:\s*(\d+)").unwrap());
static RE_BAT_STATUS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)status:\s*(\d+)").unwrap());
static RE_AC_PWR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)AC powered:\s*true").unwrap());
static RE_USB_PWR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)USB powered:\s*true").unwrap());
static RE_WLS_PWR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)Wireless powered:\s*true").unwrap());
static RE_INET_IP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"inet\s+([0-9]+\.[0-9]+\.[0-9]+\.[0-9]+)").unwrap());
static RE_AAPT_PKG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)package:\s*name=['"]([^'"]+)['"]"#).unwrap());
static RE_AAPT_ACT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)launchable-activity:\s*name=['"]([^'"]+)['"]"#).unwrap());

pub fn parse_adb_devices_output(raw_output: &str) -> Vec<ParsedAdbDevice> {
    if raw_output.is_empty() {
        return Vec::new();
    }

    let mut devices = Vec::new();
    for line in raw_output.lines().skip(1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }

        let serial = parts[0].to_string();
        let raw_state = parts[1].to_lowercase();
        let state = match raw_state.as_str() {
            "device" | "unauthorized" | "offline" | "bootloader" | "authorizing" => raw_state,
            _ => "unknown".to_string(),
        };

        let mut product = String::new();
        let mut model = String::new();
        let mut transport_id = String::new();

        for item in &parts[2..] {
            if let Some(v) = item.strip_prefix("product:") {
                product = v.to_string();
            } else if let Some(v) = item.strip_prefix("model:") {
                model = v.to_string();
            } else if let Some(v) = item.strip_prefix("transport_id:") {
                transport_id = v.to_string();
            }
        }

        let connection_type = if serial.starts_with("emulator-") {
            "emulator"
        } else if serial.contains(':') {
            "wifi"
        } else {
            "usb"
        }
        .to_string();

        let normalized_model = model.replace('_', " ");
        let final_model = if !normalized_model.is_empty() {
            normalized_model
        } else if !product.is_empty() {
            product.clone()
        } else {
            serial.clone()
        };

        devices.push(ParsedAdbDevice {
            serial,
            state,
            product,
            model: final_model,
            transport_id,
            connection_type,
        });
    }

    devices
}

pub fn parse_device_enrichment(output: &str) -> DeviceEnrichment {
    let mut result = DeviceEnrichment::default();
    if output.is_empty() {
        return result;
    }

    let sections: Vec<&str> = output.split("---BASPLIT---").map(|s| s.trim()).collect();
    if sections.len() < 2 {
        return result;
    }

    result.manufacturer = sections[0].to_string();
    if !sections[1].is_empty() {
        result.model = sections[1].replace('_', " ");
    }
    if let Some(s) = sections.get(2).filter(|s| !s.is_empty()) {
        result.android_version = (*s).to_string();
    }
    if let Some(s) = sections.get(3).filter(|s| !s.is_empty()) {
        result.sdk_version = (*s).to_string();
    }
    if let Some(s) = sections.get(4).filter(|s| !s.is_empty()) {
        if let Some(cap) = RE_PHYS_SIZE.captures(s).or_else(|| RE_ANY_SIZE.captures(s)) {
            result.screen_resolution = cap[1].to_string();
        }
    }
    if let Some(s) = sections.get(5).filter(|s| !s.is_empty()) {
        if let Some(cap) = RE_PHYS_DENS.captures(s).or_else(|| RE_ANY_NUM.captures(s)) {
            result.screen_density = format!("{} dpi", &cap[1]);
        }
    }
    if let Some(battery_raw) = sections.get(6).filter(|s| !s.is_empty()) {
        if let Some(cap) = RE_BAT_LEVEL.captures(battery_raw) {
            result.battery_level = cap[1].parse::<i64>().ok();
        }
        let status_is_2 = RE_BAT_STATUS
            .captures(battery_raw)
            .map(|c| &c[1] == "2")
            .unwrap_or(false);
        result.is_charging = RE_AC_PWR.is_match(battery_raw)
            || RE_USB_PWR.is_match(battery_raw)
            || RE_WLS_PWR.is_match(battery_raw)
            || status_is_2;
        if result.is_charging {
            result.battery_status = "Charging".to_string();
        } else if result.battery_level == Some(100) {
            result.battery_status = "Full".to_string();
        } else {
            result.battery_status = "Discharging".to_string();
        }
    }
    if let Some(s) = sections.get(7).filter(|s| !s.is_empty()) {
        if let Some(cap) = RE_INET_IP.captures(s) {
            result.ip_address = Some(cap[1].to_string());
        }
    }
    if let Some(s) = sections.get(8) {
        if s.contains("com.mobilerun.portal") {
            result.mobilerun_portal_installed = true;
        }
    }

    result
}

pub fn is_package_installed_in_output(raw_output: &str, package_name: &str) -> bool {
    let target = package_name.trim();
    if raw_output.is_empty() || target.is_empty() {
        return false;
    }
    let expected = format!("package:{target}");
    raw_output.lines().any(|line| line.trim() == expected)
}

pub fn parse_aapt_badging(raw_output: &str) -> AaptBadging {
    if raw_output.is_empty() {
        return AaptBadging {
            package_name: String::new(),
            launch_activity: String::new(),
        };
    }
    let package_name = RE_AAPT_PKG
        .captures(raw_output)
        .map(|c| c[1].to_string())
        .unwrap_or_default();
    let launch_activity = RE_AAPT_ACT
        .captures(raw_output)
        .map(|c| c[1].to_string())
        .unwrap_or_default();
    AaptBadging {
        package_name,
        launch_activity,
    }
}

pub fn parse_resolve_activity_output(raw_output: &str) -> String {
    if raw_output.is_empty() {
        return String::new();
    }
    raw_output
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty() && l.contains('/') && !l.starts_with("priority="))
        .unwrap_or("")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices_with_different_connection_types() {
        let sample = "List of devices attached\n\
33081JEHN03270         device product:lynx model:Pixel_7a device:lynx transport_id:1\n\
emulator-5554          device product:sdk_gphone64_x86_64 model:sdk_gphone64_x86_64 device:emulator64_x86_64 transport_id:2\n\
192.168.1.158:5555     device product:dm3q model:SM_S918B device:dm3q transport_id:3\n\
TEST_UNAUTH            unauthorized transport_id:4\n";

        let devices = parse_adb_devices_output(sample);
        assert_eq!(devices.len(), 4);
        assert_eq!(devices[0].serial, "33081JEHN03270");
        assert_eq!(devices[0].state, "device");
        assert_eq!(devices[0].model, "Pixel 7a");
        assert_eq!(devices[0].connection_type, "usb");
        assert_eq!(devices[0].transport_id, "1");

        assert_eq!(devices[1].serial, "emulator-5554");
        assert_eq!(devices[1].connection_type, "emulator");

        assert_eq!(devices[2].serial, "192.168.1.158:5555");
        assert_eq!(devices[2].connection_type, "wifi");
        assert_eq!(devices[2].model, "SM S918B");

        assert_eq!(devices[3].serial, "TEST_UNAUTH");
        assert_eq!(devices[3].state, "unauthorized");
    }

    #[test]
    fn parses_device_enrichment() {
        let sample = "Google\n---BASPLIT---\nPixel 7a\n---BASPLIT---\n14\n---BASPLIT---\n34\n---BASPLIT---\nPhysical size: 1080x2400\n---BASPLIT---\nPhysical density: 420\n---BASPLIT---\nCurrent Battery Service state:\n  AC powered: false\n  USB powered: true\n  status: 2\n  level: 82\n---BASPLIT---\n46: wlan0: inet 192.168.1.158/24 brd 192.168.1.255\n---BASPLIT---\npackage:/data/app/com.mobilerun.portal-base.apk";
        let enriched = parse_device_enrichment(sample);
        assert_eq!(enriched.manufacturer, "Google");
        assert_eq!(enriched.model, "Pixel 7a");
        assert_eq!(enriched.android_version, "14");
        assert_eq!(enriched.sdk_version, "34");
        assert_eq!(enriched.screen_resolution, "1080x2400");
        assert_eq!(enriched.screen_density, "420 dpi");
        assert_eq!(enriched.battery_level, Some(82));
        assert!(enriched.is_charging);
        assert_eq!(enriched.battery_status, "Charging");
        assert_eq!(enriched.ip_address.as_deref(), Some("192.168.1.158"));
        assert!(enriched.mobilerun_portal_installed);
    }

    #[test]
    fn matches_exact_installed_package() {
        let pm = "\npackage:com.example.app.other\npackage:com.mservice.momotransfer\npackage:com.example.app\npackage:com.example.apple\n";
        assert!(is_package_installed_in_output(pm, "com.mservice.momotransfer"));
        assert!(is_package_installed_in_output(pm, "com.example.app"));
        assert!(!is_package_installed_in_output(pm, "com.mservice.momo"));
        assert!(!is_package_installed_in_output(pm, "com.example"));
        assert!(!is_package_installed_in_output("", "com.example.app"));
        assert!(!is_package_installed_in_output(pm, ""));
    }

    #[test]
    fn parses_aapt_badging() {
        let sample = "package: name='com.shopee.vn' versionCode='32001'\nlaunchable-activity: name='com.shopee.app.ui.home.HomeActivity' label='Shopee'\n";
        let parsed = parse_aapt_badging(sample);
        assert_eq!(parsed.package_name, "com.shopee.vn");
        assert_eq!(parsed.launch_activity, "com.shopee.app.ui.home.HomeActivity");
        assert_eq!(parse_aapt_badging("").package_name, "");
    }

    #[test]
    fn parses_resolve_activity_output() {
        let sample = "priority=0 preferredOrder=0\ncom.android.settings/.Settings\n";
        assert_eq!(parse_resolve_activity_output(sample), "com.android.settings/.Settings");
        assert_eq!(parse_resolve_activity_output(""), "");
    }
}
