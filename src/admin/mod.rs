//! API dashboard admin dan penyajian UI satu file.
//!
//! Peta modul: `auth` login/keamanan, `dashboard` statistik/pengaturan,
//! `devices` operasi perangkat, `registry_api` vendor/parameter,
//! `automation` dokumen deklaratif, `odp` peta ODP/port, `system` file/user/audit/import.
//! File ini hanya mendeklarasikan route; logika handler ada di submodul.

mod auth;
mod automation;
mod dashboard;
mod devices;
mod odp;
mod odp_bulk;
mod registry_api;
mod system;
mod wan;

use crate::AppState;
use axum::response::Html;
use axum::routing::{delete, get, post, put};
use axum::Router;
use std::sync::Arc;

use auth::{login, me, security_mw};
use automation::{
    create_doc, delete_doc, execute_custom_action, list_docs, preview_virtual_parameter, run_bulk,
    update_doc,
};
use dashboard::{apply_periodic, get_settings, put_settings, stats};
use devices::{
    clear_blacklist, delete_device, device_blacklist, device_create_task, device_detail,
    device_download, device_params, device_refresh, device_set, device_summon, device_tasks,
    list_devices, simple_task, test_path, update_device,
};
use odp::{
    assign_odp, create_odp, delete_odp, export_odp_csv, import_odp_csv, list_odp, odp_ports,
    unassign_odp, update_odp,
};
use odp_bulk::{
    assign_bulk, assign_template_csv, export_unassigned_csv, import_assign_csv, list_unassigned,
    preview_assign_csv, search_odp,
};
use registry_api::{
    clone_vendor, create_parameter, create_vendor, delete_parameter, delete_vendor, export_vendor,
    get_vendor, import_vendor, list_parameters, list_vendors, reload_profiles, reset_vendor,
    update_parameter, update_vendor,
};
use system::{
    change_password, create_user, delete_file, delete_user, import_genieacs, list_audit,
    list_faults, list_files, list_users, upload_file,
};
use wan::{wan_create, wan_delete, wan_edit, wan_list, wan_probe, wan_rollback};

const INDEX_HTML: &str = include_str!("../../web/index.html");

/// UI satu file ±450 KB: ETag + revalidasi membuat reload dashboard di
/// HP/LAN cukup 304 tanpa kirim ulang body, tapi revisi UI tetap langsung
/// terlihat sesudah update binary (ETag berubah mengikuti isi).
fn index_etag() -> &'static str {
    static ETAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ETAG.get_or_init(|| {
        // FNV-1a 64: cukup untuk validator cache, bukan keamanan.
        let mut h: u64 = 0xcbf29ce484222325;
        for b in INDEX_HTML.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        format!("\"{:x}-{}\"", h, INDEX_HTML.len())
    })
}

async fn index(headers: axum::http::HeaderMap) -> axum::response::Response {
    use axum::http::{header, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    let etag = index_etag();
    let fresh = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').any(|t| t.trim() == etag || t.trim() == "*"))
        .unwrap_or(false);
    if fresh {
        let mut resp = StatusCode::NOT_MODIFIED.into_response();
        let h = resp.headers_mut();
        h.insert(header::ETAG, HeaderValue::from_str(etag).unwrap());
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        return resp;
    }
    let mut resp = Html(INDEX_HTML).into_response();
    let h = resp.headers_mut();
    h.insert(header::ETAG, HeaderValue::from_str(etag).unwrap());
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    resp
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/healthz", get(|| async { "ok" }))
        .route("/api/login", post(login))
        .route("/api/me", get(me))
        .route("/api/stats", get(stats))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/settings/apply-periodic", post(apply_periodic))
        .route("/api/devices", get(list_devices))
        .route(
            "/api/devices/{id}",
            get(device_detail).put(update_device).delete(delete_device),
        )
        .route("/api/devices/{id}/params", get(device_params))
        .route(
            "/api/devices/{id}/tasks",
            get(device_tasks).post(device_create_task),
        )
        .route("/api/devices/{id}/summon", post(device_summon))
        .route("/api/devices/{id}/refresh", post(device_refresh))
        .route("/api/devices/{id}/set", post(device_set))
        .route(
            "/api/devices/{id}/reboot",
            post(|s, h, p| simple_task(s, h, p, "reboot")),
        )
        .route(
            "/api/devices/{id}/factory-reset",
            post(|s, h, p| simple_task(s, h, p, "factory_reset")),
        )
        .route("/api/devices/{id}/download", post(device_download))
        .route("/api/devices/{id}/test-path", post(test_path))
        .route("/api/devices/{id}/blacklist", get(device_blacklist))
        .route("/api/devices/{id}/blacklist/clear", post(clear_blacklist))
        .route("/api/devices/{id}/wan", get(wan_list).post(wan_create))
        .route("/api/devices/{id}/wan/probe", post(wan_probe))
        .route("/api/devices/{id}/wan/edit", post(wan_edit))
        .route("/api/devices/{id}/wan/delete", post(wan_delete))
        .route(
            "/api/devices/{id}/wan/operations/{op}/rollback",
            post(wan_rollback),
        )
        .route("/api/odp", get(list_odp).post(create_odp))
        .route("/api/odp/export.csv", get(export_odp_csv))
        .route("/api/odp/import", post(import_odp_csv))
        .route("/api/odp/unassign", post(unassign_odp))
        .route("/api/odp/{id}", put(update_odp).delete(delete_odp))
        .route("/api/odp/{id}/assign", post(assign_odp))
        .route("/api/odp/{id}/ports", get(odp_ports))
        .route("/api/odp/{id}/assign-bulk", post(assign_bulk))
        .route("/api/odp/search", get(search_odp))
        .route("/api/odp/unassigned", get(list_unassigned))
        .route("/api/odp/assign/template.csv", get(assign_template_csv))
        .route("/api/odp/assign/unassigned.csv", get(export_unassigned_csv))
        .route("/api/odp/assign/preview", post(preview_assign_csv))
        .route("/api/odp/assign/import", post(import_assign_csv))
        .route("/api/vendors", get(list_vendors).post(create_vendor))
        .route(
            "/api/vendors/{id}",
            get(get_vendor).put(update_vendor).delete(delete_vendor),
        )
        .route("/api/vendors/{id}/clone", post(clone_vendor))
        .route("/api/vendors/{id}/reset", post(reset_vendor))
        .route("/api/vendors/{id}/export", get(export_vendor))
        .route("/api/vendors/import", post(import_vendor))
        .route("/api/profiles/reload", post(reload_profiles))
        .route(
            "/api/parameters",
            get(list_parameters).post(create_parameter),
        )
        .route(
            "/api/parameters/{id}",
            put(update_parameter).delete(delete_parameter),
        )
        .route("/api/docs/{collection}", get(list_docs).post(create_doc))
        .route(
            "/api/docs/{collection}/{id}",
            put(update_doc).delete(delete_doc),
        )
        .route(
            "/api/virtual-parameters/preview",
            post(preview_virtual_parameter),
        )
        .route("/api/bulk/{id}/run", post(run_bulk))
        .route(
            "/api/custom-actions/{id}/execute",
            post(execute_custom_action),
        )
        .route("/api/files", get(list_files))
        .route("/api/files/{name}", post(upload_file).delete(delete_file))
        .route("/api/users", get(list_users).post(create_user))
        .route(
            "/api/users/{username}",
            delete(delete_user).put(change_password),
        )
        .route("/api/audit", get(list_audit))
        .route("/api/faults", get(list_faults))
        .route("/api/import/genieacs", post(import_genieacs))
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            security_mw,
        ))
        .with_state(state)
}
