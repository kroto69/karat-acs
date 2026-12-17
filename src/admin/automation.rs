//! Dokumen deklaratif dashboard: preset/provision/virtual parameter/bulk/custom action.

use super::auth::{err, guard};
use crate::cwmp;
use crate::db::{self};
use crate::nbi;
use crate::{crypto, integrations, AppState};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::Arc;

const COLLECTIONS: &[&str] = &[
    "presets",
    "provisions",
    "virtual_parameters",
    "custom_actions",
    "bulk_rules",
];
pub(super) async fn list_docs(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(collection): Path<String>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    if !COLLECTIONS.contains(&collection.as_str()) {
        return err(StatusCode::BAD_REQUEST, "collection tidak dikenal");
    }
    Json(nbi::docs_json(&st, &collection)).into_response()
}
pub(super) async fn create_doc(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(collection): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    if !COLLECTIONS.contains(&collection.as_str()) {
        return err(StatusCode::BAD_REQUEST, "collection tidak dikenal");
    }
    let id = body["_id"]
        .as_str()
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{}-{}", collection, crypto::random_token(4)));
    if collection == "virtual_parameters" {
        if let Err(e) = nbi::validate_virtual_parameter(&st, &id, &body) {
            return err(StatusCode::BAD_REQUEST, e);
        }
    }
    nbi::put_doc_db(&st, &collection, &id, &body);
    st.db.audit(&user, &format!("{collection}_upsert"), &id);
    Json(json!({"ok": true, "id": id})).into_response()
}
pub(super) async fn update_doc(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((collection, id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    if !COLLECTIONS.contains(&collection.as_str()) {
        return err(StatusCode::BAD_REQUEST, "collection tidak dikenal");
    }
    if collection == "virtual_parameters" {
        if let Err(e) = nbi::validate_virtual_parameter(&st, &id, &body) {
            return err(StatusCode::BAD_REQUEST, e);
        }
    }
    nbi::put_doc_db(&st, &collection, &id, &body);
    st.db.audit(&user, &format!("{collection}_update"), &id);
    Json(json!({"ok": true})).into_response()
}
pub(super) async fn delete_doc(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((collection, id)): Path<(String, String)>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let c = st.db.lock();
    let n = c
        .execute(
            "DELETE FROM docs WHERE collection=?1 AND id=?2",
            params![collection, id],
        )
        .unwrap_or(0);
    drop(c);
    st.db.audit(&user, &format!("{collection}_delete"), &id);
    if n > 0 {
        Json(json!({"ok": true})).into_response()
    } else {
        err(StatusCode::NOT_FOUND, "tidak ditemukan")
    }
}
pub(super) async fn run_bulk(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let rule: Option<Value> = {
        let c = st.db.lock();
        c.query_row(
            "SELECT json FROM docs WHERE collection='bulk_rules' AND id=?1",
            params![id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    };
    let Some(rule) = rule else {
        return err(StatusCode::NOT_FOUND, "bulk rule tidak ditemukan");
    };
    let devs: Vec<Value> = {
        let c = st.db.lock();
        db::collect_rows(
            &c,
            &format!("SELECT {} FROM devices", db::DEVICE_COLS),
            &[],
            db::row_device,
        )
    };
    let mut queued = 0;
    let mut skipped = 0;
    for dev in devs {
        if !cwmp::bulk_target_match(&rule, &dev) {
            skipped += 1;
            continue;
        }
        match cwmp::bulk_task_for(&st, &rule, &dev) {
            Some(task) => {
                st.db.enqueue_task(
                    dev["_id"].as_str().unwrap_or(""),
                    "setParameterValues",
                    &task,
                    8,
                    "bulk-manual",
                );
                queued += 1;
            }
            None => skipped += 1,
        }
    }
    st.db.audit(
        &user,
        "bulk_run",
        &format!("{id}: {queued} device antre, {skipped} dilewati"),
    );
    Json(json!({"queued": queued, "skipped": skipped})).into_response()
}
/// Custom action template: variabel {{input:nama}} diganti dari inputs saat klik.
pub(super) async fn execute_custom_action(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let device_id = body["device_id"].as_str().unwrap_or("").to_string();
    if db::get_device(&st.db, &device_id).is_none() {
        return err(StatusCode::NOT_FOUND, "device tidak ditemukan");
    }
    let action: Option<Value> = {
        let c = st.db.lock();
        c.query_row(
            "SELECT json FROM docs WHERE collection='custom_actions' AND id=?1",
            params![id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
    };
    let Some(action) = action else {
        return err(StatusCode::NOT_FOUND, "custom action tidak ditemukan");
    };
    let inputs = body["inputs"].clone();
    let rendered = render_template(&action, &inputs);
    let rpc = rendered["rpc"].as_str().unwrap_or("set");
    let task_name = match rpc {
        "set" => "setParameterValues",
        "add" => "addObject",
        "delete" => "deleteObject",
        "reboot" => "reboot",
        "download" => "download",
        "get" => "getParameterValues",
        other => {
            return err(
                StatusCode::BAD_REQUEST,
                format!("rpc tidak dikenal: {other}"),
            )
        }
    };
    let mut task_body = rendered.clone();
    task_body["name"] = json!(task_name);
    match nbi::task_payload(&st, task_name, &task_body) {
        Ok(payload) => {
            let tid = st
                .db
                .enqueue_task(&device_id, task_name, &payload, 10, "custom-action");
            let summon = integrations::summon(&st, &device_id)
                .await
                .unwrap_or_else(|e| format!("summon gagal: {e}"));
            st.db
                .audit(&user, "custom_action", &format!("{id} -> {device_id}"));
            Json(json!({"task_id": tid, "summon": summon})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
fn render_template(v: &Value, inputs: &Value) -> Value {
    match v {
        Value::String(s) => {
            let mut out = s.clone();
            if let Some(obj) = inputs.as_object() {
                for (k, val) in obj {
                    out = out.replace(&format!("{{{{input:{k}}}}}"), &cwmp::value_to_string(val));
                }
            }
            Value::String(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| render_template(x, inputs)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| (k.clone(), render_template(x, inputs)))
                .collect(),
        ),
        other => other.clone(),
    }
}

// ---------- Files / users / audit / faults / import ----------

/// Pratinjau virtual parameter ekspresi terhadap satu device terpilih.
pub(super) async fn preview_virtual_parameter(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let src = body["expression"].as_str().unwrap_or("");
    match nbi::preview_expression(&st, body["device_id"].as_str(), src) {
        Ok(result) => Json(json!({ "ok": true, "result": result })).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
