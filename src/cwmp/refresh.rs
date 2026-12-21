//! Pembangunan refresh whitelist bertingkat dan penyimpanan parameter hasil RPC.
//!
//! Tier `core` ditarik tiap Periodic Inform, `standard` saat boot/berkala/manual,
//! dan `detail` hanya atas permintaan eksplisit. Blacklist 9005 dan learned path
//! membuat batch berikutnya tidak mengulang path yang sudah terbukti fault.

use crate::db::{self, now};
use crate::registry;
use crate::{integrations, AppState};
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::Arc;

pub fn build_refresh_items(st: &Arc<AppState>, device_id: &str, mode: &str) -> Vec<Value> {
    let dev = match db::get_device(&st.db, device_id) {
        Some(d) => d,
        None => return vec![],
    };
    let vendor = dev["vendor_id"].as_str().unwrap_or("generic-tr098");
    let modules: Vec<String> = st
        .settings()
        .get("refresh_modules")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let (blacklist, learned): (Vec<String>, std::collections::HashMap<String, String>) = {
        let c = st.db.lock();
        let bl: Vec<String> = db::collect_rows(
            &c,
            "SELECT path FROM blacklist WHERE device_id=?1",
            &[&device_id],
            |row| row.get(0),
        );
        let lr: std::collections::HashMap<String, String> = db::collect_rows(
            &c,
            "SELECT logical,path FROM learned WHERE device_id=?1",
            &[&device_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .into_iter()
        .collect();
        (bl, lr)
    };
    let mut items = Vec::new();
    for def in st.effective_parameters(vendor) {
        if !def.enabled {
            continue;
        } // tombstone / disabled tidak diminta lagi
        if !registry::tier_included(&def.tier, mode) {
            continue;
        }
        if !modules.is_empty() && !modules.contains(&def.group) {
            continue;
        }
        for inst in &def.instances {
            let logical = format!("{}#{}", def.key, inst);
            let expand = |t: &str| t.replace("{i}", &inst.to_string());
            let mut candidates: Vec<String> = Vec::new();
            if let Some(learned_path) = learned.get(&logical) {
                candidates.push(learned_path.clone());
            }
            candidates.push(expand(&def.path_template));
            for alt in &def.alternatives {
                candidates.push(expand(alt));
            }
            candidates.dedup();
            candidates.retain(|p| !blacklist.contains(p));
            if candidates.is_empty() {
                continue;
            }
            let path = candidates.remove(0);
            items.push(json!({
                "logical": logical, "key": def.key, "path": path, "tier": def.tier,
                "primary": expand(&def.path_template),
                "alternatives": candidates, "transform": def.transform,
            }));
        }
    }
    items
}

/// Refresh manual dari dashboard/NBI = tier standard (core+standard).
pub fn queue_refresh(st: &Arc<AppState>, device_id: &str) -> usize {
    queue_refresh_mode(st, device_id, "standard", "manual-refresh")
}
pub fn queue_refresh_mode(st: &Arc<AppState>, device_id: &str, mode: &str, source: &str) -> usize {
    // Buang refresh lama yang belum jalan supaya batch selalu pakai registry+tier terbaru
    {
        let c = st.db.lock();
        // Auto-refresh hanya menimpa auto-refresh lama; antrean manual/detail
        // dari dashboard tidak boleh hilang ditimpa Periodic core.
        if source == "auto-refresh" {
            let _ = c.execute(
                "DELETE FROM tasks WHERE device_id=?1 AND status='pending'
                AND source='auto-refresh'",
                params![device_id],
            );
        } else {
            let _ = c.execute(
                "DELETE FROM tasks WHERE device_id=?1 AND status='pending'
                AND source IN ('auto-refresh','manual-refresh','detail-refresh')",
                params![device_id],
            );
        }
        if mode != "core" {
            let _ = c.execute(
                "UPDATE devices SET last_full_refresh=?2 WHERE id=?1",
                params![device_id, now()],
            );
        }
    }
    let items = build_refresh_items(st, device_id, mode);
    let mut queued = 0;
    // Chunk 40: core F670L (7 path) dan standard (36 path) cukup 1 RPC;
    // detail (65 path) menjadi 2 RPC.
    for chunk in items.chunks(40) {
        st.db.enqueue_task(
            device_id,
            "getParameterValues",
            &json!({"kind":"get","mode":mode,"items":chunk}),
            1,
            source,
        );
        queued += chunk.len();
    }
    queued
}
/// Interval periodic per device dengan jitter deterministik ±percent%.
/// Deterministik dari device_id: stabil antar restart, tersebar antar device.
pub fn jittered_interval(base_secs: i64, jitter_percent: i64, device_id: &str) -> i64 {
    if jitter_percent <= 0 || base_secs <= 0 {
        return base_secs.max(10);
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for b in device_id.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let span = (jitter_percent.min(50) * 2 + 1) as u64; // mis. 20% -> 41 nilai -20..=+20
    let offset_pct = (h % span) as i64 - jitter_percent.min(50);
    (base_secs * (100 + offset_pct) / 100).max(10)
}

pub(super) fn store_params(
    st: &Arc<AppState>,
    device_id: &str,
    params_list: &[(String, String, String)],
    items: Option<&Vec<Value>>,
) {
    {
        // Satu transaksi batch per respons RPC: penting saat 2.000 ONU Inform bersamaan.
        let mut guard = st.db.lock();
        let tx = guard.transaction();
        if let Ok(tx) = tx {
            {
                // WHERE value berubah: Periodic core yang nilainya sama tidak
                // menulis ulang halaman SQLite tiap 5 menit.
                if let Ok(mut stmt) = tx.prepare(
                    "INSERT INTO params(device_id,path,value,vtype,updated_at) VALUES(?1,?2,?3,?4,?5)
                     ON CONFLICT(device_id,path) DO UPDATE SET value=?3,vtype=?4,updated_at=?5
                     WHERE params.value<>excluded.value",
                ) {
                    for (path, value, vtype) in params_list {
                        let _ = stmt.execute(params![device_id, path, value, vtype, now()]);
                    }
                }
            }
            let _ = tx.commit();
        }
    }
    // Ringkasan device dari logical key (transform) atau suffix path
    let mut rx: Option<f64> = None;
    let mut tx: Option<f64> = None;
    if let Some(items) = items {
        for item in items {
            let path = item["path"].as_str().unwrap_or("");
            let key = item["key"].as_str().unwrap_or("");
            if let Some((_, value, _)) = params_list.iter().find(|(p, _, _)| p == path) {
                let tr = item["transform"].as_str().unwrap_or("none");
                if key == "rx_power" {
                    rx = registry::apply_transform(tr, value).and_then(registry::sanitize_dbm);
                }
                if key == "tx_power" {
                    tx = registry::apply_transform(tr, value).and_then(registry::sanitize_dbm);
                }
                // Learned hanya bila path yang jalan BUKAN kandidat pertama
                // (alternatif terbukti). Path utama tidak perlu diingat:
                // menghemat 1 baris learned per parameter per device.
                let primary = item["primary"].as_str().unwrap_or("");
                if path != primary {
                    let c = st.db.lock();
                    let _ = c.execute("INSERT INTO learned(device_id,logical,path) VALUES(?1,?2,?3)
                        ON CONFLICT(device_id,logical) DO UPDATE SET path=?3 WHERE learned.path<>excluded.path",
                        params![device_id, item["logical"].as_str().unwrap_or(""), path]);
                }
            }
        }
    }
    let c = st.db.lock();
    for (path, value, _) in params_list {
        if path.ends_with("DeviceInfo.UpTime") {
            if let Ok(n) = value.parse::<i64>() {
                let _ = c.execute(
                    "UPDATE devices SET uptime=?2 WHERE id=?1",
                    params![device_id, n],
                );
            }
        } else if path.ends_with("ExternalIPAddress") && !value.is_empty() && value != "0.0.0.0" {
            let _ = c.execute(
                "UPDATE devices SET wan_ip=?2 WHERE id=?1",
                params![device_id, value],
            );
        } else if path.contains("WANPPPConnection")
            && path.ends_with(".Username")
            && !value.is_empty()
        {
            let _ = c.execute(
                "UPDATE devices SET pppoe_username=?2 WHERE id=?1",
                params![device_id, value],
            );
        } else if (path.ends_with("WLANConfiguration.1.SSID") || path.ends_with("WiFi.SSID.1.SSID"))
            && !value.is_empty()
        {
            // SSID utama daftar perangkat = instance 1; SSID 2-5 tidak menimpa.
            let _ = c.execute(
                "UPDATE devices SET ssid=?2 WHERE id=?1",
                params![device_id, value],
            );
        } else if rx.is_none()
            && (path.ends_with("RXPower")
                || path.ends_with("RxPower")
                || path.ends_with("OpticalPower"))
        {
            rx = value.parse::<f64>().ok().and_then(registry::sanitize_dbm);
        } else if tx.is_none() && (path.ends_with("TXPower") || path.ends_with("TxPower")) {
            tx = value.parse::<f64>().ok().and_then(registry::sanitize_dbm);
        }
    }
    drop(c);
    if let Some(v) = rx {
        let prev = db::get_device(&st.db, device_id).and_then(|d| d["rx_dbm"].as_f64());
        let c = st.db.lock();
        let _ = c.execute(
            "UPDATE devices SET rx_dbm=?2 WHERE id=?1",
            params![device_id, v],
        );
        drop(c);
        let threshold = st.setting_f64("rx_critical_dbm", -27.0);
        if v <= threshold && prev.map(|p| p > threshold).unwrap_or(true) {
            integrations::webhook(
                st,
                "rx_kritis",
                json!({"device_id": device_id, "rx_dbm": v}),
            );
        }
    }
    if let Some(v) = tx {
        let c = st.db.lock();
        let _ = c.execute(
            "UPDATE devices SET tx_dbm=?2 WHERE id=?1",
            params![device_id, v],
        );
    }
}
