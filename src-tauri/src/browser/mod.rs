use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserBridgeInfo {
    pub running: bool,
    pub port: u16,
    pub auth_token: String,
    pub endpoint_url: String,
    pub supported_browsers: Vec<String>,
}

pub fn default_bridge_info(port: u16, auth_token: String, running: bool) -> BrowserBridgeInfo {
    BrowserBridgeInfo {
        running,
        port,
        auth_token,
        endpoint_url: format!("http://127.0.0.1:{port}"),
        supported_browsers: vec![
            "Google Chrome".into(),
            "Microsoft Edge".into(),
            "Brave".into(),
            "Mozilla Firefox".into(),
        ],
    }
}
