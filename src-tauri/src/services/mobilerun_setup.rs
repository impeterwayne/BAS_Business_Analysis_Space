use serde_json::{json, Value};

use crate::platform::local_data_dir;

pub fn mobilerun_setup_root() -> String {
    local_data_dir()
        .join("BA Space")
        .join("mobilerun")
        .to_string_lossy()
        .into_owned()
}

pub fn get_mobilerun_setup_status() -> Value {
    json!({
        "python": { "path": "npx", "version": "latest" },
        "mcpPython": "npx",
        "mcpOutdated": false,
        "bundledWheelId": Value::Null,
        "cliPath": "npx",
        "installing": false,
        "installRoot": mobilerun_setup_root(),
    })
}

pub fn install_mobilerun<F>(mut log: F) -> Value
where
    F: FnMut(&str),
{
    log("mobilerun is configured via npx (@impeterwayne/mobilerun-mcp@latest).");
    log("Done.");
    json!({
        "success": true,
        "status": get_mobilerun_setup_status(),
    })
}
