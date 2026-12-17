//! NBI kompatibel GenieACS di :7557 (termasuk task download — celah Rust-ACS ditutup).
//!
//! Modul ini menerjemahkan bentuk device/query/task GenieACS ke model internal
//! SatSet. Ia tidak memiliki logika CWMP sendiri; task diteruskan ke antrean
//! yang dieksekusi `cwmp` saat CPE membuka sesi.
//!
//! File ini berisi route, auth API key, bentuk device GenieACS, dan query
//! Mongo-style. Handler device/task ada di `devices`; resource lain di
//! `resources`.

mod devices;
mod resources;

pub use devices::task_payload;
pub use resources::{docs_json, put_doc_db, tasks_json};

use crate::db::{self};
use crate::{crypto, AppState};
use crate::{expr, registry};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use devices::{create_task, delete_device, get_device, list_devices};
use resources::{
    add_tag, delete_doc, delete_file, delete_task, download_file, list_docs, list_faults,
    list_files, list_tags, list_tasks, put_doc, remove_tag, upload_file,
};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/devices", get(list_devices))
        .route("/devices/{id}", get(get_device).delete(delete_device))
        .route("/devices/{id}/tasks", post(create_task))
        .route("/tasks", get(list_tasks))
        .route("/tasks/{id}", delete(delete_task))
        .route("/faults", get(list_faults))
        .route("/presets", get(|s, q| list_docs(s, q, "presets")))
        .route(
            "/presets/{id}",
            put(|s, p, b| put_doc(s, p, b, "presets")).delete(|s, p| delete_doc(s, p, "presets")),
        )
        .route("/provisions", get(|s, q| list_docs(s, q, "provisions")))
        .route(
            "/provisions/{id}",
            put(|s, p, b| put_doc(s, p, b, "provisions"))
                .delete(|s, p| delete_doc(s, p, "provisions")),
        )
        .route(
            "/virtual_parameters",
            get(|s, q| list_docs(s, q, "virtual_parameters")),
        )
        .route(
            "/virtual_parameters/{id}",
            put(|s, p, b| put_doc(s, p, b, "virtual_parameters"))
                .delete(|s, p| delete_doc(s, p, "virtual_parameters")),
        )
        .route("/files", get(list_files))
        .route(
            "/files/{name}",
            put(upload_file).get(download_file).delete(delete_file),
        )
        .route("/tags", get(list_tags))
        .route("/devices/{id}/tags/{tag}", post(add_tag).delete(remove_tag))
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            nbi_auth_mw,
        ))
        .with_state(state)
}

async fn nbi_auth_mw(
    State(st): State<Arc<AppState>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if req.uri().path() == "/healthz" || authorized(&st, req.headers()) {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"API key NBI salah/kosong"})),
        )
            .into_response()
    }
}
fn authorized(st: &AppState, headers: &HeaderMap) -> bool {
    if st.cfg.auth.nbi_api_key.is_empty() {
        return true;
    }
    let key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .or_else(|| {
            headers
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
        });
    key.map(|k| crypto::ct_eq(k, &st.cfg.auth.nbi_api_key))
        .unwrap_or(false)
}
pub(super) fn guard(st: &AppState, headers: &HeaderMap) -> Option<Response> {
    if authorized(st, headers) {
        None
    } else {
        Some(
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error":"API key NBI salah/kosong"})),
            )
                .into_response(),
        )
    }
}

/// Bentuk device ala GenieACS: _id, DeviceID, parameter bersarang {_value}.
pub fn genieacs_device(st: &Arc<AppState>, dev: &Value) -> Value {
    let id = dev["_id"].as_str().unwrap_or("");
    let mut out = Map::new();
    out.insert("_id".into(), json!(id));
    out.insert(
        "DeviceID".into(),
        json!({
            "Manufacturer": dev["manufacturer"], "OUI": dev["oui"],
            "ProductClass": dev["product_class"], "SerialNumber": dev["serial"],
        }),
    );
    out.insert("_lastInform".into(), dev["last_inform"].clone());
    out.insert("_registered".into(), dev["first_seen"].clone());
    out.insert("_tags".into(), dev["tags"].clone());
    out.insert("_vendor".into(), dev["vendor_id"].clone());
    out.insert("_rxDbm".into(), dev["rx_dbm"].clone());
    out.insert("_txDbm".into(), dev["tx_dbm"].clone());
    for (path, value, _t, updated) in db::device_params(&st.db, id) {
        insert_nested(
            &mut out,
            &path,
            json!({"_value": value, "_timestamp": updated * 1000}),
        );
    }
    // Virtual parameters: bentuk lama paths[] atau ekspresi aman.
    let vp_obj = virtual_parameters_for(st, dev, id);
    if !vp_obj.is_empty() {
        out.insert("VirtualParameters".into(), Value::Object(vp_obj));
    }
    Value::Object(out)
}

