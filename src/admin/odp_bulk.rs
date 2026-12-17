//! Assign massal pelanggan ke ODP + pencarian peta.
//!
//! Tiga jalur untuk fleet ratusan (assign satu-satu tidak cukup):
//! 1. Impor CSV penugasan dengan pratinjau: kunci serial/MAC/username
//!    PPPoE, nama ODP, port boleh kosong (port kosong pertama). Eksekusi
//!    hanya baris valid; bentrok dilewati, tidak pernah menimpa penghuni.
//! 2. Assign massal dari UI (kartu ODP / daftar perangkat): daftar device
//!    terpilih, port otomatis berurutan, `dry_run` untuk pratinjau.
//! 3. "Isi port kosong": UI memilih device belum ter-assign sejumlah port
//!    kosong dari daftar yang user lihat sendiri — tanpa tebakan lokasi.
//!
//! Semua eksekusi berjalan dalam SATU transaksi SQLite dengan perencanaan
//! ulang di dalam transaksi: bentrok yang muncul antara pratinjau dan
//! eksekusi dilaporkan per baris, bukan menimpa. Audit satu entri ringkas
//! per batch berisi hitungan + alasan baris gagal.
//!
//! Pencarian peta (`/api/odp/search`) murni lokal dari database sendiri:
//! nama/alamat/OLT ODP dan pelanggan ter-assign (serial/SSID/username).
//! Geocoding nama tempat dilakukan browser langsung ke Nominatim; server
//! tidak terlibat dan query tempat tidak pernah lewat sini.

use super::auth::{err, guard};
use super::odp::{csv_escape, parse_csv};
use crate::db::collect_rows;
use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) const MAX_BATCH: usize = 2000;

#[derive(Clone)]
struct DeviceInfo {
    id: String,
    serial: Option<String>,
    ssid: Option<String>,
    online: bool,
    odp_id: Option<i64>,
    odp_port: Option<i64>,
}

#[derive(Clone)]
struct OdpInfo {
    id: i64,
    name: String,
    capacity: i64,
    olt: String,
    pon_port: String,
}

/// Satu baris rencana penugasan. `status` salah satu: ok, conflict,
/// device_not_found, odp_not_found, over_capacity, invalid, duplicate.
#[derive(Clone)]
struct PlanRow {
    row: usize,
    key: String,
    device_id: Option<String>,
    serial: Option<String>,
    odp_id: Option<i64>,
    odp_name: String,
    requested_port: Option<i64>,
    port: Option<i64>,
    status: &'static str,
    message: String,
    noop: bool,
    /// Isi kolom OLT ODP dari CSV bila ODP belum punya OLT.
    fill_olt: Option<(String, String)>,
}

impl PlanRow {
    fn to_json(&self) -> Value {
        json!({
            "row": self.row, "key": self.key, "device_id": self.device_id,
            "serial": self.serial, "odp_id": self.odp_id, "odp_name": self.odp_name,
            "requested_port": self.requested_port, "port": self.port,
            "status": self.status, "message": self.message, "noop": self.noop,
        })
    }
}

