//! API perangkat: daftar/detail, task, summon, refresh, edit parameter, dan blacklist.

use super::auth::{err, guard};
use crate::cwmp;
use crate::db::{self};
use crate::nbi;
use crate::registry::{self};
use crate::{integrations, AppState};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) async fn list_devices(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    // Pagination + filter server-side: 2.000 device tidak dikirim semua ke browser.
    let limit: i64 = q
        .get("limit")
        .and_then(|v| v.parse().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    let offset: i64 = q
        .get("offset")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
        .max(0);
    let mut where_sql = String::from(" WHERE 1=1");
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = vec![];
    if let Some(search) = q.get("search").filter(|v| !v.is_empty()) {
        where_sql += " AND (lower(id) LIKE ? OR lower(COALESCE(serial,'')) LIKE ? OR lower(COALESCE(model,'')) LIKE ? OR lower(COALESCE(wan_ip,'')) LIKE ? OR lower(COALESCE(ssid,'')) LIKE ? OR lower(COALESCE(pppoe_username,'')) LIKE ?)";
        let pat = format!("%{}%", search.to_lowercase());
        for _ in 0..6 {
            args.push(Box::new(pat.clone()));
        }
    }
    match q.get("filter").map(|s| s.as_str()) {
        // Status tiga tingkat turunan last_inform + interval aktual.
        Some("active") => where_sql += &format!(" AND ({})='active'", db::STATUS_SQL),
        Some("stale") => where_sql += &format!(" AND ({})='stale'", db::STATUS_SQL),
        Some("offline") => where_sql += &format!(" AND ({})='offline'", db::STATUS_SQL),
        // Legacy: kolom online lama (webhook/kompatibilitas).
        Some("online") => where_sql += " AND online=1",
        Some("critical") => {
            where_sql += " AND rx_dbm IS NOT NULL AND rx_dbm<=?";
            args.push(Box::new(st.setting_f64("rx_critical_dbm", -27.0)));
        }
        _ => {}
    }
    if let Some(v) = q.get("vendor").filter(|v| !v.is_empty() && *v != "all") {
        where_sql += " AND vendor_id=?";
        args.push(Box::new(v.clone()));
    }
    // Filter OLT asal: device mewarisi OLT dari ODP-nya (TR-069 tidak
    // memberi tahu OLT; operator mengisinya sekali per ODP).
    if let Some(v) = q.get("olt").filter(|v| !v.is_empty() && *v != "all") {
        if v == "__none" {
            where_sql += " AND odp_id IS NULL";
        } else {
            where_sql += " AND EXISTS (SELECT 1 FROM odp o WHERE o.id=devices.odp_id AND lower(COALESCE(o.olt,''))=lower(?))";
            args.push(Box::new(v.clone()));
        }
    }
    match q.get("rx").map(|s| s.as_str()) {
        Some("optimal") => {
            where_sql += " AND rx_dbm IS NOT NULL AND rx_dbm>?";
            args.push(Box::new(st.setting_f64("rx_optimal_dbm", -20.0)));
        }
        Some("good") => {
            where_sql += " AND rx_dbm IS NOT NULL AND rx_dbm>? AND rx_dbm<=?";
            args.push(Box::new(st.setting_f64("rx_critical_dbm", -27.0)));
            args.push(Box::new(st.setting_f64("rx_optimal_dbm", -20.0)));
        }
        Some("critical") => {
            where_sql += " AND rx_dbm IS NOT NULL AND rx_dbm<=?";
            args.push(Box::new(st.setting_f64("rx_critical_dbm", -27.0)));
        }
        Some("none") => where_sql += " AND rx_dbm IS NULL",
        _ => {}
    }
    let c = st.db.lock();
    let total_all: i64 = c
        .query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))
        .unwrap_or(0);
    let total: i64 = c
        .query_row(
            &format!("SELECT COUNT(*) FROM devices{}", where_sql),
            rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())),
            |r| r.get(0),
        )
        .unwrap_or(0);
    let mut all_args: Vec<Box<dyn rusqlite::types::ToSql>> = args;
    all_args.push(Box::new(limit));
    all_args.push(Box::new(offset));
    let arg_refs: Vec<&dyn rusqlite::types::ToSql> =
        all_args.iter().map(|arg| arg.as_ref()).collect();
    let items: Vec<Value> = db::collect_rows(
        &c,
        &format!(
            "SELECT {}, (SELECT name FROM odp WHERE id=devices.odp_id) AS odp_name, \
             (SELECT olt FROM odp WHERE id=devices.odp_id) AS odp_olt, \
             (SELECT pon_port FROM odp WHERE id=devices.odp_id) AS odp_pon_port \
             FROM devices{} ORDER BY last_inform DESC LIMIT ? OFFSET ?",
            db::DEVICE_COLS,
            where_sql
        ),
        &arg_refs,
        db::row_device,
    );
    Json(
        json!({"items": items, "total": total, "total_all": total_all,
        "limit": limit, "offset": offset}),
    )
    .into_response()
}
pub(super) async fn device_detail(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let Some(mut dev) = db::get_device(&st.db, &id) else {
        return err(StatusCode::NOT_FOUND, "device tidak ditemukan");
    };
    let vendor = dev["vendor_id"]
        .as_str()
        .unwrap_or("generic-tr098")
        .to_string();
    let defs = st.effective_parameters(&vendor);
    let params_map: HashMap<String, String> = db::device_params(&st.db, &id)
        .into_iter()
        .map(|(p, v, _, _)| (p, v))
        .collect();
    // Nilai per logical key untuk tab UI (termasuk yang bisa diedit inline)
    let mut logical = Vec::new();
    for def in defs.iter().filter(|d| d.enabled) {
        for inst in &def.instances {
            let mut paths = vec![def.path_template.replace("{i}", &inst.to_string())];
            for a in &def.alternatives {
                paths.push(a.replace("{i}", &inst.to_string()));
            }
            let found = paths
                .iter()
                .find_map(|p| params_map.get(p).map(|v| (p.clone(), v.clone())));
            let (path, value) = match found {
                Some((p, v)) => (p, v),
                None => (paths[0].clone(), String::new()),
            };
            let normalized = registry::apply_transform(&def.transform, &value).and_then(|v| {
                if def.key.contains("power") {
                    registry::sanitize_dbm(v)
                } else {
                    Some(v)
                }
            });
            logical.push(json!({
                "key": def.key, "instance": inst, "label": def.label, "group": def.group, "tier": def.tier,
                "path": path, "value": value, "normalized": normalized, "unit": def.unit,
                "writable": def.writable, "datatype": def.datatype, "transform": def.transform,
            }));
        }
    }
    dev["logical"] = json!(logical);
    dev["vendor"] = json!(registry::get_vendor(&st.db, &vendor));
    Json(dev).into_response()
}
pub(super) async fn update_device(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let c = st.db.lock();
    if let Some(notes) = body["notes"].as_str() {
        let _ = c.execute(
            "UPDATE devices SET notes=?2 WHERE id=?1",
            params![id, notes],
        );
    }
    if let Some(tags) = body["tags"].as_array() {
        let _ = c.execute(
            "UPDATE devices SET tags=?2 WHERE id=?1",
            params![id, json!(tags).to_string()],
        );
    }
    if let Some(vendor) = body["vendor_id"].as_str() {
        let _ = c.execute(
            "UPDATE devices SET vendor_id=?2 WHERE id=?1",
            params![id, vendor],
        );
    }
    drop(c);
    st.db.audit(&user, "device_update", &id);
    Json(json!({"ok": true})).into_response()
}
pub(super) async fn delete_device(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let c = st.db.lock();
    for table in [
        "params",
        "tasks",
        "faults",
        "blacklist",
        "learned",
        "applied",
    ] {
        let _ = c.execute(
            &format!("DELETE FROM {table} WHERE device_id=?1"),
            params![id],
        );
    }
    let _ = c.execute("DELETE FROM devices WHERE id=?1", params![id]);
    drop(c);
    st.db.audit(&user, "device_delete", &id);
    Json(json!({"ok": true})).into_response()
}
pub(super) async fn device_params(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let out: Vec<Value> = db::device_params(&st.db, &id)
        .into_iter()
        .map(|(p, v, t, u)| json!({"path": p, "value": v, "type": t, "updated_at": u}))
        .collect();
    Json(out).into_response()
}
pub(super) async fn device_tasks(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    Json(nbi::tasks_json(&st, Some(&id))).into_response()
}
pub(super) async fn device_create_task(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let name = body["name"].as_str().unwrap_or("");
    match nbi::task_payload(&st, name, &body) {
        Ok(payload) => {
            let tid = st.db.enqueue_task(&id, name, &payload, 10, "admin");
            st.db
                .audit(&user, "task_create", &format!("{name} -> {id}"));
            let summon = if body["summon"].as_bool() != Some(false) {
                integrations::summon(&st, &id)
                    .await
                    .unwrap_or_else(|e| format!("summon gagal: {e}"))
            } else {
                String::new()
            };
            Json(json!({"task_id": tid, "summon": summon})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
pub(super) async fn device_summon(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match integrations::summon(&st, &id).await {
        Ok(m) => {
            st.invalidate_registry();
            st.db.audit(&user, "summon", &id);
            Json(json!({"ok": true, "message": m})).into_response()
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, e),
    }
}
pub(super) async fn device_refresh(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    // Default standard; ?mode=detail = refresh lengkap (hosts+password), ?mode=core = ringan.
    let mode = q.get("mode").map(|s| s.as_str()).unwrap_or("standard");
    if !["core", "standard", "detail"].contains(&mode) {
        return err(StatusCode::BAD_REQUEST, "mode harus core|standard|detail");
    }
    let source = if mode == "detail" {
        "detail-refresh"
    } else {
        "manual-refresh"
    };
    let n = cwmp::queue_refresh_mode(&st, &id, mode, source);
    let summon = integrations::summon(&st, &id)
        .await
        .unwrap_or_else(|e| format!("summon gagal: {e}"));
    st.db.audit(
        &user,
        "refresh",
        &format!("{id} mode={mode} ({n} parameter)"),
    );
    Json(json!({"queued_params": n, "mode": mode, "summon": summon})).into_response()
}
pub(super) async fn device_set(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let values = body["values"].clone();
    if values.as_array().map(|a| a.is_empty()).unwrap_or(true) {
        return err(StatusCode::BAD_REQUEST, "values kosong");
    }
    // Validasi sederhana dari registry bila key dikenal
    if let Some(dev) = db::get_device(&st.db, &id) {
        let defs = st.effective_parameters(dev["vendor_id"].as_str().unwrap_or(""));
        if let Some(arr) = values.as_array() {
            for v in arr {
                if let (Some(path), Some(val)) = (v[0].as_str(), v[1].as_str()) {
                    if let Some(def) = defs.iter().find(|d| {
                        d.path_template.replace("{i}", "1") == path
                            || d.alternatives.iter().any(|a| a.replace("{i}", "1") == path)
                    }) {
                        if let Some(min) = def.validation["min_length"].as_u64() {
                            if (val.len() as u64) < min {
                                return err(
                                    StatusCode::BAD_REQUEST,
                                    format!("{} minimal {min} karakter", def.label),
                                );
                            }
                        }
                        if let Some(max) = def.validation["max_length"].as_u64() {
                            if (val.len() as u64) > max {
                                return err(
                                    StatusCode::BAD_REQUEST,
                                    format!("{} maksimal {max} karakter", def.label),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    let tid = st.db.enqueue_task(
        &id,
        "setParameterValues",
        &json!({"kind":"set","values":values}),
        10,
        "admin",
    );
    let summon = integrations::summon(&st, &id)
        .await
        .unwrap_or_else(|e| format!("summon gagal: {e}"));
    st.db
        .audit(&user, "set_parameter", &format!("{id}: {}", body["values"]));
    Json(json!({"task_id": tid, "summon": summon})).into_response()
}
pub(super) async fn simple_task(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    kind: &str,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let name = if kind == "reboot" {
        "reboot"
    } else {
        "factoryReset"
    };
    let tid = st
        .db
        .enqueue_task(&id, name, &json!({"kind": kind}), 10, "admin");
    let summon = integrations::summon(&st, &id)
        .await
        .unwrap_or_else(|e| format!("summon gagal: {e}"));
    st.db.audit(&user, name, &id);
    Json(json!({"task_id": tid, "summon": summon})).into_response()
}
pub(super) async fn device_download(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let mut b = body.clone();
    if b["name"].is_null() {
        b["name"] = json!("download");
    }
    match nbi::task_payload(&st, "download", &b) {
        Ok(payload) => {
            let tid = st.db.enqueue_task(&id, "download", &payload, 10, "admin");
            let summon = integrations::summon(&st, &id)
                .await
                .unwrap_or_else(|e| format!("summon gagal: {e}"));
            st.db.audit(
                &user,
                "download_firmware",
                &format!("{id}: {}", body["fileName"]),
            );
            Json(json!({"task_id": tid, "summon": summon})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
/// Uji satu path ke device: antre GetParameterValues + summon.
pub(super) async fn test_path(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let path = body["path"].as_str().unwrap_or("").trim().to_string();
    if path.is_empty() {
        return err(StatusCode::BAD_REQUEST, "path wajib");
    }
    let key = body["key"].as_str().unwrap_or("custom").to_string();
    let tid = st.db.enqueue_task(&id, "getParameterValues",
        &json!({"kind":"get","items":[{"logical":format!("test:{path}"),"key":key,"path":path,"alternatives":[],"transform":"none"}]}),
        10, "test-path");
    let summon = integrations::summon(&st, &id)
        .await
        .unwrap_or_else(|e| format!("summon gagal: {e}"));
    st.db.audit(&user, "test_path", &format!("{id}: {path}"));
    Json(json!({"task_id": tid, "summon": summon,
        "hint": "cek hasil di tab Tasks / All Params; path yang fault masuk blacklist device"}))
    .into_response()
}
pub(super) async fn device_blacklist(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let c = st.db.lock();
    let rows = db::collect_rows(
        &c,
        "SELECT path,reason,created_at FROM blacklist WHERE device_id=?1 ORDER BY path",
        &[&id],
        |r| {
            Ok(json!({
                "path": r.get::<_, String>(0)?, "reason": r.get::<_, String>(1)?,
                "created_at": r.get::<_, i64>(2)?,
            }))
        },
    );
    Json(rows).into_response()
}
pub(super) async fn clear_blacklist(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let c = st.db.lock();
    let n = c
        .execute("DELETE FROM blacklist WHERE device_id=?1", params![id])
        .unwrap_or(0);
    drop(c);
    st.db
        .audit(&user, "blacklist_clear", &format!("{id} ({n} path)"));
    Json(json!({"cleared": n})).into_response()
}

// ---------- Vendor registry ----------
