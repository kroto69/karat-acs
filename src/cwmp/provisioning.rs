//! Provisioning deklaratif saat Inform: preset, bulk rule, custom action, dan
//! sinkronisasi Connection Request. Tidak ada engine script bebas di sini.

use super::refresh::jittered_interval;
use crate::db::{self, now};
use crate::registry;
use crate::soap::{self};
use crate::{crypto, AppState};
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::Arc;

fn declarative_docs(st: &Arc<AppState>, collection: &str) -> Vec<(String, Value)> {
    let c = st.db.lock();
    let rows: Vec<(String, String)> = db::collect_rows(
        &c,
        "SELECT id,json FROM docs WHERE collection=?1 AND enabled=1",
        &[&collection],
        |r| Ok((r.get(0)?, r.get(1)?)),
    );
    rows.into_iter()
        .map(|(id, raw)| (id, serde_json::from_str(&raw).unwrap_or(json!({}))))
        .collect()
}
fn already_applied(
    st: &Arc<AppState>,
    kind: &str,
    doc_id: &str,
    device_id: &str,
    hash: &str,
) -> bool {
    let c = st.db.lock();
    c.query_row(
        "SELECT hash FROM applied WHERE kind=?1 AND doc_id=?2 AND device_id=?3",
        params![kind, doc_id, device_id],
        |r| r.get::<_, String>(0),
    )
    .map(|h| h == hash)
    .unwrap_or(false)
}
fn mark_applied(st: &Arc<AppState>, kind: &str, doc_id: &str, device_id: &str, hash: &str) {
    let c = st.db.lock();
    let _ = c.execute("INSERT OR REPLACE INTO applied(kind,doc_id,device_id,hash,applied_at) VALUES(?1,?2,?3,?4,?5)",
        params![kind, doc_id, device_id, hash, now()]);
}

