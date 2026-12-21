//! API WAN multi-instance: daftar, probe, wizard create, edit, hapus, rollback.
//!
//! Semua eksekusi adalah operasi berurutan di `crate::wan`; handler di sini
//! hanya validasi, perlindungan WAN TR069, audit log, dan summon.

use super::auth::{err, guard};
use crate::db;
use crate::{integrations, wan, AppState};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::sync::Arc;

fn device_vendor(st: &Arc<AppState>, id: &str) -> Option<String> {
    db::get_device(&st.db, id).and_then(|d| d["vendor_id"].as_str().map(|s| s.to_string()))
}

async fn summon_note(st: &Arc<AppState>, id: &str) -> String {
    integrations::summon(st, id).await.unwrap_or_else(|e| {
        format!(
            "perangkat belum bisa dipanggil ({e}); operasi antre dan jalan saat Inform berikutnya"
        )
    })
}

pub(super) async fn wan_list(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let Some(vendor) = device_vendor(&st, &id) else {
        return err(StatusCode::NOT_FOUND, "perangkat tidak ditemukan");
    };
    Json(json!({
        "wans": wan::known_wans(&st, &id),
        "operations": wan::list_operations(&st, &id),
        "capabilities": wan::capabilities(&st, &vendor, Some(&id)),
    }))
    .into_response()
}

pub(super) async fn wan_probe(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    if device_vendor(&st, &id).is_none() {
        return err(StatusCode::NOT_FOUND, "perangkat tidak ditemukan");
    }
    let op_id = wan::start_probe(&st, &id);
    st.db.audit(&user, "wan_probe", &id);
    let summon = summon_note(&st, &id).await;
    Json(json!({"operation_id": op_id, "summon": summon})).into_response()
}

fn check_capabilities(
    st: &Arc<AppState>,
    vendor: &str,
    device_id: &str,
    spec: &wan::WanSpec,
) -> Result<(), String> {
    let caps = wan::capabilities(st, vendor, Some(device_id));
    let side = if spec.is_ppp() { "pppoe" } else { "ipoe" };
    let has = |k: &str| caps[k][side].as_bool().unwrap_or(false);
    let has_link_config = caps["leaves"][side]["link_config"]["object"].is_string();
    if spec.vlan.is_some()
        && !has(if spec.is_ppp() { "vlan" } else { "vlan_ipoe" })
        && !has_link_config
    {
        return Err("leaf VLAN untuk jenis WAN ini belum ada di registry vendor; tambahkan dulu di ACS → Vendor & Parameter".into());
    }
    if !spec.service_list.is_empty() && !has("service_list") {
        return Err("leaf service list belum ada di registry vendor ini".into());
    }
    if !spec.binding.is_empty() && !has("binding") && vendor != "huawei" {
        return Err("leaf binding belum ada di registry vendor ini".into());
    }
    if spec.priority.is_some() && !has("priority") {
        return Err("leaf prioritas 802.1p belum ada di registry vendor ini".into());
    }
    Ok(())
}

