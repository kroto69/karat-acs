//! Integrasi core saja: Connection Request summon, webhook generik, import GenieACS,
//! dan penanda device offline berkala. Suite ISP (billing/portal/chat) sengaja
//! tidak masuk modul ini.
use crate::db::{self, now};
use crate::{crypto, AppState};
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::Arc;

pub async fn summon(state: &Arc<AppState>, device_id: &str) -> Result<String, String> {
    // Batas summon keluar konkuren (bulk 2.000 tidak menghajar jaringan sekaligus);
    // batas dari Pengaturan, berlaku tanpa restart. Antre maks 60 detik.
    let st_limit = state.clone();
    let _permit = state
        .summon_limiter
        .acquire(
            move || st_limit.setting_i64("max_concurrent_summons", 32).max(1) as usize,
            std::time::Duration::from_secs(60),
        )
        .await
        .ok_or("antrean summon penuh (batas konkuren tercapai), coba lagi")?;
    let (url, user, pass) = {
        let c = state.db.lock();
        c.query_row(
            "SELECT conn_req_url,conn_req_user,conn_req_pass FROM devices WHERE id=?1",
            params![device_id],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                ))
            },
        )
        .map_err(|_| format!("device {device_id} tidak ditemukan"))?
    };
    if url.is_empty() {
        return Err("device belum punya ConnectionRequestURL (belum pernah Inform?)".into());
    }
    // Kredensial per-device (hasil sync/refresh) menang; bila kosong, fallback
    // ke kredensial global config/env. Ini kasus umum migrasi dari ACS lama:
    // ONU sudah punya ConnectionRequest username/password, tapi ACS baru
    // belum pernah menulis/membacanya per device.
    let cred_source = if user.is_empty() {
        "global config/env"
    } else {
        "per-device"
    };
    let (user, pass) = if user.is_empty() {
        (
            state.cfg.acs.connection_request_username.clone(),
            state.cfg.acs.connection_request_password.clone(),
        )
    } else {
        (user, pass)
    };
    let mode = state.cfg.acs.summon_auth.clone();
    let do_get = |auth: Option<String>| {
        let mut req = state.http.get(&url);
        if let Some(a) = auth {
            req = req.header("Authorization", a);
        }
        req.send()
    };
    if mode == "basic" && !user.is_empty() {
        let resp = do_get(Some(crypto::basic_auth_value(&user, &pass)))
            .await
            .map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        if status == 401 {
            return Err(format!(
                "summon basic ditolak HTTP 401 (username \"{user}\" dari {cred_source}); \
                 kredensial ConnectionRequest di ONU kemungkinan beda — samakan \
                 ACS_CONNECTION_REQUEST_USERNAME/PASSWORD dengan yang terpasang di ONU, \
                 atau aktifkan sync agar ACS menulisnya saat Inform"
            ));
        }
        return Ok(format!("summon basic -> HTTP {status}"));
    }
    // uri Digest harus persis request-target: path + query. URL CR ONU sering
    // berbentuk http://ip:7547/?... — membuang query membuat response digest
    // selalu salah walau password benar.
    let uri = reqwest::Url::parse(&url)
        .map(|u| {
            let p = if u.path().is_empty() { "/" } else { u.path() };
            match u.query() {
                Some(q) => format!("{p}?{q}"),
                None => p.to_string(),
            }
        })
        .unwrap_or_else(|_| "/".into());
    let mut auth: Option<String> = None;
    let mut scheme = "no-auth";
    for _attempt in 0..3 {
        let resp = do_get(auth.clone())
            .await
            .map_err(|e| format!("summon gagal: {e}"))?;
        let status = resp.status().as_u16();
        if status != 401 {
            return Ok(format!("summon {scheme} -> HTTP {status}"));
        }
        if user.is_empty() {
            return Err("device minta auth (401) tapi kredensial ConnectionRequest kosong".into());
        }
        // Beberapa ONU mengirim Basic dan Digest sebagai dua header terpisah.
        let challenge = resp
            .headers()
            .get_all("www-authenticate")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect::<Vec<_>>()
            .join(", ");
        let Some(ch) = crypto::parse_digest_challenge(&challenge) else {
            // Tidak ada challenge Digest: coba Basic sekali.
            if scheme == "basic" {
                return Err(format!(
                    "summon basic ditolak HTTP 401 (username \"{user}\" dari {cred_source}); \
                     kredensial ConnectionRequest di ONU kemungkinan beda"
                ));
            }
            scheme = "basic";
            auth = Some(crypto::basic_auth_value(&user, &pass));
            continue;
        };
        // stale=true: nonce kedaluwarsa, bukan password salah — ulangi sekali
        // dengan nonce baru dari challenge ini.
        if auth.is_some() && !ch.stale {
            return Err(format!(
                "summon digest ditolak HTTP 401 (username \"{user}\" dari {cred_source}, \
                 realm \"{}\", algorithm {}, qop {}); implementasi digest terverifikasi \
                 vektor RFC 2617, jadi kredensial ConnectionRequest di ONU kemungkinan \
                 beda dari yang diisi — samakan ACS_CONNECTION_REQUEST_USERNAME/PASSWORD \
                 dengan yang terpasang di ONU, atau aktifkan ACS_SYNC_CONNECTION_REQUEST=true \
                 agar ACS menulisnya saat Inform berikutnya",
                ch.realm,
                ch.algorithm,
                ch.qop.as_deref().unwrap_or("-")
            ));
        }
        scheme = "digest";
        auth = Some(
            crypto::digest_auth_header(&challenge, &user, &pass, "GET", &uri).ok_or_else(|| {
                format!(
                    "algorithm Digest \"{}\" dari ONU tidak didukung (didukung MD5/MD5-sess/SHA-256)",
                    ch.algorithm
                )
            })?,
        );
    }
    Err("summon gagal: auth tidak diterima".into())
}
pub fn webhook(state: &Arc<AppState>, event: &str, payload: Value) {
    let url = state.setting_str("webhook_url");
    if url.is_empty() {
        return;
    }
    let events = state
        .settings()
        .get("webhook_events")
        .cloned()
        .unwrap_or(json!([]));
    let allowed = events
        .as_array()
        .map(|a| a.iter().any(|e| e.as_str() == Some(event)))
        .unwrap_or(false);
    if !allowed {
        return;
    }
    let st = state.clone();
    let event = event.to_string();
    tokio::spawn(async move {
        let body = json!({"event": event, "ts": now(), "data": payload});
        for attempt in 0..3 {
            match st.http.post(&url).json(&body).send().await {
                Ok(r) if r.status().is_success() => return,
                _ => {
                    tokio::time::sleep(std::time::Duration::from_millis(500 * (attempt + 1))).await
                }
            }
        }
        eprintln!("[satset-acs] webhook {event} gagal terkirim ke {url} setelah 3x coba");
    });
}

