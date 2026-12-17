//! Endpoint device/task NBI dan penerjemahan task GenieACS ke payload internal.

use super::{genieacs_device, guard, insert_nested, match_query};
use crate::db::{self};
use crate::{integrations, AppState};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) async fn list_devices(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(r) = guard(&st, &headers) {
        return r;
    }
    let query: Value = q
        .get("query")
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(json!({}));
    let projection: Option<Value> = q
        .get("projection")
        .and_then(|s| serde_json::from_str(s).ok());
    // Pagination opt-in ?limit=&offset= (bentuk array GenieACS tetap). Tanpa query
    // filter, LIMIT/OFFSET didorong ke SQL supaya 2.000 device tidak dimuat semua.
    let limit: Option<i64> = q.get("limit").and_then(|v| v.parse().ok());
    let offset: i64 = q
        .get("offset")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
        .max(0);
    let no_query = query.as_object().map(|o| o.is_empty()).unwrap_or(true);
    let devs: Vec<Value> = {
        let c = st.db.lock();
        let sql = if no_query && limit.is_some() {
            format!(
                "SELECT {} FROM devices ORDER BY last_inform DESC LIMIT ?1 OFFSET ?2",
                db::DEVICE_COLS
            )
        } else {
            format!(
                "SELECT {} FROM devices ORDER BY last_inform DESC",
                db::DEVICE_COLS
            )
        };
        let mut s = match c.prepare(&sql) {
            Ok(s) => s,
            Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
        };
        let devices = if let (true, Some(limit)) = (no_query, limit) {
            match s.query_map(
                rusqlite::params![limit.clamp(1, 10000), offset],
                db::row_device,
            ) {
                Ok(it) => it.filter_map(|r| r.ok()).collect(),
                Err(_) => vec![],
            }
        } else {
            match s.query_map([], db::row_device) {
                Ok(it) => it.filter_map(|r| r.ok()).collect(),
                Err(_) => vec![],
            }
        };
        devices
    };
    let mut out = Vec::new();
    for dev in devs {
        let full = genieacs_device(&st, &dev);
        let mut flat: HashMap<String, Value> = HashMap::new();
        fn flatten(prefix: &str, v: &Value, out: &mut HashMap<String, Value>) {
            if let Value::Object(map) = v {
                if map.contains_key("_value") {
                    out.insert(prefix.to_string(), v.clone());
                    return;
                }
                for (k, child) in map {
                    let p = if prefix.is_empty() {
                        k.clone()
                    } else {
                        format!("{prefix}.{k}")
                    };
                    flatten(&p, child, out);
                }
            }
        }
        flatten("", &full, &mut flat);
        if !match_query(&dev, &flat, &query) {
            continue;
        }
        out.push(apply_projection(full, &projection));
    }
    if !no_query {
        if let Some(l) = limit {
            out = out
                .into_iter()
                .skip(offset as usize)
                .take(l.clamp(1, 10000) as usize)
                .collect();
        }
    }
    Json(out).into_response()
}
fn apply_projection(dev: Value, projection: &Option<Value>) -> Value {
    let Some(proj) = projection.as_ref().and_then(|p| p.as_object()) else {
        return dev;
    };
    if proj.is_empty() {
        return dev;
    }
    let mut out = Map::new();
    out.insert("_id".into(), dev["_id"].clone());
    for (path, include) in proj {
        if include.as_i64() == Some(0) || include.as_bool() == Some(false) {
            continue;
        }
        let mut cur = &dev;
        let mut found = true;
        for part in path.split('.') {
            match cur.get(part) {
                Some(v) => cur = v,
                None => {
                    found = false;
                    break;
                }
            }
        }
        if found {
            insert_nested(&mut out, path, cur.clone());
        }
    }
    Value::Object(out)
}
pub(super) async fn get_device(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = guard(&st, &headers) {
        return r;
    }
    match db::get_device(&st.db, &id) {
        Some(dev) => Json(genieacs_device(&st, &dev)).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"device tidak ditemukan"})),
        )
            .into_response(),
    }
}
pub(super) async fn delete_device(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = guard(&st, &headers) {
        return r;
    }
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
    let n = c
        .execute("DELETE FROM devices WHERE id=?1", params![id])
        .unwrap_or(0);
    drop(c);
    st.db.audit("nbi", "delete_device", &id);
    if n > 0 {
        StatusCode::NO_CONTENT.into_response()
    } else {
        (StatusCode::NOT_FOUND, "device tidak ditemukan").into_response()
    }
}

