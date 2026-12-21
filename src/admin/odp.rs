//! Peta ODP: CRUD titik ODP, penugasan device ke port, agregat status,
//! dan impor/ekspor CSV.
//!
//! ODP adalah data operasional lokal (nama, koordinat, kapasitas splitter);
//! device menunjuk ODP lewat kolom `odp_id`/`odp_port` di tabel devices.
//! Satu port satu device dijamin indeks unik parsial di `db.rs` dan
//! divalidasi di sini agar pesan bentroknya menyebut device penghuni port.
//! Server hanya mengirim JSON ini; tile peta diambil browser langsung dari
//! penyedia tile, tidak pernah lewat atau disimpan server.

use super::auth::{err, guard};
use crate::db::{self, collect_rows, now};
use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

struct OdpInput {
    name: String,
    latitude: f64,
    longitude: f64,
    address: String,
    capacity: i64,
    notes: String,
    olt: String,
    pon_port: String,
}

/// Angka dari JSON bisa berupa number atau string (form/CSV); koma desimal
/// ala Indonesia ("-6,97") diterima selama tidak ambigu dengan pemisah.
fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', ".").parse().ok(),
        _ => None,
    }
}

/// Terima tempelan Google Maps "lat, lng" (juga pemisah spasi/titik koma).
fn parse_coords(text: &str) -> Option<(f64, f64)> {
    let parts: Vec<&str> = text
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|p| !p.trim().is_empty())
        .collect();
    if parts.len() != 2 {
        return None;
    }
    Some((parts[0].parse().ok()?, parts[1].parse().ok()?))
}

fn parse_input(body: &Value) -> Result<OdpInput, String> {
    let name = body["name"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return Err("nama/kode ODP wajib diisi".into());
    }
    if name.chars().count() > 80 {
        return Err("nama/kode ODP maksimal 80 karakter".into());
    }
    let (latitude, longitude) = match body["coords"].as_str().filter(|s| !s.trim().is_empty()) {
        Some(text) => parse_coords(text)
            .ok_or("format koordinat tidak dikenal; contoh tempelan: -6.9745, 110.4123")?,
        None => (
            as_f64(&body["latitude"]).ok_or("latitude wajib angka")?,
            as_f64(&body["longitude"]).ok_or("longitude wajib angka")?,
        ),
    };
    if !(-90.0..=90.0).contains(&latitude) {
        return Err(format!("latitude {latitude} di luar rentang -90..90"));
    }
    if !(-180.0..=180.0).contains(&longitude) {
        return Err(format!("longitude {longitude} di luar rentang -180..180"));
    }
    let capacity = match &body["capacity"] {
        Value::Null => 16,
        v => as_f64(v).map(|n| n as i64).ok_or("kapasitas wajib angka")?,
    };
    if !(1..=128).contains(&capacity) {
        return Err("kapasitas port harus 1..128 (splitter umum 8/16/32)".into());
    }
    Ok(OdpInput {
        name,
        latitude,
        longitude,
        address: body["address"].as_str().unwrap_or("").trim().to_string(),
        capacity,
        notes: body["notes"].as_str().unwrap_or("").trim().to_string(),
        olt: body["olt"].as_str().unwrap_or("").trim().to_string(),
        pon_port: body["pon_port"].as_str().unwrap_or("").trim().to_string(),
    })
}

