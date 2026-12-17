//! Konfigurasi file `config.toml` + override environment `ACS_*`.
//!
//! Nilai di sini adalah dasar; tuning runtime dari dashboard disimpan sebagai
//! override database di `state::AppState::settings` dan menang atas file ini.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub server: Server,
    pub acs: Acs,
    pub auth: Auth,
    pub branding: Branding,
    pub webhook: Webhook,
    pub import: Import,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub bind: String,
    pub cwmp_port: u16,
    pub nbi_port: u16,
    pub admin_port: u16,
    pub db_path: String,
    pub profiles_dir: String,
    pub firmware_dir: String,
    /// URL publik ACS untuk Download firmware, mis. http://192.168.1.10:7547
    pub public_base_url: String,
    pub cors_origins: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Acs {
    pub periodic_inform_interval: u32,
    /// Refresh tier standard (core+standard) diulang paling cepat tiap sekian detik per device.
    pub standard_refresh_interval_secs: u64,
    /// Batas request CWMP yang diproses bersamaan (backpressure thundering herd).
    pub max_concurrent_cwmp_sessions: usize,
    /// Berapa lama request CWMP boleh antre menunggu slot sebelum dibalas 503.
    pub cwmp_queue_timeout_secs: u64,
    /// Batas Connection Request (summon) keluar bersamaan.
    pub max_concurrent_summons: usize,
    /// Sebaran acak interval periodic per device, persen (0-50). Anti thundering herd.
    pub periodic_jitter_percent: u32,
    pub discovery: bool,
    pub auto_refresh: bool,
    pub refresh_modules: Vec<String>,
    pub rx_critical_dbm: f64,
    pub task_retention_per_device: u32,
    pub fault_retention: u32,
    pub session_timeout_secs: u64,
    pub max_body_kb: usize,
    pub sync_connection_request: bool,
    pub connection_request_username: String,
    pub connection_request_password: String,
    pub summon_auth: String, // auto|none|basic|digest
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Auth {
    pub admin_username: String,
    /// Kosong = generate acak saat first-run (dicetak sekali) atau env ACS_ADMIN_PASSWORD.
    pub admin_password: String,
    pub nbi_api_key: String,
    pub cpe_username: String,
    pub cpe_password: String,
    pub session_secret: String,
    pub session_ttl_hours: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Branding {
    pub app_name: String,
    pub accent_color: String,
    pub logo_path: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Webhook {
    pub url: String,
    pub events: Vec<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Import {
    pub genieacs_nbi_url: String,
}
impl Default for Server {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0".into(),
            cwmp_port: 7547,
            nbi_port: 7557,
            admin_port: 5000,
            db_path: "satset-acs.db".into(),
            profiles_dir: "profiles".into(),
            firmware_dir: "firmware".into(),
            public_base_url: String::new(),
            cors_origins: vec![],
        }
    }
}
impl Default for Acs {
    fn default() -> Self {
        Self {
            periodic_inform_interval: 300,
            standard_refresh_interval_secs: 21600,
            max_concurrent_cwmp_sessions: 64,
            cwmp_queue_timeout_secs: 30,
            max_concurrent_summons: 16,
            periodic_jitter_percent: 20,
            discovery: false,
            auto_refresh: true,
            refresh_modules: vec![
                "summary".into(),
                "optical".into(),
                "wan".into(),
                "wlan".into(),
                "lan".into(),
                "hosts".into(),
                "user".into(),
            ],
            rx_critical_dbm: -27.0,
            task_retention_per_device: 100,
            fault_retention: 1000,
            session_timeout_secs: 120,
            max_body_kb: 2048,
            sync_connection_request: false,
            connection_request_username: String::new(),
            connection_request_password: String::new(),
            summon_auth: "auto".into(),
        }
    }
}
impl Default for Auth {
    fn default() -> Self {
        Self {
            admin_username: "admin".into(),
            admin_password: String::new(),
            nbi_api_key: String::new(),
            cpe_username: String::new(),
            cpe_password: String::new(),
            session_secret: String::new(),
            session_ttl_hours: 12,
        }
    }
}
impl Default for Branding {
    fn default() -> Self {
        Self {
            app_name: "Satset ACS".into(),
            accent_color: "#62A7EA".into(),
            logo_path: String::new(),
        }
    }
}
impl Default for Webhook {
    fn default() -> Self {
        Self {
            url: String::new(),
            events: vec![
                "inform".into(),
                "device_online".into(),
                "device_offline".into(),
                "fault".into(),
                "rx_kritis".into(),
            ],
        }
    }
}
impl Config {
    pub fn load(path: Option<&Path>) -> Result<Config, String> {
        let mut cfg = Config::default();
        if let Some(p) = path {
            if p.exists() {
                let text =
                    std::fs::read_to_string(p).map_err(|e| format!("baca {}: {e}", p.display()))?;
                cfg = toml::from_str(&text).map_err(|e| format!("parse {}: {e}", p.display()))?;
                check_perms(p);
            }
        }
        cfg.apply_env();
        cfg.validate()?;
        Ok(cfg)
    }
    pub fn apply_env(&mut self) {
        let g = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        if let Some(v) = g("ACS_BIND") {
            self.server.bind = v;
        }
        if let Some(v) = g("ACS_CWMP_PORT") {
            if let Ok(n) = v.parse() {
                self.server.cwmp_port = n;
            }
        }
        if let Some(v) = g("ACS_NBI_PORT") {
            if let Ok(n) = v.parse() {
                self.server.nbi_port = n;
            }
        }
        if let Some(v) = g("ACS_ADMIN_PORT") {
            if let Ok(n) = v.parse() {
                self.server.admin_port = n;
            }
        }
        if let Some(v) = g("ACS_DB_PATH") {
            self.server.db_path = v;
        }
        if let Some(v) = g("ACS_PROFILES_DIR") {
            self.server.profiles_dir = v;
        }
        if let Some(v) = g("ACS_FIRMWARE_DIR") {
            self.server.firmware_dir = v;
        }
        if let Some(v) = g("ACS_PUBLIC_BASE_URL") {
            self.server.public_base_url = v;
        }
        if let Some(v) = g("ACS_ADMIN_USERNAME") {
            self.auth.admin_username = v;
        }
        if let Some(v) = g("ACS_ADMIN_PASSWORD") {
            self.auth.admin_password = v;
        }
        if let Some(v) = g("ACS_NBI_API_KEY") {
            self.auth.nbi_api_key = v;
        }
        if let Some(v) = g("ACS_CPE_USERNAME") {
            self.auth.cpe_username = v;
        }
        if let Some(v) = g("ACS_CPE_PASSWORD") {
            self.auth.cpe_password = v;
        }
        if let Some(v) = g("ACS_SESSION_SECRET") {
            self.auth.session_secret = v;
        }
        if let Some(v) = g("ACS_PERIODIC_INFORM") {
            if let Ok(n) = v.parse() {
                self.acs.periodic_inform_interval = n;
            }
        }
        if let Some(v) = g("ACS_STANDARD_REFRESH_SECS") {
            if let Ok(n) = v.parse() {
                self.acs.standard_refresh_interval_secs = n;
            }
        }
        if let Some(v) = g("ACS_MAX_CWMP_SESSIONS") {
            if let Ok(n) = v.parse() {
                self.acs.max_concurrent_cwmp_sessions = n;
            }
        }
        if let Some(v) = g("ACS_MAX_SUMMONS") {
            if let Ok(n) = v.parse() {
                self.acs.max_concurrent_summons = n;
            }
        }
        if let Some(v) = g("ACS_DISCOVERY") {
            self.acs.discovery = v == "1" || v.eq_ignore_ascii_case("true");
        }
        // ConnectionRequest: kredensial ACS -> ONU untuk summon. Beda dari
        // CPE auth (ONU -> ACS). Per-device menang; ini fallback global.
        if let Some(v) = g("ACS_CONNECTION_REQUEST_USERNAME") {
            self.acs.connection_request_username = v;
        }
        if let Some(v) = g("ACS_CONNECTION_REQUEST_PASSWORD") {
            self.acs.connection_request_password = v;
        }
        if let Some(v) = g("ACS_SYNC_CONNECTION_REQUEST") {
            self.acs.sync_connection_request = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = g("ACS_SUMMON_AUTH") {
            self.acs.summon_auth = v.to_ascii_lowercase();
        }
        if let Some(v) = g("ACS_WEBHOOK_URL") {
            self.webhook.url = v;
        }
        if let Some(v) = g("ACS_GENIEACS_URL") {
            self.import.genieacs_nbi_url = v;
        }
        if let Some(v) = g("ACS_APP_NAME") {
            self.branding.app_name = v;
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.acs.periodic_inform_interval < 10 {
            return Err("periodic_inform_interval minimal 10 detik".into());
        }
        if self.acs.max_concurrent_cwmp_sessions == 0 {
            return Err("max_concurrent_cwmp_sessions minimal 1".into());
        }
        if self.acs.max_concurrent_summons == 0 {
            return Err("max_concurrent_summons minimal 1".into());
        }
        if self.acs.periodic_jitter_percent > 50 {
            return Err("periodic_jitter_percent maksimal 50".into());
        }
        if !["auto", "none", "basic", "digest"].contains(&self.acs.summon_auth.as_str()) {
            return Err("summon_auth harus auto|none|basic|digest".into());
        }
        Ok(())
    }
    pub fn example_toml() -> &'static str {
        include_str!("../config.example.toml")
    }
    pub fn db_path(&self) -> PathBuf {
        PathBuf::from(&self.server.db_path)
    }
}

#[cfg(unix)]
fn check_perms(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(m) = std::fs::metadata(p) {
        let mode = m.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            eprintln!("[satset-acs] PERINGATAN: {} permission {:o} terlalu longgar; config bisa berisi secret, jalankan: chmod 600 {}",
                p.display(), mode, p.display());
        }
    }
}
#[cfg(not(unix))]
fn check_perms(_p: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_parse_and_defaults() {
        let c: Config =
            toml::from_str("[server]\nadmin_port=5001\n[acs]\ndiscovery=true\n").unwrap();
        assert_eq!(c.server.admin_port, 5001);
        assert_eq!(c.server.cwmp_port, 7547);
        assert!(c.acs.discovery);
        assert_eq!(c.acs.periodic_inform_interval, 300);
        assert_eq!(c.acs.standard_refresh_interval_secs, 21600);
        assert_eq!(c.acs.max_concurrent_cwmp_sessions, 64);
        assert!(Config::default().validate().is_ok());
    }
    #[test]
    fn env_connection_request() {
        std::env::set_var("ACS_CONNECTION_REQUEST_USERNAME", "cr-user");
        std::env::set_var("ACS_CONNECTION_REQUEST_PASSWORD", "cr-pass");
        std::env::set_var("ACS_SYNC_CONNECTION_REQUEST", "true");
        std::env::set_var("ACS_SUMMON_AUTH", "DIGEST");
        let mut c = Config::default();
        c.apply_env();
        std::env::remove_var("ACS_CONNECTION_REQUEST_USERNAME");
        std::env::remove_var("ACS_CONNECTION_REQUEST_PASSWORD");
        std::env::remove_var("ACS_SYNC_CONNECTION_REQUEST");
        std::env::remove_var("ACS_SUMMON_AUTH");
        assert_eq!(c.acs.connection_request_username, "cr-user");
        assert_eq!(c.acs.connection_request_password, "cr-pass");
        assert!(c.acs.sync_connection_request);
        assert_eq!(c.acs.summon_auth, "digest");
        assert!(c.validate().is_ok());
    }
    #[test]
    fn example_toml_valid() {
        let c: Config =
            toml::from_str(Config::example_toml()).expect("config.example.toml harus valid");
        assert!(c.validate().is_ok());
    }
}
