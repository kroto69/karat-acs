//! API sistem dashboard: file firmware, user, audit, fault, dan import GenieACS.

use super::auth::{err, guard};
use crate::db::{self, now};
use crate::{crypto, integrations, AppState};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) async fn list_files(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let c = st.db.lock();
    let rows = db::collect_rows(
        &c,
        "SELECT name,size,uploaded_at FROM files ORDER BY name",
        &[],
        |r| {
            Ok(json!({
                "name": r.get::<_, String>(0)?, "size": r.get::<_, i64>(1)?,
                "uploaded_at": r.get::<_, i64>(2)?,
            }))
        },
    );
    Json(rows).into_response()
}
pub(super) async fn upload_file(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    body: Bytes,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let safe = name.replace(['/', '\\'], "_");
    let path = std::path::Path::new(&st.cfg.server.firmware_dir).join(&safe);
    if let Err(e) = tokio::fs::write(&path, &body).await {
        return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let c = st.db.lock();
    let _ = c.execute(
        "INSERT INTO files(name,size,uploaded_at) VALUES(?1,?2,?3)
        ON CONFLICT(name) DO UPDATE SET size=?2,uploaded_at=?3",
        params![safe, body.len() as i64, now()],
    );
    drop(c);
    st.db.audit(&user, "file_upload", &safe);
    Json(json!({"ok": true, "name": safe, "size": body.len()})).into_response()
}
pub(super) async fn delete_file(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let safe = name.replace(['/', '\\'], "_");
    let _ =
        tokio::fs::remove_file(std::path::Path::new(&st.cfg.server.firmware_dir).join(&safe)).await;
    let c = st.db.lock();
    let _ = c.execute("DELETE FROM files WHERE name=?1", params![safe]);
    drop(c);
    st.db.audit(&user, "file_delete", &safe);
    Json(json!({"ok": true})).into_response()
}
pub(super) async fn list_users(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let c = st.db.lock();
    let rows = db::collect_rows(
        &c,
        "SELECT username,role,created_at FROM users ORDER BY username",
        &[],
        |r| {
            Ok(json!({
                "username": r.get::<_, String>(0)?, "role": r.get::<_, String>(1)?,
                "created_at": r.get::<_, i64>(2)?,
            }))
        },
    );
    Json(rows).into_response()
}
pub(super) async fn create_user(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let username = body["username"].as_str().unwrap_or("");
    let password = body["password"].as_str().unwrap_or("");
    if username.is_empty() || password.len() < 8 {
        return err(
            StatusCode::BAD_REQUEST,
            "username wajib, password minimal 8 karakter",
        );
    }
    let hash = match crypto::hash_password(password) {
        Ok(h) => h,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let c = st.db.lock();
    match c.execute(
        "INSERT INTO users(username,pass_hash,role,created_at) VALUES(?1,?2,'admin',?3)",
        params![username, hash, now()],
    ) {
        Ok(_) => {
            drop(c);
            st.db.audit(&user, "user_create", username);
            Json(json!({"ok": true})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e.to_string()),
    }
}
pub(super) async fn delete_user(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(username): Path<String>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    if username == user {
        return err(StatusCode::BAD_REQUEST, "tidak bisa hapus diri sendiri");
    }
    let c = st.db.lock();
    let count: i64 = c
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap_or(0);
    if count <= 1 {
        return err(StatusCode::BAD_REQUEST, "minimal 1 user tersisa");
    }
    let _ = c.execute("DELETE FROM users WHERE username=?1", params![username]);
    drop(c);
    st.db.audit(&user, "user_delete", &username);
    Json(json!({"ok": true})).into_response()
}
pub(super) async fn change_password(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(username): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let password = body["password"].as_str().unwrap_or("");
    if password.len() < 8 {
        return err(StatusCode::BAD_REQUEST, "password minimal 8 karakter");
    }
    let hash = match crypto::hash_password(password) {
        Ok(h) => h,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let c = st.db.lock();
    let n = c
        .execute(
            "UPDATE users SET pass_hash=?2 WHERE username=?1",
            params![username, hash],
        )
        .unwrap_or(0);
    drop(c);
    st.db.audit(&user, "user_password_change", &username);
    if n > 0 {
        Json(json!({"ok": true})).into_response()
    } else {
        err(StatusCode::NOT_FOUND, "user tidak ditemukan")
    }
}
pub(super) async fn list_audit(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let c = st.db.lock();
    let rows = db::collect_rows(
        &c,
        "SELECT ts,actor,action,detail FROM audit ORDER BY id DESC LIMIT 300",
        &[],
        |r| {
            Ok(json!({
                "ts": r.get::<_, i64>(0)?, "actor": r.get::<_, String>(1)?,
                "action": r.get::<_, String>(2)?, "detail": r.get::<_, String>(3)?,
            }))
        },
    );
    Json(rows).into_response()
}
pub(super) async fn list_faults(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let c = st.db.lock();
    let rows = db::collect_rows(
        &c,
        "SELECT id,device_id,code,message,created_at FROM faults ORDER BY id DESC LIMIT 300",
        &[],
        |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "device_id": r.get::<_, String>(1)?,
                "code": r.get::<_, String>(2)?, "message": r.get::<_, String>(3)?,
                "created_at": r.get::<_, i64>(4)?,
            }))
        },
    );
    Json(rows).into_response()
}
pub(super) async fn import_genieacs(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let url = body["url"]
        .as_str()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| st.setting_str("genieacs_nbi_url"));
    if url.is_empty() {
        return err(StatusCode::BAD_REQUEST, "URL NBI GenieACS lama wajib diisi");
    }
    match integrations::import_genieacs(&st, &url).await {
        Ok(v) => {
            st.invalidate_registry();
            st.db.audit(&user, "import_genieacs", &url);
            Json(v).into_response()
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, e),
    }
}