pub async fn check_offline(state: &Arc<AppState>) {
    // Satu query + satu UPDATE massal; webhook hanya untuk yang baru offline.
    let rows: Vec<(String, i64)> = {
        let c = state.db.lock();
        let now = now();
        db::collect_rows(
            &c,
            "SELECT id,last_inform FROM devices WHERE online=1 AND last_inform IS NOT NULL
             AND ?1 - last_inform > MAX(COALESCE(periodic_interval,300) * 3, 900)",
            &[&now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    };
    if rows.is_empty() {
        return;
    }
    {
        let mut guard = state.db.lock();
        let tx = guard.transaction();
        if let Ok(tx) = tx {
            {
                if let Ok(mut stmt) = tx.prepare("UPDATE devices SET online=0 WHERE id=?1") {
                    for (id, _) in &rows {
                        let _ = stmt.execute(params![id]);
                    }
                }
            }
            let _ = tx.commit();
        }
    }
    for (id, last) in rows {
        webhook(
            state,
            "device_offline",
            json!({"device_id": id, "last_inform": last}),
        );
    }
}

/// Import device + parameter dari NBI GenieACS lama.
pub async fn import_genieacs(state: &Arc<AppState>, base_url: &str) -> Result<Value, String> {
    let url = format!("{}/devices", base_url.trim_end_matches('/'));
    let resp = state
        .http
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("hubungi {url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "GenieACS NBI balas HTTP {}",
            resp.status().as_u16()
        ));
    }
    let devices: Vec<Value> = resp
        .json()
        .await
        .map_err(|e| format!("parse respons: {e}"))?;
    let mut imported = 0;
    let mut params_count = 0;
    for dev in &devices {
        let did = dev.get("DeviceID").cloned().unwrap_or(json!({}));
        let serial = did
            .get("SerialNumber")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if serial.is_empty() {
            continue;
        }
        let oui = did.get("OUI").and_then(|v| v.as_str()).unwrap_or("");
        let manufacturer = did
            .get("Manufacturer")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let model = did
            .get("ProductClass")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let id = if oui.is_empty() {
            serial.to_string()
        } else {
            format!("{oui}-{serial}")
        };
        let data_model = if dev.get("Device").is_some() {
            "tr181"
        } else {
            "tr098"
        };
        let vendor = state.match_vendor(oui, manufacturer, model, data_model);
        {
            let c = state.db.lock();
            let _ = c.execute("INSERT INTO devices(id,oui,manufacturer,model,product_class,serial,data_model,vendor_id,first_seen,last_inform,online)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9,0)
                ON CONFLICT(id) DO UPDATE SET manufacturer=?3,model=?4,vendor_id=?8",
                params![id, oui, manufacturer, model, model, serial, data_model, vendor, now()]);
        }
        // Ratakan parameter bersarang GenieACS: node daun punya _value
        let mut flat: Vec<(String, String)> = Vec::new();
        fn walk(prefix: &str, v: &Value, out: &mut Vec<(String, String)>) {
            let Value::Object(map) = v else { return };
            if let Some(val) = map.get("_value") {
                let s = match val {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                out.push((prefix.to_string(), s));
                return;
            }
            for (k, child) in map {
                if k.starts_with('_') {
                    continue;
                }
                let p = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                walk(&p, child, out);
            }
        }
        for root in ["InternetGatewayDevice", "Device"] {
            if let Some(node) = dev.get(root) {
                walk(root, node, &mut flat);
            }
        }
        {
            let c = state.db.lock();
            for (path, value) in &flat {
                let _ = c.execute("INSERT INTO params(device_id,path,value,vtype,updated_at) VALUES(?1,?2,?3,'xsd:string',?4)
                    ON CONFLICT(device_id,path) DO UPDATE SET value=?3,updated_at=?4",
                    params![id, path, value, now()]);
                params_count += 1;
            }
        }
        imported += 1;
    }
    state.db.audit(
        "system",
        "import_genieacs",
        &format!("{imported} device, {params_count} parameter dari {base_url}"),
    );
    Ok(json!({"imported_devices": imported, "imported_params": params_count}))
}