/// Daftar ODP + agregat + penghuni port dalam SATU respons: halaman peta
/// cukup satu request API. Agregat dihitung SQL, bukan menarik device ke UI.
fn odp_list(st: &AppState, q: &HashMap<String, String>) -> Vec<Value> {
    let critical = st.setting_f64("rx_critical_dbm", -27.0);
    let search = q
        .get("q")
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let c = st.db.lock();
    let odp_sql = format!(
        "SELECT o.id,o.name,o.latitude,o.longitude,o.address,o.capacity,o.notes,\
         o.created_at,o.updated_at,COALESCE(o.olt,'') AS olt,COALESCE(o.pon_port,'') AS pon_port,\
         COUNT(d.id) AS filled,\
         COALESCE(SUM(d.online),0) AS online,\
         COALESCE(SUM(CASE WHEN d.id IS NOT NULL AND d.online=0 THEN 1 ELSE 0 END),0) AS offline,\
         COALESCE(SUM(CASE WHEN d.id IS NOT NULL AND ({status_sql})='stale' THEN 1 ELSE 0 END),0) AS stale,\
         COALESCE(SUM(CASE WHEN d.rx_dbm IS NOT NULL AND d.rx_dbm<=?1 THEN 1 ELSE 0 END),0) AS critical \
         FROM odp o LEFT JOIN devices d ON d.odp_id=o.id \
         GROUP BY o.id ORDER BY lower(o.name)",
        status_sql = db::STATUS_SQL
    );
    let mut rows = collect_rows(&c, &odp_sql, &[&critical], |r| {
        Ok(json!({
            "id": r.get::<_, i64>("id")?,
            "name": r.get::<_, String>("name")?,
            "latitude": r.get::<_, f64>("latitude")?,
            "longitude": r.get::<_, f64>("longitude")?,
            "address": r.get::<_, String>("address")?,
            "capacity": r.get::<_, i64>("capacity")?,
            "notes": r.get::<_, String>("notes")?,
            "olt": r.get::<_, String>("olt")?,
            "pon_port": r.get::<_, String>("pon_port")?,
            "created_at": r.get::<_, Option<i64>>("created_at")?,
            "updated_at": r.get::<_, Option<i64>>("updated_at")?,
            "filled": r.get::<_, i64>("filled")?,
            "online": r.get::<_, i64>("online")?,
            "offline": r.get::<_, i64>("offline")?,
            "stale": r.get::<_, i64>("stale")?,
            "critical": r.get::<_, i64>("critical")?,
            "devices": [],
        }))
    });
    // Penghuni port semua ODP dalam satu query, dikelompokkan di memori.
    let occupants = collect_rows(
        &c,
        "SELECT odp_id,odp_port,id,serial,manufacturer,model,online,last_inform,periodic_interval,rx_dbm,ssid,wan_ip,notes \
         FROM devices WHERE odp_id IS NOT NULL ORDER BY odp_id,odp_port",
        &[],
        |r| {
            Ok((
                r.get::<_, i64>("odp_id")?,
                json!({
                    "port": r.get::<_, Option<i64>>("odp_port")?,
                    "device_id": r.get::<_, String>("id")?,
                    "serial": r.get::<_, Option<String>>("serial")?,
                    "manufacturer": r.get::<_, Option<String>>("manufacturer")?,
                    "model": r.get::<_, Option<String>>("model")?,
                    "online": r.get::<_, i64>("online")? != 0,
                    "status": db::device_status(
                        r.get::<_, Option<i64>>("last_inform")?,
                        r.get::<_, Option<i64>>("periodic_interval")?,
                        db::now(),
                    ),
                    "rx_dbm": r.get::<_, Option<f64>>("rx_dbm")?,
                    "ssid": r.get::<_, Option<String>>("ssid")?,
                    "wan_ip": r.get::<_, Option<String>>("wan_ip")?,
                    "notes": r.get::<_, Option<String>>("notes")?,
                }),
            ))
        },
    );
    drop(c);
    let mut by_odp: HashMap<i64, Vec<Value>> = HashMap::new();
    for (odp_id, dev) in occupants {
        by_odp.entry(odp_id).or_default().push(dev);
    }
    for row in rows.iter_mut() {
        let id = row["id"].as_i64().unwrap_or(0);
        if let Some(devs) = by_odp.remove(&id) {
            row["devices"] = json!(devs);
        }
        let filled = row["filled"].as_i64().unwrap_or(0);
        row["status"] = json!(if filled == 0 {
            "empty"
        } else if row["critical"].as_i64().unwrap_or(0) > 0 {
            "critical"
        } else if row["offline"].as_i64().unwrap_or(0) > 0 {
            "offline"
        } else {
            "online"
        });
    }
    if let Some(needle) = search {
        rows.retain(|r| {
            ["name", "address", "notes", "olt"].iter().any(|k| {
                r[*k]
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&needle)
            })
        });
    }
    if let Some(status) = q.get("status").filter(|s| !s.is_empty() && *s != "all") {
        rows.retain(|r| r["status"].as_str() == Some(status.as_str()));
    }
    match q.get("sort").map(|s| s.as_str()) {
        Some("critical") => rows.sort_by(|a, b| {
            b["critical"]
                .as_i64()
                .cmp(&a["critical"].as_i64())
                .then(b["offline"].as_i64().cmp(&a["offline"].as_i64()))
                .then(a["name"].as_str().cmp(&b["name"].as_str()))
        }),
        Some("filled") => rows.sort_by(|a, b| {
            b["filled"]
                .as_i64()
                .cmp(&a["filled"].as_i64())
                .then(a["name"].as_str().cmp(&b["name"].as_str()))
        }),
        _ => {}
    }
    rows
}