pub(super) async fn wan_create(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let Some(vendor) = device_vendor(&st, &id) else {
        return err(StatusCode::NOT_FOUND, "perangkat tidak ditemukan");
    };
    let spec = match wan::validate_spec(&body) {
        Ok(s) => s,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    if let Err(e) = check_capabilities(&st, &vendor, &id, &spec) {
        return err(StatusCode::BAD_REQUEST, e);
    }
    let op_id = wan::start_create(&st, &id, &spec);
    st.db.audit(
        &user,
        "wan_create",
        &format!(
            "{id} jenis={} vlan={:?} service={} target_wcd={:?}",
            spec.kind,
            spec.vlan,
            spec.service_list.join(","),
            spec.target_wcd
        ),
    );
    let summon = summon_note(&st, &id).await;
    Json(json!({"operation_id": op_id, "summon": summon})).into_response()
}

pub(super) async fn wan_edit(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let Some(vendor) = device_vendor(&st, &id) else {
        return err(StatusCode::NOT_FOUND, "perangkat tidak ditemukan");
    };
    let (wcd, conn) = (
        body["wcd"].as_i64().unwrap_or(0),
        body["conn"].as_i64().unwrap_or(0),
    );
    if wcd < 1 || conn < 1 {
        return err(StatusCode::BAD_REQUEST, "instance WAN tidak valid");
    }
    let spec = match wan::validate_spec(&body) {
        Ok(s) => s,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    if let Err(e) = check_capabilities(&st, &vendor, &id, &spec) {
        return err(StatusCode::BAD_REQUEST, e);
    }
    // Perlindungan TR069: jangan cabut service TR069 dari WAN yang membawanya
    // tanpa konfirmasi eksplisit — itu memutus akses ACS sendiri.
    let existing = wan::known_wans(&st, &id)
        .into_iter()
        .find(|w| w["wcd"].as_i64() == Some(wcd) && w["conn"].as_i64() == Some(conn));
    if let Some(w) = &existing {
        if w["carries_tr069"].as_bool() == Some(true)
            && !spec.service_list.iter().any(|s| s == "TR069")
            && body["confirm_tr069"].as_bool() != Some(true)
        {
            return err(
                StatusCode::CONFLICT,
                "WAN ini membawa TR069 (jalur ACS). Menghapus TR069 dari service list bisa memutus akses ACS. Kirim confirm_tr069=true bila memang disengaja.",
            );
        }
    }
    let op_id = wan::start_edit(&st, &id, &spec, wcd, conn);
    st.db.audit(
        &user,
        "wan_edit",
        &format!("{id} WCD.{wcd} conn.{conn} jenis={}", spec.kind),
    );
    let summon = summon_note(&st, &id).await;
    Json(json!({"operation_id": op_id, "summon": summon})).into_response()
}

pub(super) async fn wan_delete(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    if device_vendor(&st, &id).is_none() {
        return err(StatusCode::NOT_FOUND, "perangkat tidak ditemukan");
    }
    let (wcd, conn) = (
        body["wcd"].as_i64().unwrap_or(0),
        body["conn"].as_i64().unwrap_or(0),
    );
    let conn_object = body["conn_object"].as_str().unwrap_or("");
    if wcd < 1 || conn < 1 || !["WANPPPConnection", "WANIPConnection"].contains(&conn_object) {
        return err(StatusCode::BAD_REQUEST, "instance WAN tidak valid");
    }
    let existing = wan::known_wans(&st, &id)
        .into_iter()
        .find(|w| w["wcd"].as_i64() == Some(wcd) && w["conn"].as_i64() == Some(conn));
    if let Some(w) = &existing {
        if w["carries_tr069"].as_bool() == Some(true)
            && body["confirm_tr069"].as_bool() != Some(true)
        {
            return err(
                StatusCode::CONFLICT,
                "WAN ini membawa TR069 (jalur ACS). Menghapusnya bisa memutus akses ACS ke perangkat ini. Kirim confirm_tr069=true bila memang disengaja.",
            );
        }
    }
    let delete_wcd = body["delete_wcd"].as_bool() == Some(true);
    let object = if delete_wcd {
        format!("{}.{wcd}.", wan::WAN_ROOT)
    } else {
        format!("{}.{wcd}.{conn_object}.{conn}.", wan::WAN_ROOT)
    };
    let label = existing
        .as_ref()
        .and_then(|w| w["name"].as_str())
        .filter(|n| !n.is_empty())
        .map(|n| n.to_string())
        .unwrap_or_else(|| format!("WANConnectionDevice.{wcd}.{conn_object}.{conn}"));
    let op_id = wan::start_delete(&st, &id, &object, &label);
    st.db.audit(&user, "wan_delete", &format!("{id} {object}"));
    let summon = summon_note(&st, &id).await;
    Json(json!({"operation_id": op_id, "summon": summon})).into_response()
}

pub(super) async fn wan_rollback(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, op_id)): Path<(String, i64)>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let op = wan::list_operations(&st, &id)
        .into_iter()
        .find(|o| o["id"].as_i64() == Some(op_id));
    let Some(op) = op else {
        return err(StatusCode::NOT_FOUND, "operasi tidak ditemukan");
    };
    let object = op["object_path"].as_str().unwrap_or("").to_string();
    if object.is_empty() || op["status"].as_str() == Some("done") {
        return err(
            StatusCode::BAD_REQUEST,
            "operasi ini tidak punya WAN setengah jadi untuk dihapus",
        );
    }
    let new_op = wan::start_delete(&st, &id, &object, "WAN setengah jadi (rollback)");
    st.db
        .audit(&user, "wan_rollback", &format!("{id} op={op_id} {object}"));
    let summon = summon_note(&st, &id).await;
    Json(json!({"operation_id": new_op, "summon": summon})).into_response()
}
