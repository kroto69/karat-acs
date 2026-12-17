//! Endpoint CWMP/TR-069: sesi Inform, dispatch task, respons RPC, dan anti-fault.
//!
//! Alur sesi: Inform -> `on_inform` -> respons kosong dari CPE -> RPC task
//! berikutnya -> respons CPE -> task berikutnya/204. Refresh whitelist ada di
//! `refresh`; preset/bulk deklaratif ada di `provisioning`.

mod provisioning;
mod refresh;

pub use provisioning::{bulk_target_match, bulk_task_for, enqueue_actions};
pub use refresh::{build_refresh_items, jittered_interval, queue_refresh, queue_refresh_mode};

use provisioning::{apply_presets_and_bulk, maybe_sync_connection_request};
use refresh::store_params;

use crate::db::now;
use crate::soap::{self, Node};
use crate::util;
use crate::{crypto, integrations, AppState, Session};
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use rusqlite::params;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;

pub fn router(state: Arc<AppState>) -> Router {
    let limit = state.cfg.acs.max_body_kb * 1024;
    Router::new()
        .route("/", post(handle).get(health))
        .route("/cwmp", post(handle))
        .route("/healthz", get(health))
        .route("/firmware/{name}", get(firmware_file))
        .layer(axum::extract::DefaultBodyLimit::max(limit.max(64 * 1024)))
        .with_state(state)
}
async fn health() -> &'static str {
    "ok"
}
async fn firmware_file(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> Response {
    let safe = name.replace(['/', '\\'], "_");
    let path = std::path::Path::new(&st.cfg.server.firmware_dir).join(&safe);
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "file tidak ada").into_response(),
    }
}

fn xml_response(body: String, cookie: Option<&str>) -> Response {
    let mut resp = (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/xml; charset=utf-8")],
        body,
    )
        .into_response();
    if let Some(c) = cookie {
        // Session id dibuat dari token base64url, jadi selalu valid sebagai cookie.
        if let Ok(value) = format!("ACSSESSION={c}; Path=/; HttpOnly").parse() {
            resp.headers_mut().insert(header::SET_COOKIE, value);
        }
    }
    resp
}
fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

async fn handle(
    State(st): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    // Backpressure thundering herd: batasi request CWMP yang diproses bersamaan.
    // Sisanya antre (batas bisa diubah dari Pengaturan tanpa restart); lewat timeout -> 503.
    let st_limit = st.clone();
    let queue_timeout =
        std::time::Duration::from_secs(st.setting_i64("cwmp_queue_timeout_secs", 30).max(1) as u64);
    let _permit = match st
        .cwmp_limiter
        .acquire(
            move || {
                st_limit
                    .setting_i64("max_concurrent_cwmp_sessions", 128)
                    .max(1) as usize
            },
            queue_timeout,
        )
        .await
    {
        Some(p) => p,
        None => {
            let mut r = (StatusCode::SERVICE_UNAVAILABLE, "ACS sibuk, coba lagi").into_response();
            r.headers_mut().insert(
                header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("5"),
            );
            return r;
        }
    };
    // Auth CPE opsional
    if !st.cfg.auth.cpe_username.is_empty() {
        let ok = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(crypto::parse_basic_auth)
            .map(|(u, p)| {
                u == st.cfg.auth.cpe_username && crypto::ct_eq(&p, &st.cfg.auth.cpe_password)
            })
            .unwrap_or(false);
        if !ok {
            let mut r = (StatusCode::UNAUTHORIZED, "auth CPE dibutuhkan").into_response();
            r.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                axum::http::HeaderValue::from_static("Basic realm=\"acs\""),
            );
            return r;
        }
    }
    let ip = addr.ip().to_string();
    let cookie = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|c| {
            c.split(';')
                .find_map(|p| p.trim().strip_prefix("ACSSESSION="))
        })
        .map(|s| s.to_string());
    let text = String::from_utf8_lossy(&body).to_string();

    if text.trim().is_empty() {
        // CPE siap menerima RPC berikutnya
        if let Some(dev) = session_device(&st, cookie.as_deref(), &ip) {
            return dispatch_next(&st, &dev, &ip, cookie.as_deref());
        }
        return no_content();
    }
    let root = match soap::parse_xml(&text) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[satset-acs] CWMP XML tidak valid dari {ip}: {e}");
            return (StatusCode::BAD_REQUEST, "XML tidak valid").into_response();
        }
    };
    let Some((id, node)) = soap::soap_body(&root) else {
        return (StatusCode::BAD_REQUEST, "SOAP body kosong").into_response();
    };
    if node.name == "Inform" {
        let Some(inf) = soap::parse_inform(node) else {
            return (StatusCode::BAD_REQUEST, "Inform tidak valid").into_response();
        };
        let (_device_id, session_id) = on_inform(&st, &inf, &ip);
        return xml_response(soap::inform_response(&id), Some(&session_id));
    }
    // Respons RPC / Fault dari CPE
    let device_id = session_device(&st, cookie.as_deref(), &ip);
    if let Some(dev) = device_id {
        on_rpc_response(&st, &dev, &ip, node);
        return dispatch_next(&st, &dev, &ip, cookie.as_deref());
    }
    eprintln!(
        "[satset-acs] respons CWMP tanpa sesi dari {ip}: {}",
        node.name
    );
    no_content()
}
fn session_device(st: &Arc<AppState>, cookie: Option<&str>, ip: &str) -> Option<String> {
    if let Some(c) = cookie {
        if let Some(s) = util::lock(&st.sessions).get(c) {
            if now() - s.touched <= st.setting_i64("session_timeout_secs", 120) {
                return Some(s.device_id.clone());
            }
        }
    }
    util::lock(&st.inflight_ip).get(ip).map(|(d, _)| d.clone())
}