pub(super) async fn list_odp(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    // ?lite=1 untuk kartu ODP di detail device: tanpa penghuni semua ODP
    // (980 device terpasang = payload >200 KB), cukup opsi dropdown.
    // Penghuni satu ODP diambil on-demand lewat /api/odp/{id}/ports.
    if q.get("lite").map(|v| v == "1").unwrap_or(false) {
        let c = st.db.lock();
        let items = collect_rows(
            &c,
            "SELECT o.id,o.name,o.capacity,COALESCE(o.olt,'') AS olt,\
             COALESCE(o.pon_port,'') AS pon_port,COUNT(d.id) AS filled \
             FROM odp o LEFT JOIN devices d ON d.odp_id=o.id \
             GROUP BY o.id ORDER BY lower(o.name)",
            &[],
            |r| {
                Ok(json!({
                    "id": r.get::<_, i64>("id")?,
                    "name": r.get::<_, String>("name")?,
                    "capacity": r.get::<_, i64>("capacity")?,
                    "olt": r.get::<_, String>("olt")?,
                    "pon_port": r.get::<_, String>("pon_port")?,
                    "filled": r.get::<_, i64>("filled")?,
                }))
            },
        );
        return Json(json!({"items": items})).into_response();
    }
    Json(json!({"items": odp_list(&st, &q)})).into_response()
}

/// Penghuni port satu ODP saja (dropdown port di detail device).
pub(super) async fn odp_ports(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let c = st.db.lock();
    let devices = collect_rows(
        &c,
        "SELECT odp_port,id,serial FROM devices WHERE odp_id=?1 ORDER BY odp_port",
        &[&id],
        |r| {
            Ok(json!({
                "port": r.get::<_, Option<i64>>(0)?,
                "device_id": r.get::<_, String>(1)?,
                "serial": r.get::<_, Option<String>>(2)?,
            }))
        },
    );
    Json(json!({"devices": devices})).into_response()
}