pub(super) async fn create_task(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    Json(body): Json<Value>,
) -> Response {
    if let Some(r) = guard(&st, &headers) {
        return r;
    }
    if db::get_device(&st.db, &id).is_none() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"device tidak ditemukan"})),
        )
            .into_response();
    }
    let name = body["name"].as_str().unwrap_or("");
    let payload = match task_payload(&st, name, &body) {
        Ok(p) => p,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({"error": e}))).into_response(),
    };
    let task_id = st.db.enqueue_task(&id, name, &payload, 10, "nbi");
    st.db.audit(
        "nbi",
        "create_task",
        &format!("{name} -> {id} (task {task_id})"),
    );
    let mut summon_result = Value::Null;
    if q.contains_key("connection_request") {
        summon_result = match integrations::summon(&st, &id).await {
            Ok(m) => json!(m),
            Err(e) => json!({"error": e}),
        };
    }
    (
        StatusCode::CREATED,
        Json(json!({"_id": task_id, "device": id, "name": name, "summon": summon_result})),
    )
        .into_response()
}

/// Terjemahkan task GenieACS -> payload internal. Termasuk download.
pub fn task_payload(st: &Arc<AppState>, name: &str, body: &Value) -> Result<Value, String> {
    Ok(match name {
        "getParameterValues" => {
            let items: Vec<Value> = body["parameterNames"].as_array().map(|a| a.iter().filter_map(|p| {
                p.as_str().map(|path| json!({"logical":format!("nbi:{path}"),"key":"nbi","path":path,"alternatives":[],"transform":"none"}))
            }).collect()).unwrap_or_default();
            if items.is_empty() {
                return Err("parameterNames kosong".into());
            }
            json!({"kind":"get","items":items})
        }
        "setParameterValues" => {
            let values = body["parameterValues"].clone();
            if values.as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err("parameterValues kosong".into());
            }
            json!({"kind":"set","values":values})
        }
        "addObject" => {
            json!({"kind":"add","object": body["objectName"].as_str().ok_or("objectName wajib")?})
        }
        "deleteObject" => {
            json!({"kind":"delete","object": body["objectName"].as_str().ok_or("objectName wajib")?})
        }
        "reboot" => json!({"kind":"reboot"}),
        "factoryReset" => json!({"kind":"factory_reset"}),
        "download" => {
            let file_name = body["fileName"].as_str().unwrap_or("");
            let url = body["url"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    let base = if st.cfg.server.public_base_url.is_empty() {
                        format!("http://{}:{}", st.cfg.server.bind, st.cfg.server.cwmp_port)
                    } else {
                        st.cfg
                            .server
                            .public_base_url
                            .trim_end_matches('/')
                            .to_string()
                    };
                    format!("{base}/firmware/{file_name}")
                });
            json!({"kind":"download","url":url,
                "file_type": body["fileType"].as_str().unwrap_or("1 Firmware Upgrade Image"),
                "file_name": file_name,
                "username": body["username"].as_str().unwrap_or(""),
                "password": body["password"].as_str().unwrap_or("")})
        }
        "refreshObject" => {
            let object = body["objectName"].as_str().unwrap_or("");
            if st.setting_bool("discovery", false) {
                json!({"kind":"get_names","path":object,"next_level":false})
            } else {
                // Tanpa discovery: refresh = tarik whitelist yang berawalan object
                json!({"kind":"get","items":[{"logical":"refresh","key":"refresh","path":object,"alternatives":[],"transform":"none"}]})
            }
        }
        other => return Err(format!("task tidak dikenal: {other}")),
    })
}