/// Definisi virtual parameter aktif: nama -> dokumen JSON.
fn vp_defs(st: &Arc<AppState>) -> Vec<(String, Value)> {
    let c = st.db.lock();
    db::collect_rows(
        &c,
        "SELECT id,json FROM docs WHERE collection='virtual_parameters' AND enabled=1",
        &[],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )
    .into_iter()
    .map(|(id, raw)| {
        let def: Value = serde_json::from_str(&raw).unwrap_or(json!({}));
        let name = def["name"].as_str().unwrap_or(&id).to_string();
        (name, def)
    })
    .collect()
}

/// Lingkungan variabel ekspresi: key parameter registry -> nilai efektif
/// device (instance pertama yang ada, sudah kena transform). Parameter yang
/// belum pernah terbaca tidak masuk env sehingga terbaca sebagai null.
/// Tidak ada fetch CWMP baru: hanya nilai yang sudah tersimpan.
fn expression_env(
    st: &Arc<AppState>,
    dev: &Value,
    id: &str,
) -> (HashMap<String, Value>, HashMap<String, String>) {
    let vendor = dev["vendor_id"].as_str().unwrap_or("generic-tr098");
    let params_map: HashMap<String, String> = db::device_params(&st.db, id)
        .into_iter()
        .map(|(p, v, _, _)| (p, v))
        .collect();
    let mut env = HashMap::new();
    for def in st.effective_parameters(vendor).iter().filter(|d| d.enabled) {
        if env.contains_key(&def.key) {
            continue;
        }
        for inst in &def.instances {
            let mut paths = vec![def.path_template.replace("{i}", &inst.to_string())];
            paths.extend(
                def.alternatives
                    .iter()
                    .map(|a| a.replace("{i}", &inst.to_string())),
            );
            if let Some(raw) = paths.iter().find_map(|p| params_map.get(p)) {
                if raw.trim().is_empty() {
                    continue;
                }
                let value = if def.transform != "none" {
                    registry::apply_transform(&def.transform, raw)
                        .and_then(|v| {
                            if def.key.contains("power") {
                                registry::sanitize_dbm(v)
                            } else {
                                Some(v)
                            }
                        })
                        .map(|v| json!(v))
                } else if def.datatype.contains("int") || def.datatype.contains("long") {
                    raw.trim().parse::<f64>().ok().map(|v| json!(v))
                } else if def.datatype.contains("boolean") {
                    Some(json!(matches!(raw.trim(), "1" | "true" | "True")))
                } else {
                    Some(json!(raw))
                };
                if let Some(v) = value {
                    env.insert(def.key.clone(), v);
                    break;
                }
            }
        }
    }
    (env, params_map)
}

/// Hitung satu VP; rujukan ke VP lain didukung dengan deteksi siklus dan
/// batas kedalaman expr::MAX_VP_DEPTH. Siklus/terlalu dalam -> null.
/// Key parameter registry menang bila nama VP sama dengan key parameter.
fn resolve_vp(
    name: &str,
    defs: &HashMap<String, Value>,
    env: &HashMap<String, Value>,
    params_map: &HashMap<String, String>,
    stack: &mut Vec<String>,
) -> Option<Value> {
    if stack.iter().any(|n| n == name) || stack.len() >= expr::MAX_VP_DEPTH {
        return Some(Value::Null);
    }
    let def = defs.get(name)?;
    stack.push(name.to_string());
    let result = if let Some(src) = def["expression"].as_str() {
        // expression menang atas paths bila keduanya ada.
        match expr::parse(src) {
            Ok(ast) => {
                let mut vars = Vec::new();
                expr::variables(&ast, &mut vars);
                let mut local = env.clone();
                for var in vars {
                    if !local.contains_key(&var) && defs.contains_key(&var) {
                        if let Some(v) = resolve_vp(&var, defs, env, params_map, stack) {
                            local.insert(var, v);
                        }
                    }
                }
                Some(expr::eval(&ast, &local))
            }
            Err(_) => Some(Value::Null), // dokumen lama/rusak tidak menjatuhkan NBI
        }
    } else if let Some(paths) = def["paths"].as_array() {
        paths
            .iter()
            .find_map(|p| p.as_str().and_then(|path| params_map.get(path)))
            .map(|v| json!(v))
    } else {
        None
    };
    stack.pop();
    result
}