fn name_taken(st: &AppState, name: &str, except_id: Option<i64>) -> bool {
    let c = st.db.lock();
    c.query_row(
        "SELECT COUNT(*) FROM odp WHERE lower(name)=lower(?1) AND id<>?2",
        params![name, except_id.unwrap_or(-1)],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
        > 0
}

pub(super) async fn create_odp(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let input = match parse_input(&body) {
        Ok(i) => i,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    if name_taken(&st, &input.name, None) {
        return err(
            StatusCode::CONFLICT,
            format!("ODP bernama {} sudah ada", input.name),
        );
    }
    let id = {
        let c = st.db.lock();
        match c.execute(
            "INSERT INTO odp(name,latitude,longitude,address,capacity,notes,olt,pon_port,created_at,updated_at) \
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
            params![
                input.name,
                input.latitude,
                input.longitude,
                input.address,
                input.capacity,
                input.notes,
                input.olt,
                input.pon_port,
                now()
            ],
        ) {
            Ok(_) => c.last_insert_rowid(),
            Err(e) => return err(StatusCode::BAD_REQUEST, e.to_string()),
        }
    };
    st.db
        .audit(&user, "odp_create", &format!("{} (#{id})", input.name));
    Json(json!({"id": id})).into_response()
}

pub(super) async fn update_odp(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let input = match parse_input(&body) {
        Ok(i) => i,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    if name_taken(&st, &input.name, Some(id)) {
        return err(
            StatusCode::CONFLICT,
            format!("ODP bernama {} sudah ada", input.name),
        );
    }
    {
        let c = st.db.lock();
        let exists: i64 = c
            .query_row("SELECT COUNT(*) FROM odp WHERE id=?1", params![id], |r| {
                r.get(0)
            })
            .unwrap_or(0);
        if exists == 0 {
            return err(StatusCode::NOT_FOUND, "ODP tidak ditemukan");
        }
        // Kapasitas tidak boleh menyusut melewati port tertinggi yang terisi:
        // device tidak boleh kehilangan port diam-diam.
        let max_port: Option<i64> = c
            .query_row(
                "SELECT MAX(odp_port) FROM devices WHERE odp_id=?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap_or(None);
        if let Some(mp) = max_port {
            if input.capacity < mp {
                return err(
                    StatusCode::CONFLICT,
                    format!(
                        "kapasitas {} lebih kecil dari port {mp} yang sudah terisi; \
                         pindahkan/lepas device di port itu dulu",
                        input.capacity
                    ),
                );
            }
        }
        if let Err(e) = c.execute(
            "UPDATE odp SET name=?2,latitude=?3,longitude=?4,address=?5,capacity=?6,notes=?7,olt=?8,pon_port=?9,updated_at=?10 WHERE id=?1",
            params![id, input.name, input.latitude, input.longitude, input.address,
                    input.capacity, input.notes, input.olt, input.pon_port, now()],
        ) {
            return err(StatusCode::BAD_REQUEST, e.to_string());
        }
    }
    st.db
        .audit(&user, "odp_update", &format!("{} (#{id})", input.name));
    Json(json!({"ok": true})).into_response()
}

pub(super) async fn delete_odp(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let (name, released) = {
        let c = st.db.lock();
        let name: Option<String> = c
            .query_row("SELECT name FROM odp WHERE id=?1", params![id], |r| {
                r.get(0)
            })
            .ok();
        let Some(name) = name else {
            return err(StatusCode::NOT_FOUND, "ODP tidak ditemukan");
        };
        let released = c
            .execute(
                "UPDATE devices SET odp_id=NULL,odp_port=NULL WHERE odp_id=?1",
                params![id],
            )
            .unwrap_or(0);
        if let Err(e) = c.execute("DELETE FROM odp WHERE id=?1", params![id]) {
            return err(StatusCode::BAD_REQUEST, e.to_string());
        }
        (name, released)
    };
    st.db.audit(
        &user,
        "odp_delete",
        &format!("{name} (#{id}), {released} device dilepas"),
    );
    Json(json!({"ok": true, "released": released})).into_response()
}

/// Tugaskan device ke ODP+port. Device yang sudah di ODP/port lain pindah
/// (port lamanya bebas); port tujuan yang terisi device lain ditolak 409.
pub(super) async fn assign_odp(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let device_id = body["device_id"].as_str().unwrap_or("").to_string();
    let port = body["port"].as_i64().unwrap_or(0);
    if device_id.is_empty() || port < 1 {
        return err(StatusCode::BAD_REQUEST, "device_id dan port wajib diisi");
    }
    let detail = {
        let c = st.db.lock();
        let odp: Option<(String, i64)> = c
            .query_row(
                "SELECT name,capacity FROM odp WHERE id=?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        let Some((odp_name, capacity)) = odp else {
            return err(StatusCode::NOT_FOUND, "ODP tidak ditemukan");
        };
        if port > capacity {
            return err(
                StatusCode::BAD_REQUEST,
                format!("port {port} melebihi kapasitas {odp_name} ({capacity} port)"),
            );
        }
        let device: Option<(Option<String>, Option<i64>, Option<i64>)> = c
            .query_row(
                "SELECT serial,odp_id,odp_port FROM devices WHERE id=?1",
                params![device_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        let Some((serial, _, _)) = device else {
            return err(StatusCode::NOT_FOUND, "device tidak ditemukan");
        };
        let occupant: Option<(String, Option<String>)> = c
            .query_row(
                "SELECT id,serial FROM devices WHERE odp_id=?1 AND odp_port=?2 AND id<>?3",
                params![id, port, device_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        if let Some((occ_id, occ_serial)) = occupant {
            return err(
                StatusCode::CONFLICT,
                format!(
                    "port {port} di {odp_name} sudah dipakai device {} — lepas/tukar dulu",
                    occ_serial.unwrap_or(occ_id)
                ),
            );
        }
        if let Err(e) = c.execute(
            "UPDATE devices SET odp_id=?2,odp_port=?3 WHERE id=?1",
            params![device_id, id, port],
        ) {
            return err(StatusCode::CONFLICT, e.to_string());
        }
        format!(
            "{} -> {odp_name} port {port}",
            serial.unwrap_or_else(|| device_id.clone())
        )
    };
    st.db.audit(&user, "odp_assign", &detail);
    Json(json!({"ok": true})).into_response()
}

pub(super) async fn unassign_odp(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let device_id = body["device_id"].as_str().unwrap_or("").to_string();
    if device_id.is_empty() {
        return err(StatusCode::BAD_REQUEST, "device_id wajib diisi");
    }
    let changed = {
        let c = st.db.lock();
        c.execute(
            "UPDATE devices SET odp_id=NULL,odp_port=NULL WHERE id=?1",
            params![device_id],
        )
        .unwrap_or(0)
    };
    if changed == 0 {
        return err(StatusCode::NOT_FOUND, "device tidak ditemukan");
    }
    st.db.audit(&user, "odp_unassign", &device_id);
    Json(json!({"ok": true})).into_response()
}

/* ---------- CSV: format teknisi lapangan (spreadsheet) ---------- */

/// Parser CSV kecil: kutip ganda, koma di dalam kutip, CRLF. Cukup untuk
/// file ODP; bukan parser CSV umum.
pub(super) fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = text.chars().peekable();
    let mut in_quotes = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else {
            match ch {
                '"' if field.is_empty() => in_quotes = true,
                ',' => row.push(std::mem::take(&mut field)),
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                '\r' => {}
                _ => field.push(ch),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.into_iter()
        .filter(|r| r.iter().any(|f| !f.trim().is_empty()))
        .collect()
}

pub(super) fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub(super) async fn export_odp_csv(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let items = odp_list(&st, &HashMap::new());
    let mut out = String::from("nama,latitude,longitude,kapasitas,alamat,catatan,olt,pon_port\n");
    for o in items {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{}\n",
            csv_escape(o["name"].as_str().unwrap_or("")),
            o["latitude"],
            o["longitude"],
            o["capacity"],
            csv_escape(o["address"].as_str().unwrap_or("")),
            csv_escape(o["notes"].as_str().unwrap_or("")),
            csv_escape(o["olt"].as_str().unwrap_or("")),
            csv_escape(o["pon_port"].as_str().unwrap_or("")),
        ));
    }
    (
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"odp.csv\"",
            ),
        ],
        out,
    )
        .into_response()
}

/// Impor CSV: header nama,latitude,longitude,kapasitas,alamat,catatan
/// (alias Inggris diterima; kolom koordinat gabungan "koordinat" juga).
/// Nama yang sudah ada diperbarui (upsert), baris rusak dilaporkan per baris
/// dan tidak menggagalkan baris lain.
pub(super) async fn import_odp_csv(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let text = body["csv"].as_str().unwrap_or("");
    if text.trim().is_empty() {
        return err(StatusCode::BAD_REQUEST, "isi CSV kosong");
    }
    let rows = parse_csv(text);
    if rows.len() < 2 {
        return err(
            StatusCode::BAD_REQUEST,
            "CSV butuh baris header + minimal satu baris data",
        );
    }
    let header: Vec<String> = rows[0]
        .iter()
        .map(|h| h.trim().to_lowercase().replace(' ', "_"))
        .collect();
    let col = |names: &[&str]| header.iter().position(|h| names.contains(&h.as_str()));
    let (Some(c_name), c_lat, c_lng, c_coords) = (
        col(&["nama", "name", "kode", "odp"]),
        col(&["latitude", "lat"]),
        col(&["longitude", "lng", "lon", "long"]),
        col(&["koordinat", "coords", "coordinates", "latlng"]),
    ) else {
        return err(
            StatusCode::BAD_REQUEST,
            "header CSV wajib punya kolom nama (dan latitude/longitude atau koordinat)",
        );
    };
    if c_coords.is_none() && (c_lat.is_none() || c_lng.is_none()) {
        return err(
            StatusCode::BAD_REQUEST,
            "header CSV wajib punya latitude+longitude atau satu kolom koordinat",
        );
    }
    let c_cap = col(&["kapasitas", "capacity", "port", "splitter"]);
    let c_addr = col(&["alamat", "address", "deskripsi", "lokasi"]);
    let c_notes = col(&["catatan", "notes", "keterangan"]);
    let c_olt = col(&["olt", "nama_olt"]);
    let c_pon = col(&["pon_port", "pon", "port_pon", "port_olt"]);
    let get = |row: &[String], idx: Option<usize>| {
        idx.and_then(|i| row.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };

    let (mut created, mut updated) = (0, 0);
    let mut failed: Vec<Value> = Vec::new();
    for (i, row) in rows.iter().enumerate().skip(1) {
        let line = i + 1; // nomor baris manusiawi, header = 1
        let mut doc = json!({
            "name": get(row, Some(c_name)),
            "address": get(row, c_addr),
            "notes": get(row, c_notes),
            "olt": get(row, c_olt),
            "pon_port": get(row, c_pon),
        });
        let coords = get(row, c_coords);
        if !coords.is_empty() {
            doc["coords"] = json!(coords);
        } else {
            doc["latitude"] = json!(get(row, c_lat));
            doc["longitude"] = json!(get(row, c_lng));
        }
        let cap = get(row, c_cap);
        if !cap.is_empty() {
            // "1:16" ala splitter diterima, diambil angka port-nya.
            let cap_num = cap.rsplit(':').next().unwrap_or(&cap).trim().to_string();
            doc["capacity"] = json!(cap_num);
        }
        let input = match parse_input(&doc) {
            Ok(v) => v,
            Err(e) => {
                failed.push(json!({"row": line, "error": e}));
                continue;
            }
        };
        let c = st.db.lock();
        let existing: Option<i64> = c
            .query_row(
                "SELECT id FROM odp WHERE lower(name)=lower(?1)",
                params![input.name],
                |r| r.get(0),
            )
            .ok();
        let result = match existing {
            Some(id) => {
                // Sama seperti update manual: kapasitas tidak menyusut
                // melewati port terisi.
                let max_port: Option<i64> = c
                    .query_row(
                        "SELECT MAX(odp_port) FROM devices WHERE odp_id=?1",
                        params![id],
                        |r| r.get(0),
                    )
                    .unwrap_or(None);
                if max_port.is_some_and(|mp| input.capacity < mp) {
                    Err(format!(
                        "kapasitas {} lebih kecil dari port {} yang terisi",
                        input.capacity,
                        max_port.unwrap_or(0)
                    ))
                } else {
                    c.execute(
                        "UPDATE odp SET name=?2,latitude=?3,longitude=?4,address=?5,capacity=?6,notes=?7,olt=?8,pon_port=?9,updated_at=?10 WHERE id=?1",
                        params![id, input.name, input.latitude, input.longitude,
                                input.address, input.capacity, input.notes, input.olt,
                                input.pon_port, now()],
                    )
                    .map(|_| false)
                    .map_err(|e| e.to_string())
                }
            }
            None => c
                .execute(
                    "INSERT INTO odp(name,latitude,longitude,address,capacity,notes,olt,pon_port,created_at,updated_at) \
                     VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
                    params![
                        input.name,
                        input.latitude,
                        input.longitude,
                        input.address,
                        input.capacity,
                        input.notes,
                        input.olt,
                        input.pon_port,
                        now()
                    ],
                )
                .map(|_| true)
                .map_err(|e| e.to_string()),
        };
        match result {
            Ok(true) => created += 1,
            Ok(false) => updated += 1,
            Err(e) => failed.push(json!({"row": line, "error": e})),
        }
    }
    st.db.audit(
        &user,
        "odp_import_csv",
        &format!(
            "{created} baru, {updated} diperbarui, {} gagal",
            failed.len()
        ),
    );
    Json(json!({"created": created, "updated": updated, "failed": failed})).into_response()
}
