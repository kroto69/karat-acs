//! Endpoint resource NBI: task/fault, dokumen preset/provision/virtual parameter,
//! file firmware, dan tag device.

use super::guard;
use crate::db::{self, now};
use crate::AppState;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) async fn list_tasks(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Some(r) = guard(&st, &headers) {
        return r;
    }
    Json(tasks_json(&st, None)).into_response()
}
pub fn tasks_json(st: &Arc<AppState>, device: Option<&str>) -> Vec<Value> {
    let c = st.db.lock();
    let base = "SELECT id,device_id,name,payload,status,source,error,result,created_at,updated_at FROM tasks";
    let map = |r: &rusqlite::Row| {
        Ok(json!({
            "_id": r.get::<_, i64>(0)?, "device": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?,
            "payload": serde_json::from_str::<Value>(&r.get::<_, String>(3)?).unwrap_or(json!({})),
            "status": r.get::<_, String>(4)?, "source": r.get::<_, String>(5)?,
            "error": r.get::<_, String>(6)?,
            "result": serde_json::from_str::<Value>(&r.get::<_, String>(7)?).unwrap_or(json!({})),
            "created_at": r.get::<_, i64>(8)?, "updated_at": r.get::<_, i64>(9)?,
        }))
    };
    match device {
        Some(device_id) => db::collect_rows(
            &c,
            &format!("{base} WHERE device_id=?1 ORDER BY id DESC LIMIT 200"),
            &[&device_id],
            map,
        ),
        None => db::collect_rows(&c, &format!("{base} ORDER BY id DESC LIMIT 500"), &[], map),
    }
}
pub(super) async fn delete_task(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Some(r) = guard(&st, &headers) {
        return r;
    }
    let c = st.db.lock();
    let n = c
        .execute(
            "DELETE FROM tasks WHERE id=?1 AND status='pending'",
            params![id],
        )
        .unwrap_or(0);
    if n > 0 {
        StatusCode::NO_CONTENT.into_response()
    } else {
        (StatusCode::NOT_FOUND, "task pending tidak ditemukan").into_response()
    }
}
pub(super) async fn list_faults(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Some(r) = guard(&st, &headers) {
        return r;
    }
    let c = st.db.lock();
    let rows = db::collect_rows(
        &c,
        "SELECT id,device_id,task_id,code,message,created_at FROM faults ORDER BY id DESC LIMIT 500",
        &[],
        |r| Ok(json!({
            "_id": r.get::<_, i64>(0)?, "device": r.get::<_, String>(1)?,
            "task": r.get::<_, Option<i64>>(2)?, "code": r.get::<_, String>(3)?,
            "message": r.get::<_, String>(4)?, "timestamp": r.get::<_, i64>(5)?,
        })),
    );
    Json(rows).into_response()
}

