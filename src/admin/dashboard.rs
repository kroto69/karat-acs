//! Statistik dashboard, pengaturan runtime, dan penerapan interval periodic massal.

use super::auth::{err, guard};
use crate::cwmp;
use crate::db::{self};
use crate::{integrations, AppState};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) async fn stats(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let threshold = st.setting_f64("rx_critical_dbm", -27.0);
    let optimal = st.setting_f64("rx_optimal_dbm", -20.0);
    let good = st.setting_f64("rx_good_dbm", -25.0);
    let c = st.db.lock();
    let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let total = count("SELECT COUNT(*) FROM devices");
    let online = count("SELECT COUNT(*) FROM devices WHERE online=1");
    let active = count(&format!(
        "SELECT COUNT(*) FROM devices WHERE ({})='active'",
        db::STATUS_SQL
    ));
    let stale = count(&format!(
        "SELECT COUNT(*) FROM devices WHERE ({})='stale'",
        db::STATUS_SQL
    ));
    let offline_status = count(&format!(
        "SELECT COUNT(*) FROM devices WHERE ({})='offline'",
        db::STATUS_SQL
    ));
    let critical: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM devices WHERE rx_dbm IS NOT NULL AND rx_dbm<=?1",
            params![threshold],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let pending = count("SELECT COUNT(*) FROM tasks WHERE status IN ('pending','sent')");
    let faults = count("SELECT COUNT(*) FROM faults");
    let vendors = count("SELECT COUNT(*) FROM vendors WHERE enabled=1");
    // Agregat SQL untuk dashboard: 2.000 device tidak dimuat semua ke browser.
    let bucket = |lo: Option<f64>, hi: Option<f64>| -> i64 {
        match (lo, hi) {
            (None, Some(h)) => c.query_row("SELECT COUNT(*) FROM devices WHERE rx_dbm IS NOT NULL AND rx_dbm>?1",
                params![h], |r| r.get(0)).unwrap_or(0),
            (Some(l), Some(h)) => c.query_row("SELECT COUNT(*) FROM devices WHERE rx_dbm IS NOT NULL AND rx_dbm>?1 AND rx_dbm<=?2",
                params![l, h], |r| r.get(0)).unwrap_or(0),
            (Some(l), None) => c.query_row("SELECT COUNT(*) FROM devices WHERE rx_dbm IS NOT NULL AND rx_dbm<=?1",
                params![l], |r| r.get(0)).unwrap_or(0),
            _ => 0,
        }
    };
    let rx_buckets = json!([
        {"label": "> -15", "n": bucket(None, Some(-15.0))},
        {"label": "-15..-20", "n": bucket(Some(optimal), Some(-15.0))},
        {"label": "-20..-25", "n": bucket(Some(good), Some(optimal))},
        {"label": "-25..-27", "n": bucket(Some(threshold), Some(good))},
        {"label": "\u{2264} -27", "n": critical},
    ]);
    let no_rx = count("SELECT COUNT(*) FROM devices WHERE rx_dbm IS NULL");
    let by_vendor: Vec<Value> = db::collect_rows(
        &c,
        "SELECT COALESCE(vendor_id,'generic'),COUNT(*) FROM devices GROUP BY vendor_id ORDER BY COUNT(*) DESC",
        &[],
        |r| Ok(json!({"vendor": r.get::<_, String>(0)?, "n": r.get::<_, i64>(1)?})),
    );
    let attention: Vec<Value> = db::collect_rows(
        &c,
        &format!(
            "SELECT {} FROM devices WHERE online=0 OR (rx_dbm IS NOT NULL AND rx_dbm<=?1)
             ORDER BY COALESCE(rx_dbm,99) ASC LIMIT 10",
            db::DEVICE_COLS
        ),
        &[&threshold],
        db::row_device,
    );
    drop(c);
    // Estimasi beban jujur: sesi periodic core = 3 request CWMP
    // (Inform, kosong->RPC Get, respons->204). Rumus sama ditampilkan di UI.
    let interval = st.setting_i64("periodic_inform_interval", 300).max(1) as f64;
    let inform_per_sec = total as f64 / interval;
    Json(
        json!({"total": total, "online": online, "offline": total - online,
        "active": active, "stale": stale, "offline_status": offline_status,
        "rx_critical": critical, "pending_tasks": pending, "faults": faults, "vendors": vendors,
        "rx_threshold": threshold, "rx_buckets": rx_buckets, "no_rx": no_rx,
        "by_vendor": by_vendor, "attention": attention,
        "load": {"devices": total, "periodic_inform_interval": interval,
            "inform_per_sec": (inform_per_sec * 100.0).round() / 100.0,
            "cwmp_req_per_sec": (inform_per_sec * 3.0 * 100.0).round() / 100.0,
            "cwmp_in_use": st.cwmp_limiter.in_use(),
            "summon_in_use": st.summon_limiter.in_use()}}),
    )
    .into_response()
}
pub(super) async fn get_settings(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    Json(st.settings()).into_response()
}
pub(super) async fn put_settings(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    // Semua tuning skala bisa diatur dari menu Pengaturan, berlaku tanpa restart
    // (hanya port/bind/db path yang butuh restart, dan itu tidak ada di sini).
    let allowed = [
        "app_name",
        "accent_color",
        "logo_path",
        "periodic_inform_interval",
        "periodic_jitter_percent",
        "standard_refresh_interval_secs",
        "max_concurrent_cwmp_sessions",
        "cwmp_queue_timeout_secs",
        "max_concurrent_summons",
        "session_timeout_secs",
        "fault_retention",
        "rx_critical_dbm",
        "rx_optimal_dbm",
        "rx_good_dbm",
        "refresh_modules",
        "auto_refresh",
        "discovery",
        "task_retention_per_device",
        "webhook_url",
        "webhook_events",
        "genieacs_nbi_url",
    ];
    // Validasi rentang (UI juga memvalidasi; API adalah penjaga terakhir)
    let ranges: &[(&str, f64, f64)] = &[
        ("periodic_inform_interval", 30.0, 86400.0),
        ("periodic_jitter_percent", 0.0, 50.0),
        ("standard_refresh_interval_secs", 300.0, 604800.0),
        ("max_concurrent_cwmp_sessions", 1.0, 1024.0),
        ("cwmp_queue_timeout_secs", 1.0, 300.0),
        ("max_concurrent_summons", 1.0, 1024.0),
        ("session_timeout_secs", 10.0, 600.0),
        ("task_retention_per_device", 10.0, 100000.0),
        ("fault_retention", 10.0, 1000000.0),
        ("rx_optimal_dbm", -40.0, 0.0),
        ("rx_good_dbm", -40.0, 0.0),
        ("rx_critical_dbm", -40.0, 0.0),
    ];
    for (k, lo, hi) in ranges {
        if let Some(v) = body.get(k) {
            match v.as_f64() {
                Some(n) if n >= *lo && n <= *hi => {}
                _ => {
                    return err(
                        StatusCode::BAD_REQUEST,
                        format!("{k} harus angka {lo}..{hi}"),
                    )
                }
            }
        }
    }
    let before = st.settings();
    let mut over: Value = st
        .db
        .setting("ui_settings")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(json!({}));
    if let (Some(dst), Some(src)) = (over.as_object_mut(), body.as_object()) {
        for k in allowed {
            if let Some(v) = src.get(k) {
                dst.insert(k.into(), v.clone());
            }
        }
    }
    st.db.set_setting("ui_settings", &over.to_string());
    st.invalidate_settings();
    let after = st.settings();
    // Audit per key yang berubah: nilai lama -> baru (tanpa secret; settings tidak memuat secret)
    let mut changes = vec![];
    for k in allowed {
        if before.get(k) != after.get(k) {
            changes.push(format!(
                "{k}: {} -> {}",
                before.get(k).map(|v| v.to_string()).unwrap_or_default(),
                after.get(k).map(|v| v.to_string()).unwrap_or_default()
            ));
        }
    }
    if !changes.is_empty() {
        st.db.audit(&user, "settings_update", &changes.join("; "));
    }
    let mut out = after;
    // Peringatan keras: interval <60 dtk pada armada besar = beban tidak perlu
    let total: i64 = {
        let c = st.db.lock();
        c.query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))
            .unwrap_or(0)
    };
    let interval = out["periodic_inform_interval"].as_i64().unwrap_or(300);
    if interval < 60 && total > 500 {
        out["_warning"] = json!(format!(
            "Periodic {interval} detik untuk {total} device = {:.1} Inform/detik. Sangat berat; preset Menengah memakai 300 detik.",
            total as f64 / interval as f64));
    }
    Json(out).into_response()
}