fn normalize_mac(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

/// Snapshot keadaan untuk perencanaan: ODP, device, kunci alternatif
/// (username PPPoE + MAC WAN dari tabel params), dan okupansi port.
/// Dibaca dari koneksi yang diberikan agar eksekusi bisa merencanakan
/// ulang di dalam transaksinya sendiri.
struct Snapshot {
    odps_by_name: HashMap<String, OdpInfo>,
    odps_by_id: HashMap<i64, OdpInfo>,
    devices: HashMap<String, DeviceInfo>,
    by_serial: HashMap<String, Vec<String>>,
    by_username: HashMap<String, Vec<String>>,
    by_mac: HashMap<String, Vec<String>>,
    /// (odp_id, port) -> device_id penghuni saat ini.
    occupancy: HashMap<(i64, i64), String>,
}

fn load_snapshot(c: &Connection) -> Snapshot {
    let odps = collect_rows(
        c,
        "SELECT id,name,capacity,COALESCE(olt,''),COALESCE(pon_port,'') FROM odp",
        &[],
        |r| {
            Ok(OdpInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                capacity: r.get(2)?,
                olt: r.get(3)?,
                pon_port: r.get(4)?,
            })
        },
    );
    let devices = collect_rows(
        c,
        "SELECT id,serial,ssid,online,odp_id,odp_port FROM devices",
        &[],
        |r| {
            Ok(DeviceInfo {
                id: r.get(0)?,
                serial: r.get(1)?,
                ssid: r.get(2)?,
                online: r.get::<_, i64>(3)? != 0,
                odp_id: r.get(4)?,
                odp_port: r.get(5)?,
            })
        },
    );
    // Username PPPoE + MAC WAN saja — MAC host/klien LAN sengaja tidak
    // dipakai sebagai kunci (itu MAC perangkat pelanggan, bukan ONU).
    let keys = collect_rows(
        c,
        "SELECT device_id,path,value FROM params WHERE value<>'' AND (\
           path LIKE '%WANPPPConnection.%.Username' \
           OR path LIKE 'Device.PPP.Interface.%.Username' \
           OR path LIKE '%WANIPConnection.%.MACAddress')",
        &[],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        },
    );
    let mut snap = Snapshot {
        odps_by_name: HashMap::new(),
        odps_by_id: HashMap::new(),
        devices: HashMap::new(),
        by_serial: HashMap::new(),
        by_username: HashMap::new(),
        by_mac: HashMap::new(),
        occupancy: HashMap::new(),
    };
    for o in odps {
        snap.odps_by_name.insert(o.name.to_lowercase(), o.clone());
        snap.odps_by_id.insert(o.id, o);
    }
    for d in devices {
        if let Some(s) = &d.serial {
            if !s.trim().is_empty() {
                snap.by_serial
                    .entry(s.trim().to_lowercase())
                    .or_default()
                    .push(d.id.clone());
            }
        }
        if let (Some(oid), Some(port)) = (d.odp_id, d.odp_port) {
            snap.occupancy.insert((oid, port), d.id.clone());
        }
        snap.devices.insert(d.id.clone(), d);
    }
    for (device_id, path, value) in keys {
        if path.ends_with("MACAddress") {
            let mac = normalize_mac(&value);
            if mac.len() >= 12 {
                let entry = snap.by_mac.entry(mac).or_default();
                if !entry.contains(&device_id) {
                    entry.push(device_id);
                }
            }
        } else {
            let entry = snap
                .by_username
                .entry(value.trim().to_lowercase())
                .or_default();
            if !entry.contains(&device_id) {
                entry.push(device_id);
            }
        }
    }
    snap
}

/// Perencana batch: mensimulasikan okupansi port baris demi baris sehingga
/// bentrok di dalam file sendiri dan port-otomatis terlihat di pratinjau,
/// persis seperti hasil eksekusi.
struct Planner {
    snap: Snapshot,
    occupancy: HashMap<(i64, i64), String>,
    claimed_devices: HashSet<String>,
}

impl Planner {
    fn new(snap: Snapshot) -> Self {
        let occupancy = snap.occupancy.clone();
        Self {
            snap,
            occupancy,
            claimed_devices: HashSet::new(),
        }
    }

    fn first_free_port(&self, odp: &OdpInfo) -> Option<i64> {
        (1..=odp.capacity).find(|p| !self.occupancy.contains_key(&(odp.id, *p)))
    }

