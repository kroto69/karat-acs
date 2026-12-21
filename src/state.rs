//! State bersama aplikasi: konfigurasi, database, sesi CWMP, cache settings,
//! dan snapshot registry vendor/parameter.
//!
//! Snapshot registry/settings di-cache di memori supaya Inform ribuan ONU tidak
//! query registry berulang; setiap mutasi dashboard wajib memanggil invalidate
//! yang sesuai agar perubahan hot-apply tetap konsisten.

use crate::config::Config;
use crate::db::Db;
use crate::limiter::DynamicLimiter;
use crate::{registry, util};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Session {
    pub device_id: String,
    pub task_id: Option<i64>,
    pub touched: i64,
}

pub struct RegistrySnapshot {
    pub vendors: Vec<registry::Vendor>,
    pub effective: HashMap<String, Vec<registry::ParamDef>>,
}

pub struct AppState {
    pub cfg: Config,
    pub db: Arc<Db>,
    pub http: reqwest::Client,
    pub sessions: Mutex<HashMap<String, Session>>,
    pub inflight_ip: Mutex<HashMap<String, (String, i64)>>, // ip -> (device, task)
    pub login_fails: Mutex<HashMap<String, Vec<i64>>>,
    pub secret: String,
    pub cwmp_limiter: Arc<DynamicLimiter>,
    pub summon_limiter: Arc<DynamicLimiter>,
    pub(crate) registry_cache: Mutex<Option<Arc<RegistrySnapshot>>>,
    pub(crate) settings_cache: Mutex<Option<Value>>,
}
impl AppState {
    /// Settings efektif: config.toml sebagai dasar, override DB (halaman Settings) menang.
    pub fn settings(&self) -> Value {
        if let Some(s) = util::lock(&self.settings_cache).clone() {
            return s;
        }
        let mut s = json!({
            "app_name": self.cfg.branding.app_name,
            "accent_color": self.cfg.branding.accent_color,
            "logo_path": self.cfg.branding.logo_path,
            "periodic_inform_interval": self.cfg.acs.periodic_inform_interval,
            "periodic_jitter_percent": self.cfg.acs.periodic_jitter_percent,
            "standard_refresh_interval_secs": self.cfg.acs.standard_refresh_interval_secs,
            "max_concurrent_cwmp_sessions": self.cfg.acs.max_concurrent_cwmp_sessions,
            "cwmp_queue_timeout_secs": self.cfg.acs.cwmp_queue_timeout_secs,
            "max_concurrent_summons": self.cfg.acs.max_concurrent_summons,
            "session_timeout_secs": self.cfg.acs.session_timeout_secs,
            "fault_retention": self.cfg.acs.fault_retention,
            "rx_critical_dbm": self.cfg.acs.rx_critical_dbm,
            "rx_optimal_dbm": -20.0,
            "rx_good_dbm": -25.0,
            "ports": {"cwmp": self.cfg.server.cwmp_port, "nbi": self.cfg.server.nbi_port, "admin": self.cfg.server.admin_port},
            "nbi_api_key_configured": !self.cfg.auth.nbi_api_key.is_empty(),
            "sync_connection_request": self.cfg.acs.sync_connection_request,
            "connection_request_configured": !self.cfg.acs.connection_request_username.is_empty(),
            "session_ttl_hours": self.cfg.auth.session_ttl_hours,
            "refresh_modules": self.cfg.acs.refresh_modules,
            "auto_refresh": self.cfg.acs.auto_refresh,
            "discovery": self.cfg.acs.discovery,
            "task_retention_per_device": self.cfg.acs.task_retention_per_device,
            "webhook_url": self.cfg.webhook.url,
            "webhook_events": self.cfg.webhook.events,
            "genieacs_nbi_url": self.cfg.import.genieacs_nbi_url,
        });
        if let Some(raw) = self.db.setting("ui_settings") {
            if let Ok(over) = serde_json::from_str::<Value>(&raw) {
                if let (Some(dst), Some(src)) = (s.as_object_mut(), over.as_object()) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        *util::lock(&self.settings_cache) = Some(s.clone());
        s
    }
    pub fn invalidate_settings(&self) {
        *util::lock(&self.settings_cache) = None;
        self.cwmp_limiter.wake();
        self.summon_limiter.wake();
    }
    /// Snapshot registry efektif di memori: Inform 2.000 ONU tidak query registry per sesi.
    pub fn registry_snapshot(&self) -> Arc<RegistrySnapshot> {
        if let Some(s) = util::lock(&self.registry_cache).clone() {
            return s;
        }
        let vendors = registry::list_vendors(&self.db);
        let mut effective = HashMap::new();
        for v in &vendors {
            effective.insert(
                v.id.clone(),
                registry::effective_parameters(&self.db, &v.id),
            );
        }
        for g in ["generic-tr098", "generic-tr181"] {
            effective
                .entry(g.to_string())
                .or_insert_with(|| registry::effective_parameters(&self.db, g));
        }
        let snap = Arc::new(RegistrySnapshot { vendors, effective });
        *util::lock(&self.registry_cache) = Some(snap.clone());
        snap
    }
    pub fn invalidate_registry(&self) {
        *util::lock(&self.registry_cache) = None;
    }
    pub fn effective_parameters(&self, vendor_id: &str) -> Vec<registry::ParamDef> {
        let snap = self.registry_snapshot();
        snap.effective
            .get(vendor_id)
            .cloned()
            .unwrap_or_else(|| registry::effective_parameters(&self.db, vendor_id))
    }
    pub fn match_vendor(
        &self,
        oui: &str,
        manufacturer: &str,
        model: &str,
        data_model: &str,
    ) -> String {
        registry::match_vendor_in(
            &self.registry_snapshot().vendors,
            oui,
            manufacturer,
            model,
            data_model,
        )
    }
    pub fn setting_str(&self, key: &str) -> String {
        self.settings()
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    }
    pub fn setting_i64(&self, key: &str, default: i64) -> i64 {
        self.settings()
            .get(key)
            .and_then(|v| v.as_i64())
            .unwrap_or(default)
    }
    pub fn setting_f64(&self, key: &str, default: f64) -> f64 {
        self.settings()
            .get(key)
            .and_then(|v| v.as_f64())
            .unwrap_or(default)
    }
    pub fn setting_bool(&self, key: &str, default: bool) -> bool {
        self.settings()
            .get(key)
            .and_then(|v| v.as_bool())
            .unwrap_or(default)
    }
}