fn on_inform(st: &Arc<AppState>, inf: &soap::Inform, ip: &str) -> (String, String) {
    let device_id = if inf.oui.is_empty() {
        inf.serial.clone()
    } else {
        format!("{}-{}", inf.oui, inf.serial)
    };
    let data_model = if inf.params.iter().any(|(p, _, _)| p.starts_with("Device.")) {
        "tr181"
    } else {
        "tr098"
    };
    let model_guess = inf
        .params
        .iter()
        .find(|(p, _, _)| p.ends_with("DeviceInfo.ModelName"))
        .map(|(_, v, _)| v.clone())
        .unwrap_or_else(|| inf.product_class.clone());
    let vendor = st.match_vendor(&inf.oui, &inf.manufacturer, &model_guess, data_model);
    let (was_offline, is_new, last_full) = {
        let c = st.db.lock();
        match c.query_row(
            "SELECT online,last_full_refresh FROM devices WHERE id=?1",
            params![device_id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
        ) {
            Ok((online, lf)) => (online == 0, false, lf),
            Err(_) => (false, true, None),
        }
    };
    {
        let c = st.db.lock();
        let _ = c.execute("INSERT INTO devices(id,oui,manufacturer,model,product_class,serial,data_model,vendor_id,first_seen,last_inform,last_ip,online)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10,1)
            ON CONFLICT(id) DO UPDATE SET oui=?2,manufacturer=?3,model=?4,product_class=?5,data_model=?7,vendor_id=?8,last_inform=?9,last_ip=?10,online=1",
            params![device_id, inf.oui, inf.manufacturer, model_guess, inf.product_class, inf.serial, data_model, vendor, now(), ip]);
    }
    store_params(st, &device_id, &inf.params, None);
    // ConnectionRequestURL/user/pass + periodic dari Inform
    {
        let c = st.db.lock();
        for (path, value, _) in &inf.params {
            if path.ends_with("ManagementServer.ConnectionRequestURL") {
                let _ = c.execute(
                    "UPDATE devices SET conn_req_url=?2 WHERE id=?1",
                    params![device_id, value],
                );
            } else if path.ends_with("ManagementServer.ConnectionRequestUsername")
                && !value.is_empty()
            {
                let _ = c.execute(
                    "UPDATE devices SET conn_req_user=?2 WHERE id=?1",
                    params![device_id, value],
                );
            } else if path.ends_with("ManagementServer.PeriodicInformInterval") {
                if let Ok(n) = value.parse::<i64>() {
                    let _ = c.execute(
                        "UPDATE devices SET periodic_interval=?2 WHERE id=?1",
                        params![device_id, n],
                    );
                }
            }
        }
    }
    let session_id = crypto::random_token(16);
    util::lock(&st.sessions).insert(
        session_id.clone(),
        Session {
            device_id: device_id.clone(),
            task_id: None,
            touched: now(),
        },
    );
    integrations::webhook(
        st,
        "inform",
        json!({"device_id": device_id, "events": inf.events,
        "manufacturer": inf.manufacturer, "model": model_guess, "serial": inf.serial}),
    );
    if was_offline {
        integrations::webhook(st, "device_online", json!({"device_id": device_id}));
    }
    apply_presets_and_bulk(st, &device_id, inf);
    maybe_sync_connection_request(st, &device_id, data_model);
    let manual_pending = {
        let c = st.db.lock();
        c.query_row(
            "SELECT COUNT(*) FROM tasks WHERE device_id=?1 AND status='pending'
            AND source IN ('manual-refresh','detail-refresh')",
            params![device_id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
            > 0
    };
    if st.setting_bool("auto_refresh", true) && !manual_pending {
        // Tiering: Periodic biasa hanya core (7 path F670L). Standard saat device baru,
        // BOOT/BOOTSTRAP, VALUE CHANGE, atau standard terakhir sudah kedaluwarsa.
        let events = inf.events.join(" ").to_ascii_uppercase();
        let standard_due = last_full
            .map(|lf| now() - lf >= st.setting_i64("standard_refresh_interval_secs", 21600))
            .unwrap_or(true);
        let mode =
            if is_new || standard_due || events.contains("BOOT") || events.contains("VALUE CHANGE")
            {
                "standard"
            } else {
                "core"
            };
        queue_refresh_mode(st, &device_id, mode, "auto-refresh");
    }
    if st.setting_bool("discovery", false) {
        let root = if data_model == "tr181" {
            "Device."
        } else {
            "InternetGatewayDevice."
        };
        let done = {
            let c = st.db.lock();
            c.query_row(
                "SELECT COUNT(*) FROM applied WHERE kind='discovery' AND device_id=?1",
                params![device_id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
                > 0
        };
        if !done {
            st.db.enqueue_task(
                &device_id,
                "getParameterNames",
                &json!({"kind":"get_names","path":root,"next_level":false}),
                0,
                "discovery",
            );
            let c = st.db.lock();
            let _ = c.execute("INSERT OR REPLACE INTO applied(kind,doc_id,device_id,hash,applied_at) VALUES('discovery','',?1,'',?2)",
                params![device_id, now()]);
        }
    }
    (device_id, session_id)
}

fn next_task(st: &Arc<AppState>, device_id: &str) -> Option<(i64, String, Value)> {
    let c = st.db.lock();
    c.query_row(
        "SELECT id,name,payload FROM tasks WHERE device_id=?1 AND status='pending'
        ORDER BY priority DESC,id ASC LIMIT 1",
        params![device_id],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                serde_json::from_str::<Value>(&r.get::<_, String>(2)?).unwrap_or(json!({})),
            ))
        },
    )
    .ok()
}

fn dispatch_next(st: &Arc<AppState>, device_id: &str, ip: &str, cookie: Option<&str>) -> Response {
    let Some((task_id, _name, payload)) = next_task(st, device_id) else {
        return no_content();
    };
    let id = task_id.to_string();
    let kind = payload["kind"].as_str().unwrap_or("");
    let xml = match kind {
        "get" => {
            let paths: Vec<String> = payload["items"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|i| i["path"].as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            if paths.is_empty() {
                finish_task(st, task_id, "done", "", "{}");
                return dispatch_next(st, device_id, ip, cookie);
            }
            soap::get_parameter_values(&id, &paths)
        }
        "set" => {
            let values: Vec<(String, String, String)> = payload["values"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| {
                            let arr = v.as_array()?;
                            Some((
                                arr.first()?.as_str()?.into(),
                                arr.get(1).map(value_to_string).unwrap_or_default(),
                                arr.get(2)
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("xsd:string")
                                    .into(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            soap::set_parameter_values(&id, &values)
        }
        "add" => soap::add_object(&id, payload["object"].as_str().unwrap_or("")),
        "delete" => soap::delete_object(&id, payload["object"].as_str().unwrap_or("")),
        "reboot" => soap::reboot(&id),
        "factory_reset" => soap::factory_reset(&id),
        "download" => soap::download(
            &id,
            payload["url"].as_str().unwrap_or(""),
            payload["file_type"]
                .as_str()
                .unwrap_or("1 Firmware Upgrade Image"),
            payload["file_name"].as_str().unwrap_or(""),
            payload["username"].as_str().unwrap_or(""),
            payload["password"].as_str().unwrap_or(""),
        ),
        "get_names" => soap::get_parameter_names(
            &id,
            payload["path"].as_str().unwrap_or(""),
            payload["next_level"].as_bool().unwrap_or(false),
        ),
        _ => {
            finish_task(
                st,
                task_id,
                "fault",
                &format!("kind task tidak dikenal: {kind}"),
                "{}",
            );
            return dispatch_next(st, device_id, ip, cookie);
        }
    };
    {
        let c = st.db.lock();
        let _ = c.execute(
            "UPDATE tasks SET status='sent',updated_at=?2 WHERE id=?1",
            params![task_id, now()],
        );
    }
    util::lock(&st.inflight_ip).insert(ip.to_string(), (device_id.to_string(), task_id));
    if let Some(c) = cookie {
        if let Some(s) = util::lock(&st.sessions).get_mut(c) {
            s.task_id = Some(task_id);
            s.touched = now();
        }
    }
    xml_response(xml, cookie)
}
pub fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => {
            if *b {
                "1".into()
            } else {
                "0".into()
            }
        }
        other => other.to_string(),
    }
}
fn finish_task(st: &Arc<AppState>, task_id: i64, status: &str, error: &str, result: &str) {
    let c = st.db.lock();
    // Payload task selesai dibersihkan: batch refresh 35 path tidak perlu
    // disimpan selamanya (hemat disk besar pada 2.000 ONU).
    let _ = c.execute("UPDATE tasks SET status=?2,error=?3,result=?4,updated_at=?5,
        payload=CASE WHEN ?2='done' AND name='getParameterValues' THEN '{}' ELSE payload END WHERE id=?1",
        params![task_id, status, error, result, now()]);
}

fn inflight_task(st: &Arc<AppState>, device_id: &str, ip: &str) -> Option<(i64, Value)> {
    if let Some((dev, tid)) = util::lock(&st.inflight_ip).get(ip).cloned() {
        if dev == device_id {
            let c = st.db.lock();
            if let Ok(p) = c.query_row(
                "SELECT payload FROM tasks WHERE id=?1 AND status='sent'",
                params![tid],
                |r| r.get::<_, String>(0),
            ) {
                return Some((tid, serde_json::from_str(&p).unwrap_or(json!({}))));
            }
        }
    }
    let c = st.db.lock();
    c.query_row("SELECT id,payload FROM tasks WHERE device_id=?1 AND status='sent' ORDER BY id DESC LIMIT 1",
        params![device_id], |r| Ok((r.get::<_, i64>(0)?,
            serde_json::from_str::<Value>(&r.get::<_, String>(1)?).unwrap_or(json!({})))))
        .ok()
}

fn on_rpc_response(st: &Arc<AppState>, device_id: &str, ip: &str, node: &Node) {
    let Some((task_id, payload)) = inflight_task(st, device_id, ip) else {
        return;
    };
    util::lock(&st.inflight_ip).remove(ip);
    if let Some(fault) = soap::parse_fault(node) {
        {
            let c = st.db.lock();
            let _ = c.execute("INSERT INTO faults(device_id,task_id,code,message,created_at) VALUES(?1,?2,?3,?4,?5)",
                params![device_id, task_id, fault.code, fault.message, now()]);
        }
        finish_task(
            st,
            task_id,
            "fault",
            &format!("{} {}", fault.code, fault.message),
            "{}",
        );
        integrations::webhook(
            st,
            "fault",
            json!({"device_id": device_id, "code": fault.code, "message": fault.message}),
        );
        // Operasi WAN menangani fault-nya sendiri (probe fault = instance
        // tidak ada, bukan path buruk): jangan masuk anti-fault/blacklist.
        let handled = crate::wan::on_task_result(
            st,
            device_id,
            &payload,
            &Err(format!("{} {}", fault.code, fault.message)),
        );
        if !handled && payload["kind"].as_str() == Some("get") {
            anti_fault(st, device_id, &payload, &fault.code);
        }
        return;
    }
    let kind = payload["kind"].as_str().unwrap_or("");
    let mut result = json!({});
    match node.name.as_str() {
        "GetParameterValuesResponse" => {
            if let Some(list) = node.child("ParameterList") {
                let params_list = soap::parse_param_list(list);
                let items = payload["items"].as_array().cloned().unwrap_or_default();
                store_params(st, device_id, &params_list, Some(&items));
                // Nilai sudah tersimpan di tabel params; result cukup ringkasan (hemat disk).
                result = json!({"count": params_list.len()});
            }
        }
        "GetParameterNamesResponse" => {
            if let Some(list) = node.child("ParameterList") {
                let mut stored = Vec::new();
                for info in list.children_named("ParameterInfoStruct") {
                    if let Some(name) = info.child("Name") {
                        let writable = info
                            .child("Writable")
                            .map(|w| w.text_trim().to_string())
                            .unwrap_or_default();
                        stored.push((
                            name.text_trim().to_string(),
                            writable,
                            "xsd:string".to_string(),
                        ));
                    }
                }
                store_params(st, device_id, &stored, None);
                result = json!({"count": stored.len()});
            }
        }
        "AddObjectResponse" => {
            result = json!({"instance": node.child("InstanceNumber").map(|n| n.text_trim().to_string())});
        }
        "DownloadResponse" | "SetParameterValuesResponse" => {
            result = json!({"status": node.child("Status").map(|n| n.text_trim().to_string())});
        }
        _ => {}
    }
    let _ = kind;
    finish_task(st, task_id, "done", "", &result.to_string());
    crate::wan::on_task_result(st, device_id, &payload, &Ok(result));
}

/// Inti anti-fault: batch >1 dibelah dua; item tunggal yang fault diblacklist
/// dan alternatif berikutnya dicoba. Batch berikutnya otomatis bersih.
fn anti_fault(st: &Arc<AppState>, device_id: &str, payload: &Value, code: &str) {
    let items = payload["items"].as_array().cloned().unwrap_or_default();
    if items.len() > 1 {
        let mid = items.len() / 2;
        for half in [&items[..mid], &items[mid..]] {
            st.db.enqueue_task(
                device_id,
                "getParameterValues",
                &json!({"kind":"get","items":half}),
                2,
                "anti-fault-split",
            );
        }
        return;
    }
    if items.len() == 1 {
        let item = &items[0];
        let path = item["path"].as_str().unwrap_or("");
        {
            let c = st.db.lock();
            let _ = c.execute("INSERT OR REPLACE INTO blacklist(device_id,path,reason,created_at) VALUES(?1,?2,?3,?4)",
                params![device_id, path, format!("fault {code}"), now()]);
        }
        let alts = item["alternatives"].as_array().cloned().unwrap_or_default();
        if let Some(next) = alts.first().and_then(|v| v.as_str()) {
            let mut new_item = item.clone();
            new_item["path"] = json!(next);
            new_item["alternatives"] = json!(alts[1..].to_vec());
            st.db.enqueue_task(
                device_id,
                "getParameterValues",
                &json!({"kind":"get","items":[new_item]}),
                2,
                "anti-fault-alt",
            );
        }
    }
}

// ---------- Presets / bulk / sync saat Inform ----------