/// Terapkan PeriodicInformInterval (+jitter per device) ke SEMUA device.
/// Eksplisit dari tombol Pengaturan (tidak otomatis saat settings disimpan):
/// antre task set + summon dibatasi semaphore; progres terlihat dari antrean task.
pub(super) async fn apply_periodic(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let base = st.setting_i64("periodic_inform_interval", 300);
    let jitter = st.setting_i64("periodic_jitter_percent", 20);
    let devices: Vec<(String, String)> = {
        let c = st.db.lock();
        db::collect_rows(
            &c,
            "SELECT id,COALESCE(data_model,'tr098') FROM devices",
            &[],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
    };
    let total = devices.len();
    for (id, data_model) in &devices {
        let root = if data_model == "tr181" {
            "Device.ManagementServer."
        } else {
            "InternetGatewayDevice.ManagementServer."
        };
        let secs = cwmp::jittered_interval(base, jitter, id);
        let payload = json!({"kind":"set","values":[
            [format!("{root}PeriodicInformEnable"), "1", "xsd:boolean"],
            [format!("{root}PeriodicInformInterval"), secs.to_string(), "xsd:unsignedInt"],
        ]});
        st.db
            .enqueue_task(id, "setParameterValues", &payload, 2, "apply-periodic");
    }
    st.db.audit(
        &user,
        "apply_periodic",
        &format!("{total} device, interval dasar {base}s jitter \u{00b1}{jitter}%"),
    );
    // Summon di latar belakang; semaphore summon membatasi konkurennya.
    let st2 = st.clone();
    tokio::spawn(async move {
        let mut set = tokio::task::JoinSet::new();
        for (id, _) in devices {
            let st3 = st2.clone();
            set.spawn(async move {
                let _ = integrations::summon(&st3, &id).await;
            });
            if set.len() >= 64 {
                let _ = set.join_next().await;
            }
        }
        while set.join_next().await.is_some() {}
    });
    Json(json!({"queued": total, "interval": base, "jitter_percent": jitter})).into_response()
}