pub(super) fn apply_presets_and_bulk(st: &Arc<AppState>, device_id: &str, inf: &soap::Inform) {
    let dev = db::get_device(&st.db, device_id).unwrap_or(json!({}));
    for (id, preset) in declarative_docs(st, "presets") {
        let pre = &preset["precondition"];
        let mut ok = true;
        if let Some(m) = pre["manufacturer"].as_str() {
            ok &= registry::glob_match(m, &inf.manufacturer);
        }
        if let Some(m) = pre["model"].as_str() {
            ok &= registry::glob_match(m, dev["model"].as_str().unwrap_or(""));
        }
        if let Some(v) = pre["vendor_id"].as_str() {
            ok &= dev["vendor_id"].as_str() == Some(v);
        }
        if let Some(t) = pre["tag"].as_str() {
            ok &= dev["tags"]
                .as_array()
                .map(|a| a.iter().any(|x| x.as_str() == Some(t)))
                .unwrap_or(false);
        }
        if !ok {
            continue;
        }
        let hash = crypto::sha256_hex(preset.to_string().as_bytes());
        if already_applied(st, "preset", &id, device_id, &hash) {
            continue;
        }
        enqueue_actions(
            st,
            device_id,
            preset["actions"].as_array().cloned().unwrap_or_default(),
            "preset",
        );
        mark_applied(st, "preset", &id, device_id, &hash);
        st.db.audit(
            "system",
            "preset_apply",
            &format!("preset {id} -> {device_id}"),
        );
    }
    for (id, rule) in declarative_docs(st, "bulk_rules") {
        if rule["auto_apply"].as_bool() != Some(true) {
            continue;
        }
        if !bulk_target_match(&rule, &dev) {
            continue;
        }
        let hash = crypto::sha256_hex(rule.to_string().as_bytes());
        if already_applied(st, "bulk", &id, device_id, &hash) {
            continue;
        }
        if let Some(task) = bulk_task_for(st, &rule, &dev) {
            st.db
                .enqueue_task(device_id, "setParameterValues", &task, 8, "bulk-auto");
            mark_applied(st, "bulk", &id, device_id, &hash);
            st.db.audit(
                "system",
                "bulk_auto_apply",
                &format!("rule {id} -> {device_id}"),
            );
        }
    }
}
pub fn bulk_target_match(rule: &Value, dev: &Value) -> bool {
    match rule["filter"]["scope"].as_str().unwrap_or("all") {
        "online" => dev["online"].as_bool().unwrap_or(false),
        "vendor" => dev["vendor_id"].as_str() == rule["filter"]["vendor_id"].as_str(),
        _ => true,
    }
}
/// Terjemahkan aturan bulk deklaratif jadi task set, pakai path dari registry device.
pub fn bulk_task_for(st: &Arc<AppState>, rule: &Value, dev: &Value) -> Option<Value> {
    let vendor = dev["vendor_id"].as_str().unwrap_or("generic-tr098");
    let defs = st.effective_parameters(vendor);
    let path_of = |key: &str| {
        defs.iter()
            .find(|d| d.key == key && d.enabled)
            .map(|d| d.path_template.replace("{i}", "1"))
    };
    let root = if dev["data_model"].as_str() == Some("tr181") {
        "Device"
    } else {
        "InternetGatewayDevice"
    };
    let values: Vec<Value> = match rule["kind"].as_str().unwrap_or("") {
        "acs_url" => vec![json!([
            path_of("acs_url")?,
            rule["url"].as_str()?,
            "xsd:string"
        ])],
        "periodic" => vec![
            json!([path_of("periodic_enable")?, "1", "xsd:boolean"]),
            json!([
                path_of("periodic_interval")?,
                jittered_interval(
                    rule["interval"].as_i64().unwrap_or(300),
                    st.setting_i64("periodic_jitter_percent", 20),
                    dev["_id"].as_str().unwrap_or("")
                )
                .to_string(),
                "xsd:unsignedInt"
            ]),
        ],
        "ntp" => vec![json!([
            path_of("ntp_server")?,
            rule["server"].as_str().unwrap_or("id.pool.ntp.org"),
            "xsd:string"
        ])],
        "superuser" => {
            let p = path_of("admin_password")?;
            vec![json!([p, rule["password"].as_str()?, "xsd:string"])]
        }
        "connreq_sync" => vec![
            json!([
                format!("{root}.ManagementServer.ConnectionRequestUsername"),
                st.cfg.acs.connection_request_username,
                "xsd:string"
            ]),
            json!([
                format!("{root}.ManagementServer.ConnectionRequestPassword"),
                st.cfg.acs.connection_request_password,
                "xsd:string"
            ]),
        ],
        _ => return None,
    };
    Some(json!({"kind":"set","values":values}))
}
pub fn enqueue_actions(st: &Arc<AppState>, device_id: &str, actions: Vec<Value>, source: &str) {
    for a in actions {
        match a["type"].as_str().unwrap_or("") {
            "set" => {
                let values = a["values"].clone();
                st.db.enqueue_task(
                    device_id,
                    "setParameterValues",
                    &json!({"kind":"set","values":values}),
                    8,
                    source,
                );
            }
            "get" => {
                let items: Vec<Value> = a["paths"].as_array().map(|ps| ps.iter().filter_map(|p| {
                    p.as_str().map(|path| json!({"logical":format!("custom:{path}"),"key":"custom","path":path,"alternatives":[],"transform":"none"}))
                }).collect()).unwrap_or_default();
                if !items.is_empty() {
                    st.db.enqueue_task(
                        device_id,
                        "getParameterValues",
                        &json!({"kind":"get","items":items}),
                        8,
                        source,
                    );
                }
            }
            "reboot" => {
                st.db
                    .enqueue_task(device_id, "reboot", &json!({"kind":"reboot"}), 8, source);
            }
            "add" => {
                st.db.enqueue_task(
                    device_id,
                    "addObject",
                    &json!({"kind":"add","object":a["object"].as_str().unwrap_or("")}),
                    8,
                    source,
                );
            }
            "delete" => {
                st.db.enqueue_task(
                    device_id,
                    "deleteObject",
                    &json!({"kind":"delete","object":a["object"].as_str().unwrap_or("")}),
                    8,
                    source,
                );
            }
            _ => {}
        }
    }
}
pub(super) fn maybe_sync_connection_request(st: &Arc<AppState>, device_id: &str, data_model: &str) {
    if !st.cfg.acs.sync_connection_request {
        return;
    }
    let root = if data_model == "tr181" {
        "Device"
    } else {
        "InternetGatewayDevice"
    };
    let interval = jittered_interval(
        st.setting_i64("periodic_inform_interval", 300),
        st.setting_i64("periodic_jitter_percent", 20),
        device_id,
    );
    let mut values = vec![
        json!([
            format!("{root}.ManagementServer.PeriodicInformEnable"),
            "1",
            "xsd:boolean"
        ]),
        json!([
            format!("{root}.ManagementServer.PeriodicInformInterval"),
            interval.to_string(),
            "xsd:unsignedInt"
        ]),
    ];
    if !st.cfg.acs.connection_request_username.is_empty() {
        values.push(json!([
            format!("{root}.ManagementServer.ConnectionRequestUsername"),
            st.cfg.acs.connection_request_username,
            "xsd:string"
        ]));
        values.push(json!([
            format!("{root}.ManagementServer.ConnectionRequestPassword"),
            st.cfg.acs.connection_request_password,
            "xsd:string"
        ]));
        let c = st.db.lock();
        let _ = c.execute(
            "UPDATE devices SET conn_req_user=?2,conn_req_pass=?3 WHERE id=?1",
            params![
                device_id,
                st.cfg.acs.connection_request_username,
                st.cfg.acs.connection_request_password
            ],
        );
    }
    let hash = crypto::sha256_hex(json!(values).to_string().as_bytes());
    if already_applied(st, "connreq_sync", "", device_id, &hash) {
        return;
    }
    st.db.enqueue_task(
        device_id,
        "setParameterValues",
        &json!({"kind":"set","values":values}),
        9,
        "connreq-sync",
    );
    mark_applied(st, "connreq_sync", "", device_id, &hash);
}