    /// Rencanakan satu penugasan device -> ODP. `requested_port` None =
    /// port kosong pertama. Mengembalikan baris rencana; okupansi simulasi
    /// hanya berubah bila baris valid.
    fn plan_assign(
        &mut self,
        row: usize,
        key: String,
        device: &DeviceInfo,
        odp: &OdpInfo,
        requested_port: Option<i64>,
    ) -> PlanRow {
        let mut base = PlanRow {
            row,
            key,
            device_id: Some(device.id.clone()),
            serial: device.serial.clone(),
            odp_id: Some(odp.id),
            odp_name: odp.name.clone(),
            requested_port,
            port: None,
            status: "ok",
            message: String::new(),
            noop: false,
            fill_olt: None,
        };
        if self.claimed_devices.contains(&device.id) {
            base.status = "duplicate";
            base.message = "device yang sama muncul lebih dari sekali di batch ini".into();
            return base;
        }
        // Sudah di ODP ini: port otomatis = tetap di portnya; port eksplisit
        // yang sama = tidak berubah.
        if device.odp_id == Some(odp.id) {
            if let Some(cur) = device.odp_port {
                if requested_port.is_none() || requested_port == Some(cur) {
                    base.port = Some(cur);
                    base.noop = true;
                    base.message = format!("sudah terpasang di {} port {cur}", odp.name);
                    self.claimed_devices.insert(device.id.clone());
                    return base;
                }
            }
        }
        let port = match requested_port {
            Some(p) if p < 1 => {
                base.status = "invalid";
                base.message = format!("port {p} tidak valid (mulai dari 1)");
                return base;
            }
            Some(p) if p > odp.capacity => {
                base.status = "over_capacity";
                base.message = format!(
                    "port {p} melebihi kapasitas {} ({} port)",
                    odp.name, odp.capacity
                );
                return base;
            }
            Some(p) => p,
            None => match self.first_free_port(odp) {
                Some(p) => p,
                None => {
                    base.status = "over_capacity";
                    base.message =
                        format!("{} penuh ({} port terisi semua)", odp.name, odp.capacity);
                    return base;
                }
            },
        };
        if let Some(occupant) = self.occupancy.get(&(odp.id, port)) {
            if occupant != &device.id {
                let occ_serial = self
                    .snap
                    .devices
                    .get(occupant)
                    .and_then(|d| d.serial.clone())
                    .unwrap_or_else(|| occupant.clone());
                base.status = "conflict";
                base.port = Some(port);
                base.message = format!(
                    "port {port} di {} sudah dipakai {occ_serial} — dilewati, tidak ditimpa",
                    odp.name
                );
                return base;
            }
        }
        // Valid: simulasikan pindah (port lama bebas untuk baris berikutnya).
        if let (Some(old_odp), Some(old_port)) = (device.odp_id, device.odp_port) {
            if self.occupancy.get(&(old_odp, old_port)) == Some(&device.id) {
                self.occupancy.remove(&(old_odp, old_port));
            }
        }
        self.occupancy.insert((odp.id, port), device.id.clone());
        self.claimed_devices.insert(device.id.clone());
        base.port = Some(port);
        base.message = if requested_port.is_none() {
            format!("port kosong pertama: {port}")
        } else {
            "siap dipasang".into()
        };
        base
    }
}

fn summary(rows: &[PlanRow]) -> Value {
    let count = |s: &str| rows.iter().filter(|r| r.status == s).count();
    json!({
        "total": rows.len(),
        "ok": count("ok"),
        "conflict": count("conflict"),
        "device_not_found": count("device_not_found"),
        "odp_not_found": count("odp_not_found"),
        "over_capacity": count("over_capacity"),
        "invalid": count("invalid"),
        "duplicate": count("duplicate"),
    })
}

fn plan_json(rows: &[PlanRow], applied: Option<usize>) -> Value {
    let mut out = json!({
        "summary": summary(rows),
        "rows": rows.iter().map(|r| r.to_json()).collect::<Vec<_>>(),
    });
    if let Some(n) = applied {
        out["applied"] = json!(n);
    }
    out
}