/// Semua virtual parameter satu device dalam bentuk GenieACS
/// `VirtualParameters.<name>._value`.
pub fn virtual_parameters_for(st: &Arc<AppState>, dev: &Value, id: &str) -> Map<String, Value> {
    let defs: HashMap<String, Value> = vp_defs(st).into_iter().collect();
    let mut out = Map::new();
    if defs.is_empty() {
        return out;
    }
    let (env, params_map) = expression_env(st, dev, id);
    for name in defs.keys() {
        let mut stack = Vec::new();
        if let Some(v) = resolve_vp(name, &defs, &env, &params_map, &mut stack) {
            out.insert(name.clone(), json!({ "_value": v }));
        }
    }
    out
}

/// Validasi dokumen VP saat simpan: ekspresi harus parse, dan rujukan antar
/// VP tidak boleh membentuk siklus. Dokumen lama paths[] selalu lolos.
pub fn validate_virtual_parameter(
    st: &Arc<AppState>,
    id: &str,
    body: &Value,
) -> Result<(), String> {
    let Some(src) = body["expression"].as_str() else {
        if body.get("expression").is_some() {
            return Err("field expression harus berupa teks".into());
        }
        return Ok(());
    };
    let ast = expr::parse(src).map_err(|e| format!("ekspresi tidak valid: {e}"))?;
    let name = body["name"].as_str().unwrap_or(id).to_string();
    let mut defs: HashMap<String, Value> = vp_defs(st).into_iter().collect();
    defs.insert(name.clone(), body.clone());
    // DFS dari VP ini mengikuti rujukan VP lain.
    fn visit(
        name: &str,
        defs: &HashMap<String, Value>,
        stack: &mut Vec<String>,
    ) -> Result<(), String> {
        if stack.iter().any(|n| n == name) {
            return Err(format!(
                "rujukan virtual parameter membentuk siklus: {} -> {name}",
                stack.join(" -> ")
            ));
        }
        if stack.len() >= expr::MAX_VP_DEPTH {
            return Err(format!(
                "rantai rujukan virtual parameter terlalu dalam (maks {})",
                expr::MAX_VP_DEPTH
            ));
        }
        let Some(def) = defs.get(name) else {
            return Ok(());
        };
        let Some(src) = def["expression"].as_str() else {
            return Ok(());
        };
        let Ok(ast) = expr::parse(src) else {
            return Ok(());
        };
        let mut vars = Vec::new();
        expr::variables(&ast, &mut vars);
        stack.push(name.to_string());
        for var in vars {
            if defs.contains_key(&var) {
                visit(&var, defs, stack)?;
            }
        }
        stack.pop();
        Ok(())
    }
    let _ = ast;
    visit(&name, &defs, &mut Vec::new())
}

/// Pratinjau ekspresi terhadap satu device (atau env kosong bila tanpa device).
pub fn preview_expression(
    st: &Arc<AppState>,
    device_id: Option<&str>,
    src: &str,
) -> Result<Value, String> {
    let ast = expr::parse(src).map_err(|e| format!("ekspresi tidak valid: {e}"))?;
    let Some(id) = device_id.filter(|s| !s.is_empty()) else {
        return Ok(expr::eval(&ast, &HashMap::new()));
    };
    let dev = db::get_device(&st.db, id).ok_or("device tidak ditemukan")?;
    let (env, params_map) = expression_env(st, &dev, id);
    let defs: HashMap<String, Value> = vp_defs(st).into_iter().collect();
    let mut vars = Vec::new();
    expr::variables(&ast, &mut vars);
    let mut local = env.clone();
    for var in vars {
        if !local.contains_key(&var) && defs.contains_key(&var) {
            let mut stack = Vec::new();
            if let Some(v) = resolve_vp(&var, &defs, &env, &params_map, &mut stack) {
                local.insert(var, v);
            }
        }
    }
    Ok(expr::eval(&ast, &local))
}