pub(super) async fn list_docs(
    State(st): State<Arc<AppState>>,
    Query(_q): Query<HashMap<String, String>>,
    collection: &str,
) -> Response {
    Json(docs_json(&st, collection)).into_response()
}
pub fn docs_json(st: &Arc<AppState>, collection: &str) -> Vec<Value> {
    let c = st.db.lock();
    db::collect_rows(
        &c,
        "SELECT id,name,json,enabled,updated_at FROM docs WHERE collection=?1 ORDER BY id",
        &[&collection],
        |r| {
            let mut doc: Value = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(json!({}));
            if let Some(object) = doc.as_object_mut() {
                object.insert("_id".into(), json!(r.get::<_, String>(0)?));
                object.insert("name".into(), json!(r.get::<_, String>(1)?));
                object.insert("enabled".into(), json!(r.get::<_, i64>(3)? != 0));
                object.insert("updated_at".into(), json!(r.get::<_, i64>(4)?));
            }
            Ok(doc)
        },
    )
}
pub fn put_doc_db(st: &Arc<AppState>, collection: &str, id: &str, body: &Value) {
    let name = body["name"].as_str().unwrap_or(id);
    let enabled = body["enabled"].as_bool().unwrap_or(true);
    let c = st.db.lock();
    let _ = c.execute(
        "INSERT INTO docs(collection,id,name,json,enabled,updated_at) VALUES(?1,?2,?3,?4,?5,?6)
        ON CONFLICT(collection,id) DO UPDATE SET name=?3,json=?4,enabled=?5,updated_at=?6",
        params![
            collection,
            id,
            name,
            body.to_string(),
            enabled as i64,
            now()
        ],
    );
}
pub(super) async fn put_doc(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
    collection: &str,
) -> Response {
    if collection == "virtual_parameters" {
        if let Err(e) = super::validate_virtual_parameter(&st, &id, &body) {
            return (StatusCode::BAD_REQUEST, e).into_response();
        }
    }
    put_doc_db(&st, collection, &id, &body);
    st.db.audit("nbi", &format!("put_{collection}"), &id);
    StatusCode::NO_CONTENT.into_response()
}
pub(super) async fn delete_doc(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    collection: &str,
) -> Response {
    let c = st.db.lock();
    let n = c
        .execute(
            "DELETE FROM docs WHERE collection=?1 AND id=?2",
            params![collection, id],
        )
        .unwrap_or(0);
    if n > 0 {
        StatusCode::NO_CONTENT.into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

pub(super) async fn list_files(State(st): State<Arc<AppState>>) -> Response {
    let c = st.db.lock();
    let rows = db::collect_rows(
        &c,
        "SELECT name,size,uploaded_at FROM files ORDER BY name",
        &[],
        |r| {
            Ok(json!({
                "_id": r.get::<_, String>(0)?, "length": r.get::<_, i64>(1)?,
                "uploadDate": r.get::<_, i64>(2)?,
            }))
        },
    );
    Json(rows).into_response()
}
pub(super) async fn upload_file(
    State(st): State<Arc<AppState>>,
    Path(name): Path<String>,
    body: Bytes,
) -> Response {
    let safe = name.replace(['/', '\\'], "_");
    let path = std::path::Path::new(&st.cfg.server.firmware_dir).join(&safe);
    if let Err(e) = tokio::fs::write(&path, &body).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }
    let c = st.db.lock();
    let _ = c.execute(
        "INSERT INTO files(name,size,uploaded_at) VALUES(?1,?2,?3)
        ON CONFLICT(name) DO UPDATE SET size=?2,uploaded_at=?3",
        params![safe, body.len() as i64, now()],
    );
    drop(c);
    st.db.audit("nbi", "upload_file", &safe);
    StatusCode::NO_CONTENT.into_response()
}
pub(super) async fn download_file(
    State(st): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Response {
    let safe = name.replace(['/', '\\'], "_");
    let path = std::path::Path::new(&st.cfg.server.firmware_dir).join(&safe);
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
pub(super) async fn delete_file(
    State(st): State<Arc<AppState>>,
    Path(name): Path<String>,
) -> Response {
    let safe = name.replace(['/', '\\'], "_");
    let path = std::path::Path::new(&st.cfg.server.firmware_dir).join(&safe);
    let _ = tokio::fs::remove_file(&path).await;
    let c = st.db.lock();
    let _ = c.execute("DELETE FROM files WHERE name=?1", params![safe]);
    StatusCode::NO_CONTENT.into_response()
}
pub(super) async fn list_tags(State(st): State<Arc<AppState>>) -> Response {
    let c = st.db.lock();
    let rows: Vec<String> = db::collect_rows(&c, "SELECT tags FROM devices", &[], |r| r.get(0));
    let mut tags: Vec<String> = Vec::new();
    for row in rows {
        if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(&row) {
            for t in a {
                if let Some(t) = t.as_str() {
                    if !tags.contains(&t.to_string()) {
                        tags.push(t.into());
                    }
                }
            }
        }
    }
    Json(tags).into_response()
}
pub(super) async fn add_tag(
    State(st): State<Arc<AppState>>,
    Path((id, tag)): Path<(String, String)>,
) -> Response {
    modify_tag(&st, &id, &tag, true)
}
pub(super) async fn remove_tag(
    State(st): State<Arc<AppState>>,
    Path((id, tag)): Path<(String, String)>,
) -> Response {
    modify_tag(&st, &id, &tag, false)
}
fn modify_tag(st: &Arc<AppState>, id: &str, tag: &str, add: bool) -> Response {
    let Some(dev) = db::get_device(&st.db, id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut tags: Vec<String> = dev["tags"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| t.as_str().map(|s| s.into()))
                .collect()
        })
        .unwrap_or_default();
    if add {
        if !tags.contains(&tag.to_string()) {
            tags.push(tag.into());
        }
    } else {
        tags.retain(|t| t != tag);
    }
    let c = st.db.lock();
    let _ = c.execute(
        "UPDATE devices SET tags=?2 WHERE id=?1",
        params![id, json!(tags).to_string()],
    );
    StatusCode::NO_CONTENT.into_response()
}