/// Terapkan baris valid dalam transaksi pemanggil. Device yang pindah
/// dilepas dulu semuanya, baru dipasang ke target — tukar port antar-device
/// dalam satu batch tidak menabrak indeks unik di tengah jalan.
fn apply_rows(c: &Connection, rows: &[PlanRow]) -> Result<usize, String> {
    let valid: Vec<&PlanRow> = rows
        .iter()
        .filter(|r| r.status == "ok" && !r.noop)
        .collect();
    for r in &valid {
        if let Some(dev) = &r.device_id {
            c.execute(
                "UPDATE devices SET odp_id=NULL,odp_port=NULL WHERE id=?1",
                params![dev],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    for r in &valid {
        if let (Some(dev), Some(odp), Some(port)) = (&r.device_id, r.odp_id, r.port) {
            c.execute(
                "UPDATE devices SET odp_id=?2,odp_port=?3 WHERE id=?1",
                params![dev, odp, port],
            )
            .map_err(|e| e.to_string())?;
        }
        if let (Some(odp), Some((olt, pon))) = (r.odp_id, &r.fill_olt) {
            c.execute(
                "UPDATE odp SET olt=?2,pon_port=?3 WHERE id=?1 AND COALESCE(olt,'')=''",
                params![odp, olt, pon],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(valid.len())
}

fn audit_detail(kind: &str, rows: &[PlanRow], applied: usize) -> String {
    let s = summary(rows);
    let mut detail = format!(
        "{kind}: {} baris, {applied} diterapkan, {} bentrok, {} device tidak ditemukan, \
         {} ODP tidak ditemukan, {} melebihi kapasitas, {} tidak valid, {} duplikat",
        s["total"],
        s["conflict"],
        s["device_not_found"],
        s["odp_not_found"],
        s["over_capacity"],
        s["invalid"],
        s["duplicate"]
    );
    let failed: Vec<String> = rows
        .iter()
        .filter(|r| r.status != "ok")
        .take(50)
        .map(|r| format!("baris {} ({}): {}", r.row, r.key, r.message))
        .collect();
    if !failed.is_empty() {
        detail.push_str(" | gagal: ");
        detail.push_str(&failed.join("; "));
        let rest = rows.iter().filter(|r| r.status != "ok").count() - failed.len();
        if rest > 0 {
            detail.push_str(&format!("; …dan {rest} lainnya"));
        }
    }
    detail
}

/* ---------- Jalur 1: CSV penugasan ---------- */

struct CsvAssignRow {
    line: usize,
    serial: String,
    mac: String,
    username: String,
    odp_name: String,
    port_text: String,
    olt: String,
    pon_port: String,
}

fn parse_assign_csv(text: &str) -> Result<Vec<CsvAssignRow>, String> {
    let rows = parse_csv(text);
    if rows.len() < 2 {
        return Err("CSV butuh baris header + minimal satu baris data".into());
    }
    if rows.len() - 1 > MAX_BATCH {
        return Err(format!(
            "maksimal {MAX_BATCH} baris per impor (file ini {} baris) — pecah jadi beberapa file",
            rows.len() - 1
        ));
    }
    let header: Vec<String> = rows[0]
        .iter()
        .map(|h| h.trim().to_lowercase().replace(' ', "_"))
        .collect();
    let col = |names: &[&str]| header.iter().position(|h| names.contains(&h.as_str()));
    let c_serial = col(&["serial", "sn", "serial_number", "no_seri", "nomor_seri"]);
    let c_mac = col(&["mac", "mac_address", "alamat_mac"]);
    let c_user = col(&[
        "username",
        "username_pppoe",
        "pppoe",
        "pppoe_username",
        "user",
        "pelanggan",
    ]);
    let Some(c_odp) = col(&["odp", "nama_odp", "kode_odp", "odp_name"]) else {
        return Err("header CSV wajib punya kolom odp (nama/kode ODP tujuan)".into());
    };
    if c_serial.is_none() && c_mac.is_none() && c_user.is_none() {
        return Err(
            "header CSV wajib punya kolom kunci device: serial (atau mac / username_pppoe)".into(),
        );
    }
    let c_port = col(&["port", "no_port", "nomor_port", "port_odp"]);
    let c_olt = col(&["olt", "nama_olt"]);
    let c_pon = col(&["pon_port", "pon", "port_pon", "port_olt"]);
    let get = |row: &[String], idx: Option<usize>| {
        idx.and_then(|i| row.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    Ok(rows
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, row)| CsvAssignRow {
            line: i + 1,
            serial: get(row, c_serial),
            mac: get(row, c_mac),
            username: get(row, c_user),
            odp_name: get(row, Some(c_odp)),
            port_text: get(row, c_port),
            olt: get(row, c_olt),
            pon_port: get(row, c_pon),
        })
        .collect())
}

fn plan_csv(snap: Snapshot, input: &[CsvAssignRow]) -> Vec<PlanRow> {
    let mut planner = Planner::new(snap);
    let mut out = Vec::with_capacity(input.len());
    for r in input {
        let key = if !r.serial.is_empty() {
            r.serial.clone()
        } else if !r.username.is_empty() {
            r.username.clone()
        } else {
            r.mac.clone()
        };
        let mut base = PlanRow {
            row: r.line,
            key: key.clone(),
            device_id: None,
            serial: None,
            odp_id: None,
            odp_name: r.odp_name.clone(),
            requested_port: None,
            port: None,
            status: "ok",
            message: String::new(),
            noop: false,
            fill_olt: None,
        };
        // Kunci device: serial didahulukan, lalu username, lalu MAC.
        let candidates: Vec<String> = if !r.serial.is_empty() {
            planner
                .snap
                .by_serial
                .get(&r.serial.to_lowercase())
                .cloned()
                .unwrap_or_default()
        } else if !r.username.is_empty() {
            planner
                .snap
                .by_username
                .get(&r.username.to_lowercase())
                .cloned()
                .unwrap_or_default()
        } else if !r.mac.is_empty() {
            planner
                .snap
                .by_mac
                .get(&normalize_mac(&r.mac))
                .cloned()
                .unwrap_or_default()
        } else {
            vec![]
        };
        if candidates.is_empty() {
            base.status = "device_not_found";
            base.message = if key.is_empty() {
                "kolom serial/username/mac kosong".into()
            } else {
                format!("device dengan kunci {key} tidak ditemukan di ACS")
            };
            out.push(base);
            continue;
        }
        if candidates.len() > 1 {
            base.status = "invalid";
            base.message = format!(
                "kunci {key} cocok ke {} device — pakai serial agar tidak ambigu",
                candidates.len()
            );
            out.push(base);
            continue;
        }
        let device = planner.snap.devices[&candidates[0]].clone();
        base.device_id = Some(device.id.clone());
        base.serial = device.serial.clone();
        let Some(odp) = planner
            .snap
            .odps_by_name
            .get(&r.odp_name.to_lowercase())
            .cloned()
        else {
            base.status = "odp_not_found";
            base.message = format!(
                "ODP {} tidak ditemukan — buat dulu di menu Peta ODP / impor ODP",
                r.odp_name
            );
            out.push(base);
            continue;
        };
        base.odp_id = Some(odp.id);
        base.odp_name = odp.name.clone();
        // Kolom OLT di CSV penugasan: mengisi OLT ODP yang masih kosong;
        // beda dengan yang sudah tercatat = bentrok, tidak ditimpa diam-diam.
        let mut fill_olt = None;
        if !r.olt.is_empty() {
            if odp.olt.is_empty() {
                fill_olt = Some((r.olt.clone(), r.pon_port.clone()));
            } else if odp.olt.to_lowercase() != r.olt.to_lowercase()
                || (!r.pon_port.is_empty()
                    && !odp.pon_port.is_empty()
                    && odp.pon_port != r.pon_port)
            {
                base.status = "conflict";
                base.message = format!(
                    "{} tercatat dari {} PON {}, CSV menyebut {} PON {} — betulkan salah satu dulu",
                    odp.name, odp.olt, odp.pon_port, r.olt, r.pon_port
                );
                out.push(base);
                continue;
            }
        }
        let requested = if r.port_text.is_empty() {
            None
        } else {
            match r.port_text.parse::<i64>() {
                Ok(p) => Some(p),
                Err(_) => {
                    base.status = "invalid";
                    base.message = format!("port \"{}\" bukan angka", r.port_text);
                    out.push(base);
                    continue;
                }
            }
        };
        let mut planned = planner.plan_assign(r.line, key, &device, &odp, requested);
        planned.fill_olt = fill_olt;
        if planned.status == "ok" && planned.fill_olt.is_some() {
            planned.message = format!("{}; OLT {} dicatat ke {}", planned.message, r.olt, odp.name);
        }
        out.push(planned);
    }
    out
}

pub(super) async fn preview_assign_csv(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let input = match parse_assign_csv(body["csv"].as_str().unwrap_or("")) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    let rows = {
        let c = st.db.lock();
        plan_csv(load_snapshot(&c), &input)
    };
    Json(plan_json(&rows, None)).into_response()
}

pub(super) async fn import_assign_csv(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let input = match parse_assign_csv(body["csv"].as_str().unwrap_or("")) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, e),
    };
    // Rencana ulang DI DALAM transaksi: keadaan yang berubah sejak
    // pratinjau (port baru terisi orang lain) jadi baris bentrok di
    // laporan, bukan tertimpa.
    let result = {
        let mut c = st.db.lock();
        let tx = match c.transaction() {
            Ok(t) => t,
            Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };
        let rows = plan_csv(load_snapshot(&tx), &input);
        match apply_rows(&tx, &rows) {
            Ok(applied) => match tx.commit() {
                Ok(()) => Ok((rows, applied)),
                Err(e) => Err(e.to_string()),
            },
            Err(e) => Err(e),
        }
    };
    match result {
        Ok((rows, applied)) => {
            st.db.audit(
                &user,
                "odp_assign_csv",
                &audit_detail("impor CSV penugasan", &rows, applied),
            );
            Json(plan_json(&rows, Some(applied))).into_response()
        }
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/* ---------- Ekspor bahan isian + template ---------- */

fn csv_response(filename: &str, body: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                &format!("attachment; filename=\"{filename}\""),
            ),
        ],
        body,
    )
        .into_response()
}

pub(super) async fn assign_template_csv(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    csv_response(
        "template-penugasan-odp.csv",
        "serial,username_pppoe,mac,odp,port,olt,pon_port\n\
         CONTOH-SERIAL-001,,,ODP-RMB-01,1,OLT-ZTE-1,1/2/3\n\
         CONTOH-SERIAL-002,,,ODP-RMB-01,,,\n"
            .to_string(),
    )
}

/// Daftar device belum ter-assign sebagai bahan spreadsheet: teknisi
/// mengisi kolom odp/port (boleh kosong = port kosong pertama) lalu
/// mengimpor balik lewat jalur CSV penugasan.
pub(super) async fn export_unassigned_csv(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let rows = {
        let c = st.db.lock();
        let snap = load_snapshot(&c);
        let mut username_of: HashMap<String, String> = HashMap::new();
        for (user, ids) in &snap.by_username {
            for id in ids {
                username_of
                    .entry(id.clone())
                    .or_insert_with(|| user.clone());
            }
        }
        let mut mac_of: HashMap<String, String> = HashMap::new();
        for (mac, ids) in &snap.by_mac {
            for id in ids {
                mac_of.entry(id.clone()).or_insert_with(|| mac.clone());
            }
        }
        let mut devs: Vec<DeviceInfo> = snap
            .devices
            .values()
            .filter(|d| d.odp_id.is_none())
            .cloned()
            .collect();
        devs.sort_by(|a, b| a.serial.cmp(&b.serial));
        let extra = collect_rows(
            &c,
            "SELECT id,COALESCE(manufacturer,''),COALESCE(model,''),COALESCE(vendor_id,'') \
             FROM devices WHERE odp_id IS NULL",
            &[],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        );
        let extra: HashMap<String, (String, String, String)> = extra
            .into_iter()
            .map(|(id, m, mo, v)| (id, (m, mo, v)))
            .collect();
        let mut out = String::from(
            "serial,ssid,username_pppoe,mac,model,vendor,status,odp,port,olt,pon_port\n",
        );
        for d in devs {
            let (manufacturer, model, vendor) = extra.get(&d.id).cloned().unwrap_or_default();
            let mac = mac_of.get(&d.id).cloned().unwrap_or_default();
            let mac_fmt = if mac.len() == 12 {
                (0..6)
                    .map(|i| &mac[i * 2..i * 2 + 2])
                    .collect::<Vec<_>>()
                    .join(":")
                    .to_uppercase()
            } else {
                mac
            };
            out.push_str(&format!(
                "{},{},{},{},{},{},{},,,,\n",
                csv_escape(d.serial.as_deref().unwrap_or("")),
                csv_escape(d.ssid.as_deref().unwrap_or("")),
                csv_escape(username_of.get(&d.id).map(|s| s.as_str()).unwrap_or("")),
                csv_escape(&mac_fmt),
                csv_escape(format!("{manufacturer} {model}").trim()),
                csv_escape(&vendor),
                if d.online { "online" } else { "offline" },
            ));
        }
        out
    };
    csv_response("belum-terpasang-odp.csv", rows)
}

/* ---------- Jalur 2+3: assign massal dari UI ---------- */

/// Daftar device belum ter-assign untuk pemilih massal di kartu ODP.
pub(super) async fn list_unassigned(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let limit: i64 = q
        .get("limit")
        .and_then(|v| v.parse().ok())
        .unwrap_or(200)
        .clamp(1, 500);
    let search = q
        .get("q")
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());
    let vendor = q
        .get("vendor")
        .filter(|v| !v.is_empty() && *v != "all")
        .cloned();
    let status = q
        .get("status")
        .filter(|v| !v.is_empty() && *v != "all")
        .cloned();
    let c = st.db.lock();
    let snap = load_snapshot(&c);
    let mut username_of: HashMap<String, String> = HashMap::new();
    for (user, ids) in &snap.by_username {
        for id in ids {
            username_of
                .entry(id.clone())
                .or_insert_with(|| user.clone());
        }
    }
    let mut where_sql = String::from(" WHERE odp_id IS NULL");
    let mut args: Vec<Box<dyn rusqlite::types::ToSql>> = vec![];
    if let Some(v) = &vendor {
        where_sql += " AND vendor_id=?";
        args.push(Box::new(v.clone()));
    }
    match status.as_deref() {
        Some("online") => where_sql += " AND online=1",
        Some("offline") => where_sql += " AND online=0",
        _ => {}
    }
    let total: i64 = c
        .query_row(
            &format!("SELECT COUNT(*) FROM devices{where_sql}"),
            rusqlite::params_from_iter(args.iter().map(|a| a.as_ref())),
            |r| r.get(0),
        )
        .unwrap_or(0);
    args.push(Box::new(limit));
    let arg_refs: Vec<&dyn rusqlite::types::ToSql> = args.iter().map(|a| a.as_ref()).collect();
    let mut items = collect_rows(
        &c,
        &format!(
            "SELECT id,serial,ssid,manufacturer,model,vendor_id,online,rx_dbm,wan_ip \
             FROM devices{where_sql} ORDER BY last_inform DESC LIMIT ?",
        ),
        &arg_refs,
        |r| {
            Ok(json!({
                "device_id": r.get::<_, String>("id")?,
                "serial": r.get::<_, Option<String>>("serial")?,
                "ssid": r.get::<_, Option<String>>("ssid")?,
                "manufacturer": r.get::<_, Option<String>>("manufacturer")?,
                "model": r.get::<_, Option<String>>("model")?,
                "vendor_id": r.get::<_, Option<String>>("vendor_id")?,
                "online": r.get::<_, i64>("online")? != 0,
                "rx_dbm": r.get::<_, Option<f64>>("rx_dbm")?,
                "wan_ip": r.get::<_, Option<String>>("wan_ip")?,
            }))
        },
    );
    for item in items.iter_mut() {
        let id = item["device_id"].as_str().unwrap_or("").to_string();
        item["username"] = json!(username_of.get(&id));
    }
    if let Some(needle) = search {
        items.retain(|d| {
            ["serial", "ssid", "model", "username", "wan_ip"]
                .iter()
                .any(|k| {
                    d[*k]
                        .as_str()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(&needle)
                })
        });
    }
    Json(json!({"items": items, "total": total})).into_response()
}

fn plan_bulk(
    snap: Snapshot,
    odp_id: i64,
    device_ids: &[String],
    ports: Option<&[Option<i64>]>,
) -> Result<Vec<PlanRow>, String> {
    let mut planner = Planner::new(snap);
    let odp = planner
        .snap
        .odps_by_id
        .get(&odp_id)
        .cloned()
        .ok_or("ODP tidak ditemukan")?;
    let mut out = Vec::with_capacity(device_ids.len());
    for (i, device_id) in device_ids.iter().enumerate() {
        let requested = ports.and_then(|p| p.get(i).copied()).flatten();
        match planner.snap.devices.get(device_id).cloned() {
            Some(device) => {
                let key = device.serial.clone().unwrap_or_else(|| device.id.clone());
                out.push(planner.plan_assign(i + 1, key, &device, &odp, requested));
            }
            None => out.push(PlanRow {
                row: i + 1,
                key: device_id.clone(),
                device_id: None,
                serial: None,
                odp_id: Some(odp.id),
                odp_name: odp.name.clone(),
                requested_port: requested,
                port: None,
                status: "device_not_found",
                message: "device tidak ditemukan".into(),
                noop: false,
                fill_olt: None,
            }),
        }
    }
    Ok(out)
}

/// Assign massal ke satu ODP. `dry_run: true` = pratinjau saja.
/// `ports` opsional sejajar `device_ids` (urutan hasil geser user);
/// tanpa itu port kosong pertama berurutan mengikuti urutan device.
pub(super) async fn assign_bulk(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<Value>,
) -> Response {
    let user = match guard(&st, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let device_ids: Vec<String> = body["device_ids"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    if device_ids.is_empty() {
        return err(StatusCode::BAD_REQUEST, "pilih minimal satu device");
    }
    if device_ids.len() > MAX_BATCH {
        return err(
            StatusCode::BAD_REQUEST,
            format!("maksimal {MAX_BATCH} device per batch"),
        );
    }
    let ports: Option<Vec<Option<i64>>> = body["ports"]
        .as_array()
        .map(|a| a.iter().map(|v| v.as_i64().filter(|p| *p > 0)).collect());
    if body["dry_run"].as_bool().unwrap_or(false) {
        let c = st.db.lock();
        return match plan_bulk(load_snapshot(&c), id, &device_ids, ports.as_deref()) {
            Ok(rows) => Json(plan_json(&rows, None)).into_response(),
            Err(e) => err(StatusCode::NOT_FOUND, e),
        };
    }
    let result = {
        let mut c = st.db.lock();
        let tx = match c.transaction() {
            Ok(t) => t,
            Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };
        let planned = plan_bulk(load_snapshot(&tx), id, &device_ids, ports.as_deref());
        match planned {
            Ok(rows) => match apply_rows(&tx, &rows) {
                Ok(applied) => match tx.commit() {
                    Ok(()) => Ok((rows, applied)),
                    Err(e) => Err(e.to_string()),
                },
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        }
    };
    match result {
        Ok((rows, applied)) => {
            let odp_name = rows.first().map(|r| r.odp_name.clone()).unwrap_or_default();
            st.db.audit(
                &user,
                "odp_assign_bulk",
                &audit_detail(&format!("assign massal ke {odp_name}"), &rows, applied),
            );
            Json(plan_json(&rows, Some(applied))).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}

/* ---------- Pencarian peta (lokal) ---------- */

/// Cari ODP (nama/alamat/OLT) dan pelanggan ter-assign (serial/SSID/
/// username PPPoE) dari database sendiri — tanpa internet, tanpa teks
/// keluar. Skala ratusan ODP/2.000 device cukup dengan LIKE terindeks
/// seadanya + batas hasil kecil; tidak perlu mesin pencari.
pub(super) async fn search_odp(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(r) = guard(&st, &headers) {
        return r;
    }
    let needle = q
        .get("q")
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    if needle.chars().count() < 2 {
        return Json(json!({"odps": [], "devices": []})).into_response();
    }
    let pat = format!("%{needle}%");
    let c = st.db.lock();
    let odps = collect_rows(
        &c,
        "SELECT o.id,o.name,o.address,o.capacity,COALESCE(o.olt,''),COALESCE(o.pon_port,''),\
         COUNT(d.id) AS filled \
         FROM odp o LEFT JOIN devices d ON d.odp_id=o.id \
         WHERE lower(o.name) LIKE ?1 OR lower(COALESCE(o.address,'')) LIKE ?1 \
            OR lower(COALESCE(o.olt,'')) LIKE ?1 \
         GROUP BY o.id ORDER BY lower(o.name) LIMIT 8",
        &[&pat],
        |r| {
            Ok(json!({
                "id": r.get::<_, i64>("id")?,
                "name": r.get::<_, String>("name")?,
                "address": r.get::<_, String>("address")?,
                "capacity": r.get::<_, i64>("capacity")?,
                "olt": r.get::<_, String>(4)?,
                "pon_port": r.get::<_, String>(5)?,
                "filled": r.get::<_, i64>("filled")?,
            }))
        },
    );
    // Pelanggan: cocok serial/SSID/catatan, atau username PPPoE di params.
    let devices = collect_rows(
        &c,
        "SELECT d.id,d.serial,d.ssid,d.notes,d.online,d.rx_dbm,d.odp_id,d.odp_port,\
         o.name AS odp_name,COALESCE(o.olt,'') AS olt,COALESCE(o.pon_port,'') AS pon_port,\
         (SELECT p.value FROM params p WHERE p.device_id=d.id AND p.value<>'' AND \
           (p.path LIKE '%WANPPPConnection.%.Username' \
            OR p.path LIKE 'Device.PPP.Interface.%.Username') LIMIT 1) AS username \
         FROM devices d LEFT JOIN odp o ON o.id=d.odp_id \
         WHERE lower(COALESCE(d.serial,'')) LIKE ?1 \
            OR lower(COALESCE(d.ssid,'')) LIKE ?1 \
            OR lower(COALESCE(d.notes,'')) LIKE ?1 \
            OR EXISTS (SELECT 1 FROM params p WHERE p.device_id=d.id AND p.value<>'' AND \
                 (p.path LIKE '%WANPPPConnection.%.Username' \
                  OR p.path LIKE 'Device.PPP.Interface.%.Username') \
                 AND lower(p.value) LIKE ?1) \
         ORDER BY (d.odp_id IS NULL), lower(COALESCE(d.ssid,d.serial,'')) LIMIT 8",
        &[&pat],
        |r| {
            Ok(json!({
                "device_id": r.get::<_, String>("id")?,
                "serial": r.get::<_, Option<String>>("serial")?,
                "ssid": r.get::<_, Option<String>>("ssid")?,
                "notes": r.get::<_, Option<String>>("notes")?,
                "username": r.get::<_, Option<String>>("username")?,
                "online": r.get::<_, i64>("online")? != 0,
                "rx_dbm": r.get::<_, Option<f64>>("rx_dbm")?,
                "odp_id": r.get::<_, Option<i64>>("odp_id")?,
                "odp_port": r.get::<_, Option<i64>>("odp_port")?,
                "odp_name": r.get::<_, Option<String>>("odp_name")?,
                "olt": r.get::<_, String>("olt")?,
                "pon_port": r.get::<_, String>("pon_port")?,
            }))
        },
    );
    Json(json!({"odps": odps, "devices": devices})).into_response()
}