pub(super) fn insert_nested(map: &mut Map<String, Value>, path: &str, leaf: Value) {
    let parts: Vec<&str> = path.split('.').collect();
    fn rec(map: &mut Map<String, Value>, parts: &[&str], leaf: Value) {
        if parts.len() == 1 {
            map.insert(parts[0].to_string(), leaf);
            return;
        }
        let entry = map.entry(parts[0].to_string()).or_insert_with(|| json!({}));
        if !entry.is_object() {
            *entry = json!({});
        }
        if let Some(entry) = entry.as_object_mut() {
            rec(entry, &parts[1..], leaf);
        }
    }
    rec(map, &parts, leaf);
}

/// Query Mongo-style sederhana: equality, $exists, $ne, $in, $gt/$lt pada field datar.
pub fn match_query(dev: &Value, flat: &HashMap<String, Value>, query: &Value) -> bool {
    let Some(obj) = query.as_object() else {
        return true;
    };
    for (key, cond) in obj {
        let actual = flat.get(key).cloned().or_else(|| match key.as_str() {
            "_id" => Some(dev["_id"].clone()),
            "DeviceID.SerialNumber" => Some(dev["serial"].clone()),
            "DeviceID.Manufacturer" => Some(dev["manufacturer"].clone()),
            "DeviceID.OUI" => Some(dev["oui"].clone()),
            "DeviceID.ProductClass" => Some(dev["product_class"].clone()),
            "_tags" => Some(dev["tags"].clone()),
            _ => None,
        });
        if let Some(cond_obj) = cond.as_object() {
            for (op, operand) in cond_obj {
                let ok = match op.as_str() {
                    "$exists" => {
                        actual.as_ref().map(|v| !v.is_null()).unwrap_or(false)
                            == operand.as_bool().unwrap_or(true)
                    }
                    "$ne" => actual.as_ref() != Some(operand),
                    "$in" => operand
                        .as_array()
                        .map(|a| actual.as_ref().map(|v| a.contains(v)).unwrap_or(false))
                        .unwrap_or(false),
                    "$gt" => cmp_num(&actual, operand).map(|c| c > 0).unwrap_or(false),
                    "$lt" => cmp_num(&actual, operand).map(|c| c < 0).unwrap_or(false),
                    "$gte" => cmp_num(&actual, operand).map(|c| c >= 0).unwrap_or(false),
                    "$lte" => cmp_num(&actual, operand).map(|c| c <= 0).unwrap_or(false),
                    _ => true,
                };
                if !ok {
                    return false;
                }
            }
        } else {
            // nilai parameter GenieACS berbentuk {_value: ...}
            let actual_val = match &actual {
                Some(Value::Object(o)) => o.get("_value").cloned(),
                other => other.clone(),
            };
            if actual_val.as_ref() != Some(cond) {
                return false;
            }
        }
    }
    true
}
fn cmp_num(actual: &Option<Value>, operand: &Value) -> Option<i32> {
    let a = actual
        .as_ref()?
        .as_f64()
        .or_else(|| actual.as_ref()?.as_str()?.parse().ok())?;
    let b = operand.as_f64()?;
    Some(if a > b {
        1
    } else if a < b {
        -1
    } else {
        0
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mongo_query_matching() {
        let dev = json!({"_id":"001-ZTE1","serial":"ZTE1","manufacturer":"ZTE","product_class":"F670L","tags":["odp-a"]});
        let mut flat = HashMap::new();
        flat.insert(
            "InternetGatewayDevice.DeviceInfo.UpTime".to_string(),
            json!({"_value":"123"}),
        );
        assert!(match_query(
            &dev,
            &flat,
            &json!({"DeviceID.SerialNumber":"ZTE1"})
        ));
        assert!(!match_query(
            &dev,
            &flat,
            &json!({"DeviceID.SerialNumber":"LAIN"})
        ));
        assert!(match_query(
            &dev,
            &flat,
            &json!({"InternetGatewayDevice.DeviceInfo.UpTime":{"$exists":true}})
        ));
        assert!(match_query(
            &dev,
            &flat,
            &json!({"DeviceID.Manufacturer":{"$ne":"Huawei"}})
        ));
        assert!(match_query(
            &dev,
            &flat,
            &json!({"_id":{"$in":["x","001-ZTE1"]}})
        ));
    }
}
