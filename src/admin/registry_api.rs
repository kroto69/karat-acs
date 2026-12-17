//! API registry vendor/parameter: CRUD, clone/reset, import/export, dan reload profil.

use super::auth::{err, guard};
use crate::registry::{self, ParamDef, Vendor};
use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub(super) async fn list_vendors(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    Json(registry::list_vendors(&st.db)).into_response()
}
pub(super) async fn get_vendor(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    match registry::get_vendor(&st.db, &id) {
        Some(v) => {
            let own = registry::list_parameters(&st.db, Some(&id));
            let effective = st.effective_parameters(&id);
            Json(json!({"vendor": v, "own_parameters": own, "effective_parameters": effective}))
                .into_response()
        }
        None => err(StatusCode::NOT_FOUND, "vendor tidak ditemukan"),
    }
}
pub(super) async fn create_vendor(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(v): Json<Vendor>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match registry::upsert_vendor(&st.db, &v) {
        Ok(()) => {
            st.invalidate_registry();
            st.db.audit(&user, "vendor_create", &v.id);
            Json(json!({"ok": true, "id": v.id})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
pub(super) async fn update_vendor(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(mut v): Json<Vendor>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    v.id = id;
    match registry::upsert_vendor(&st.db, &v) {
        Ok(()) => {
            st.invalidate_registry();
            st.db.audit(&user, "vendor_update", &v.id);
            Json(json!({"ok": true})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
pub(super) async fn delete_vendor(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    if id.starts_with("generic-") {
        return err(
            StatusCode::BAD_REQUEST,
            "vendor generic tidak boleh dihapus (fallback semua device)",
        );
    }
    let c = st.db.lock();
    let _ = c.execute("DELETE FROM parameters WHERE vendor_id=?1", params![id]);
    let n = c
        .execute("DELETE FROM vendors WHERE id=?1", params![id])
        .unwrap_or(0);
    drop(c);
    st.db.audit(&user, "vendor_delete", &id);
    st.invalidate_registry();
    if n > 0 {
        Json(json!({"ok": true})).into_response()
    } else {
        err(StatusCode::NOT_FOUND, "vendor tidak ditemukan")
    }
}
pub(super) async fn clone_vendor(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let Some(mut v) = registry::get_vendor(&st.db, &id) else {
        return err(StatusCode::NOT_FOUND, "vendor tidak ditemukan");
    };
    let new_id = body["new_id"].as_str().unwrap_or("").to_string();
    if new_id.is_empty() {
        return err(StatusCode::BAD_REQUEST, "new_id wajib");
    }
    v.id = new_id.clone();
    v.name = body["name"]
        .as_str()
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("{} (clone)", v.name));
    v.builtin = false;
    if let Err(e) = registry::upsert_vendor(&st.db, &v) {
        return err(StatusCode::BAD_REQUEST, e);
    }
    for mut p in registry::list_parameters(&st.db, Some(&id)) {
        p.vendor_id = new_id.clone();
        p.builtin = false;
        p.id = 0;
        let _ = registry::upsert_parameter(&st.db, &p);
    }
    st.db
        .audit(&user, "vendor_clone", &format!("{id} -> {new_id}"));
    st.invalidate_registry();
    Json(json!({"ok": true, "id": new_id})).into_response()
}
pub(super) async fn reset_vendor(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let file = std::path::Path::new(&st.cfg.server.profiles_dir).join(format!("{id}.toml"));
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(_) => {
            return err(
                StatusCode::NOT_FOUND,
                format!("file profil bawaan {} tidak ada", file.display()),
            )
        }
    };
    {
        let c = st.db.lock();
        let _ = c.execute("DELETE FROM parameters WHERE vendor_id=?1", params![id]);
    }
    match registry::import_profile_toml(&st.db, &text, true, true) {
        Ok(_) => {
            st.invalidate_registry();
            st.db.audit(&user, "vendor_reset", &id);
            Json(json!({"ok": true})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
pub(super) async fn export_vendor(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let Some(pf) = registry::export_profile(&st.db, &id) else {
        return err(StatusCode::NOT_FOUND, "vendor tidak ditemukan");
    };
    if q.get("format").map(|s| s.as_str()) == Some("json") {
        return Json(json!({"vendor": pf.vendor, "parameters": pf.parameters})).into_response();
    }
    match registry::profile_to_toml(&pf) {
        Ok(t) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            t,
        )
            .into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
pub(super) async fn import_vendor(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let format = body["format"].as_str().unwrap_or("toml");
    let content = body["content"].as_str().unwrap_or("");
    let force = body["force"].as_bool().unwrap_or(true);
    let result = if format == "json" {
        registry::import_profile_json(&st.db, content, force)
    } else {
        registry::import_profile_toml(&st.db, content, false, force)
    };
    match result {
        Ok(id) => {
            st.invalidate_registry();
            st.db.audit(&user, "vendor_import", &id);
            Json(json!({"ok": true, "vendor": id})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
pub(super) async fn reload_profiles(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match registry::seed_profiles(&st.db, &st.cfg.server.profiles_dir, true) {
        Ok(report) => {
            st.db
                .audit(&user, "profiles_reload", &format!("{} file", report.len()));
            st.invalidate_registry();
            Json(json!({"ok": true, "report": report})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}

// ---------- Parameter registry ----------
pub(super) async fn list_parameters(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let vendor = q.get("vendor_id").map(|s| s.as_str());
    let effective = q.get("effective").map(|s| s == "1").unwrap_or(false);
    if effective {
        if let Some(v) = vendor {
            return Json(st.effective_parameters(v)).into_response();
        }
    }
    Json(registry::list_parameters(&st.db, vendor)).into_response()
}
pub(super) async fn create_parameter(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(p): Json<ParamDef>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match registry::upsert_parameter(&st.db, &p) {
        Ok(id) => {
            st.db.audit(
                &user,
                "parameter_upsert",
                &format!("{}:{}", p.vendor_id, p.key),
            );
            st.invalidate_registry();
            Json(json!({"ok": true, "id": id})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
pub(super) async fn update_parameter(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(mut p): Json<ParamDef>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    p.id = id;
    // upsert berdasarkan (vendor_id,key); id hanya penanda baris lama
    match registry::upsert_parameter(&st.db, &p) {
        Ok(_) => {
            st.invalidate_registry();
            st.db.audit(
                &user,
                "parameter_update",
                &format!("{}:{}", p.vendor_id, p.key),
            );
            Json(json!({"ok": true})).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
pub(super) async fn delete_parameter(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let c = st.db.lock();
    let n = c
        .execute("DELETE FROM parameters WHERE id=?1", params![id])
        .unwrap_or(0);
    drop(c);
    st.db.audit(&user, "parameter_delete", &id.to_string());
    st.invalidate_registry();
    if n > 0 {
        Json(json!({"ok": true})).into_response()
    } else {
        err(StatusCode::NOT_FOUND, "parameter tidak ditemukan")
    }
}

// ---------- Docs generik: presets/provisions/virtual_parameters/custom_actions/bulk_rules ----------
