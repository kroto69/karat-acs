//! Penyimpanan SQLite satu file (WAL) dan skema/migrasi ringan.
//!
//! Semua akses database melewati satu `Mutex<Connection>`: sederhana, cukup
//! untuk skala target, dan membuat transaksi refresh mudah dijaga atomik.
//! Query daftar yang gagal prepare/query mengembalikan daftar kosong lewat
//! `collect_rows`, bukan panic di jalur request.

use crate::util;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub struct Db(pub Mutex<Connection>);

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS devices(
  id TEXT PRIMARY KEY, oui TEXT, manufacturer TEXT, model TEXT, product_class TEXT,
  serial TEXT, data_model TEXT DEFAULT 'tr098', vendor_id TEXT,
  conn_req_url TEXT, conn_req_user TEXT, conn_req_pass TEXT,
  periodic_interval INTEGER, first_seen INTEGER, last_inform INTEGER, last_ip TEXT,
  online INTEGER DEFAULT 1, rx_dbm REAL, tx_dbm REAL, uptime INTEGER,
  wan_ip TEXT, ssid TEXT, pppoe_username TEXT, notes TEXT DEFAULT '', tags TEXT DEFAULT '[]',
  last_full_refresh INTEGER);
CREATE INDEX IF NOT EXISTS idx_devices_serial ON devices(serial);
CREATE INDEX IF NOT EXISTS idx_devices_vendor ON devices(vendor_id);
CREATE INDEX IF NOT EXISTS idx_devices_last_inform ON devices(last_inform DESC);
CREATE INDEX IF NOT EXISTS idx_devices_online_rx ON devices(online, rx_dbm);
CREATE TABLE IF NOT EXISTS params(
  device_id TEXT, path TEXT, value TEXT, vtype TEXT, updated_at INTEGER,
  PRIMARY KEY(device_id, path));
CREATE TABLE IF NOT EXISTS tasks(
  id INTEGER PRIMARY KEY AUTOINCREMENT, device_id TEXT, name TEXT, payload TEXT,
  status TEXT DEFAULT 'pending', priority INTEGER DEFAULT 5, source TEXT DEFAULT '',
  error TEXT DEFAULT '', result TEXT DEFAULT '', created_at INTEGER, updated_at INTEGER);
CREATE INDEX IF NOT EXISTS idx_tasks_dev ON tasks(device_id, status, priority);
CREATE INDEX IF NOT EXISTS idx_tasks_status ON tasks(status, id);
CREATE TABLE IF NOT EXISTS faults(
  id INTEGER PRIMARY KEY AUTOINCREMENT, device_id TEXT, task_id INTEGER,
  code TEXT, message TEXT, created_at INTEGER);

CREATE INDEX IF NOT EXISTS idx_faults_created ON faults(created_at DESC);CREATE TABLE IF NOT EXISTS blacklist(
  device_id TEXT, path TEXT, reason TEXT, created_at INTEGER,
  PRIMARY KEY(device_id, path));
CREATE TABLE IF NOT EXISTS learned(
  device_id TEXT, logical TEXT, path TEXT, PRIMARY KEY(device_id, logical));
CREATE TABLE IF NOT EXISTS vendors(
  id TEXT PRIMARY KEY, name TEXT, data_model TEXT DEFAULT 'tr098', extends_id TEXT DEFAULT '',
  priority INTEGER DEFAULT 0, enabled INTEGER DEFAULT 1, builtin INTEGER DEFAULT 0,
  match_oui TEXT DEFAULT '[]', match_manufacturer TEXT DEFAULT '[]', match_model TEXT DEFAULT '[]',
  notes TEXT DEFAULT '', updated_at INTEGER);
CREATE TABLE IF NOT EXISTS parameters(
  id INTEGER PRIMARY KEY AUTOINCREMENT, vendor_id TEXT DEFAULT '', key TEXT, label TEXT,
  grp TEXT DEFAULT 'summary', tier TEXT DEFAULT 'standard', path_template TEXT, alternatives TEXT DEFAULT '[]',
  instances TEXT DEFAULT '[1]', datatype TEXT DEFAULT 'xsd:string', writable INTEGER DEFAULT 0,
  transform TEXT DEFAULT 'none', unit TEXT DEFAULT '', validation TEXT DEFAULT '{}',
  sort INTEGER DEFAULT 0, enabled INTEGER DEFAULT 1, builtin INTEGER DEFAULT 0,
  UNIQUE(vendor_id, key));
CREATE INDEX IF NOT EXISTS idx_params_vendor ON parameters(vendor_id);
CREATE TABLE IF NOT EXISTS docs(
  collection TEXT, id TEXT, name TEXT, json TEXT, enabled INTEGER DEFAULT 1, updated_at INTEGER,
  PRIMARY KEY(collection, id));
CREATE TABLE IF NOT EXISTS applied(
  kind TEXT, doc_id TEXT, device_id TEXT, hash TEXT, applied_at INTEGER,
  PRIMARY KEY(kind, doc_id, device_id));
CREATE TABLE IF NOT EXISTS users(
  username TEXT PRIMARY KEY, pass_hash TEXT, role TEXT DEFAULT 'admin', created_at INTEGER);
CREATE TABLE IF NOT EXISTS audit(
  id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER, actor TEXT, action TEXT, detail TEXT);
CREATE TABLE IF NOT EXISTS files(
  name TEXT PRIMARY KEY, size INTEGER, uploaded_at INTEGER);
CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE IF NOT EXISTS wan_operations(
  id INTEGER PRIMARY KEY AUTOINCREMENT, device_id TEXT, kind TEXT, spec TEXT,
  status TEXT DEFAULT 'running', step TEXT DEFAULT '', steps TEXT DEFAULT '[]',
  object_path TEXT DEFAULT '', error TEXT DEFAULT '', created_at INTEGER, updated_at INTEGER);
CREATE INDEX IF NOT EXISTS idx_wan_ops_dev ON wan_operations(device_id, id DESC);
CREATE TABLE IF NOT EXISTS odp(
  id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, latitude REAL NOT NULL,
  longitude REAL NOT NULL, address TEXT DEFAULT '', capacity INTEGER NOT NULL DEFAULT 16,
  notes TEXT DEFAULT '', created_at INTEGER, updated_at INTEGER);
CREATE UNIQUE INDEX IF NOT EXISTS idx_odp_name ON odp(lower(name));
"#;

/// Tier bawaan per key untuk backfill DB lama (sebelum kolom tier ada).
/// Parameter custom yang tidak dikenal -> standard (aman: tidak tiap periodic, tidak hilang).
pub fn default_tier_for_key(key: &str) -> &'static str {
    match key {
        "uptime" | "rx_power" | "tx_power" | "wan_status" | "wan_ip" | "wifi_ssid" => "core",
        "wan_password" | "wifi_password" | "wifi_channel" | "wifi_bssid" | "wifi_beacon"
        | "host_name" | "host_ip" | "host_mac" | "host_active" | "host_interface"
        | "wifi_clients" | "wifi_enable_extra" | "conn_req_pass" | "admin_password" => "detail",
        _ => "standard",
    }
}
fn migrate(conn: &Connection) -> Result<(), String> {
    let cols = |table: &str| -> Vec<String> {
        let mut st = match conn.prepare(&format!("PRAGMA table_info({table})")) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = st.query_map([], |r| r.get::<_, String>(1));
        match rows {
            Ok(it) => it.filter_map(|r| r.ok()).collect(),
            Err(_) => vec![],
        }
    };
    if !cols("devices").iter().any(|c| c == "last_full_refresh") {
        conn.execute(
            "ALTER TABLE devices ADD COLUMN last_full_refresh INTEGER",
            [],
        )
        .map_err(|e| e.to_string())?;
    }
    // Peta ODP: device menunjuk ODP + port-nya. Kolom nullable agar device
    // lama tetap valid; indeks unik parsial menjamin satu port satu device
    // di level database, bukan hanya validasi handler.
    if !cols("devices").iter().any(|c| c == "pppoe_username") {
        conn.execute("ALTER TABLE devices ADD COLUMN pppoe_username TEXT", [])
            .map_err(|e| e.to_string())?;
        // Backfill dari parameter tersimpan agar daftar langsung terisi
        // tanpa menunggu refresh berikutnya.
        let _ = conn.execute(
            "UPDATE devices SET pppoe_username=(SELECT value FROM params \
             WHERE params.device_id=devices.id \
             AND params.path LIKE '%WANPPPConnection%.Username' \
             AND params.value<>'' ORDER BY params.path LIMIT 1)",
            [],
        );
    }
    if !cols("devices").iter().any(|c| c == "odp_id") {
        conn.execute("ALTER TABLE devices ADD COLUMN odp_id INTEGER", [])
            .map_err(|e| e.to_string())?;
    }
    if !cols("devices").iter().any(|c| c == "odp_port") {
        conn.execute("ALTER TABLE devices ADD COLUMN odp_port INTEGER", [])
            .map_err(|e| e.to_string())?;
    }
    // OLT asal ODP: TR-069 tidak memberi tahu OLT/PON port ONU, jadi
    // operator mengisinya sekali per ODP dan device mewarisinya.
    if !cols("odp").iter().any(|c| c == "olt") {
        conn.execute("ALTER TABLE odp ADD COLUMN olt TEXT DEFAULT ''", [])
            .map_err(|e| e.to_string())?;
    }
    if !cols("odp").iter().any(|c| c == "pon_port") {
        conn.execute("ALTER TABLE odp ADD COLUMN pon_port TEXT DEFAULT ''", [])
            .map_err(|e| e.to_string())?;
    }
    conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_devices_odp_port \
         ON devices(odp_id, odp_port) WHERE odp_id IS NOT NULL AND odp_port IS NOT NULL",
        [],
    )
    .map_err(|e| e.to_string())?;
    if !cols("parameters").iter().any(|c| c == "tier") {
        conn.execute(
            "ALTER TABLE parameters ADD COLUMN tier TEXT DEFAULT 'standard'",
            [],
        )
        .map_err(|e| e.to_string())?;
        // Backfill sekali saja saat kolom baru lahir; sesudah itu pilihan user di dashboard menang.
        let keys: Vec<String> = {
            let mut st = conn
                .prepare("SELECT DISTINCT key FROM parameters")
                .map_err(|e| e.to_string())?;
            let rows = st
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.filter_map(|r| r.ok()).collect()
        };
        for k in keys {
            let _ = conn.execute(
                "UPDATE parameters SET tier=?2 WHERE key=?1",
                params![k, default_tier_for_key(&k)],
            );
        }
    }
    Ok(())
}

impl Db {
    /// Kunci koneksi SQLite; poisoned mutex dipulihkan, bukan panic.
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        util::lock(&self.0)
    }

    pub fn open(path: &str) -> Result<Db, String> {
        if let Some(parent) = std::path::Path::new(path).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| e.to_string())?;
        // Cache halaman ~16 MB: cukup untuk indeks 2.000 device, tetap ringan di STB.
        conn.pragma_update(None, "cache_size", -16000)
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "temp_store", "MEMORY")
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "wal_autocheckpoint", 256)
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "journal_size_limit", 8388608)
            .map_err(|e| e.to_string())?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        migrate(&conn)?;
        Ok(Db(Mutex::new(conn)))
    }
    pub fn audit(&self, actor: &str, action: &str, detail: &str) {
        let c = self.lock();
        let _ = c.execute(
            "INSERT INTO audit(ts,actor,action,detail) VALUES(?1,?2,?3,?4)",
            params![now(), actor, action, detail],
        );
    }
    pub fn setting(&self, key: &str) -> Option<String> {
        let c = self.lock();
        c.query_row(
            "SELECT value FROM settings WHERE key=?1",
            params![key],
            |r| r.get(0),
        )
        .ok()
    }
    pub fn set_setting(&self, key: &str, value: &str) {
        let c = self.lock();
        let _ = c.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
            params![key, value],
        );
    }
    pub fn enqueue_task(
        &self,
        device_id: &str,
        name: &str,
        payload: &Value,
        priority: i64,
        source: &str,
    ) -> i64 {
        let c = self.lock();
        let _ = c.execute(
            "INSERT INTO tasks(device_id,name,payload,status,priority,source,created_at,updated_at) VALUES(?1,?2,?3,'pending',?4,?5,?6,?6)",
            params![device_id, name, payload.to_string(), priority, source, now()]);
        c.last_insert_rowid()
    }
    pub fn prune(&self, task_keep: u32, fault_keep: u32) {
        let c = self.lock();
        let _ = c.execute(
            "DELETE FROM tasks WHERE status IN ('done','fault') AND id NOT IN \
             (SELECT id FROM tasks t2 WHERE t2.device_id=tasks.device_id ORDER BY id DESC LIMIT ?1)",
            params![task_keep]);
        let _ = c.execute(
            "DELETE FROM faults WHERE id NOT IN (SELECT id FROM faults ORDER BY id DESC LIMIT ?1)",
            params![fault_keep],
        );
        let _ = c.execute(
            "DELETE FROM audit WHERE id NOT IN (SELECT id FROM audit ORDER BY id DESC LIMIT 5000)",
            [],
        );
        let _ =
            c.execute_batch("PRAGMA incremental_vacuum(2000); PRAGMA wal_checkpoint(TRUNCATE);");
    }
}

/// Status tiga tingkat turunan Inform terakhir vs interval periodic aktual
/// per device (interval kosong/0 dianggap 300 detik):
/// - "active"  : diam <= max(2x interval, 600 dtk) — melapor sesuai jadwal.
/// - "stale"   : lewat active tapi <= max(6x interval, 3600 dtk) — Telat
///   Inform; ONU mungkin hidup tapi periodic-nya panjang/mati.
/// - "offline" : lebih lama dari itu, atau belum pernah Inform.
///
/// Kolom `online` lama tidak diubah (webhook/kompatibilitas tetap).
pub fn device_status(
    last_inform: Option<i64>,
    periodic_interval: Option<i64>,
    now: i64,
) -> &'static str {
    let Some(last) = last_inform else {
        return "offline";
    };
    let interval = periodic_interval.filter(|v| *v > 0).unwrap_or(300);
    let diam = now - last;
    if diam <= (2 * interval).max(600) {
        "active"
    } else if diam <= (6 * interval).max(3600) {
        "stale"
    } else {
        "offline"
    }
}

/// Ekspresi SQL yang sama persis dengan `device_status`, untuk filter dan
/// hitungan agregat tanpa memuat semua device. Kolom tanpa prefix tabel.
pub const STATUS_SQL: &str = "CASE WHEN last_inform IS NULL THEN 'offline'     WHEN CAST(strftime('%s','now') AS INTEGER) - last_inform <= MAX(COALESCE(NULLIF(periodic_interval,0),300)*2, 600) THEN 'active'     WHEN CAST(strftime('%s','now') AS INTEGER) - last_inform <= MAX(COALESCE(NULLIF(periodic_interval,0),300)*6, 3600) THEN 'stale'     ELSE 'offline' END";

pub fn row_device(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let tags: String = r.get("tags")?;
    Ok(json!({
        "_id": r.get::<_, String>("id")?,
        "oui": r.get::<_, Option<String>>("oui")?,
        "manufacturer": r.get::<_, Option<String>>("manufacturer")?,
        "model": r.get::<_, Option<String>>("model")?,
        "product_class": r.get::<_, Option<String>>("product_class")?,
        "serial": r.get::<_, Option<String>>("serial")?,
        "data_model": r.get::<_, Option<String>>("data_model")?,
        "vendor_id": r.get::<_, Option<String>>("vendor_id")?,
        "conn_req_url": r.get::<_, Option<String>>("conn_req_url")?,
        "periodic_interval": r.get::<_, Option<i64>>("periodic_interval")?,
        "first_seen": r.get::<_, Option<i64>>("first_seen")?,
        "last_inform": r.get::<_, Option<i64>>("last_inform")?,
        "last_ip": r.get::<_, Option<String>>("last_ip")?,
        "online": r.get::<_, i64>("online")? != 0,
        "status": device_status(
            r.get::<_, Option<i64>>("last_inform")?,
            r.get::<_, Option<i64>>("periodic_interval")?,
            now(),
        ),
        "rx_dbm": r.get::<_, Option<f64>>("rx_dbm")?,
        "tx_dbm": r.get::<_, Option<f64>>("tx_dbm")?,
        "uptime": r.get::<_, Option<i64>>("uptime")?,
        "wan_ip": r.get::<_, Option<String>>("wan_ip")?,
        "pppoe_username": r.get::<_, Option<String>>("pppoe_username").unwrap_or(None),
        "ssid": r.get::<_, Option<String>>("ssid")?,
        "notes": r.get::<_, Option<String>>("notes")?,
        "tags": serde_json::from_str::<Value>(&tags).unwrap_or(json!([])),
        "last_full_refresh": r.get::<_, Option<i64>>("last_full_refresh")?,
        "odp_id": r.get::<_, Option<i64>>("odp_id")?,
        "odp_port": r.get::<_, Option<i64>>("odp_port")?,
        // Kolom warisan ODP hanya ada pada query daftar yang men-join odp.
        "odp_name": r.get::<_, Option<String>>("odp_name").unwrap_or(None),
        "odp_olt": r.get::<_, Option<String>>("odp_olt").unwrap_or(None),
        "odp_pon_port": r.get::<_, Option<String>>("odp_pon_port").unwrap_or(None),
    }))
}
pub const DEVICE_COLS: &str = "id,oui,manufacturer,model,product_class,serial,data_model,vendor_id,\
conn_req_url,periodic_interval,first_seen,last_inform,last_ip,online,rx_dbm,tx_dbm,uptime,wan_ip,ssid,pppoe_username,notes,tags,last_full_refresh,odp_id,odp_port";

pub fn get_device(db: &Db, id: &str) -> Option<Value> {
    let c = db.lock();
    c.query_row(
        &format!("SELECT {DEVICE_COLS} FROM devices WHERE id=?1"),
        params![id],
        row_device,
    )
    .ok()
}
pub fn device_params(db: &Db, id: &str) -> Vec<(String, String, String, i64)> {
    let c = db.lock();
    let mut st = match c
        .prepare("SELECT path,value,vtype,updated_at FROM params WHERE device_id=?1 ORDER BY path")
    {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    let rows = st.query_map(params![id], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    });
    match rows {
        Ok(it) => it.filter_map(|r| r.ok()).collect(),
        Err(_) => vec![],
    }
}

/// Jalankan query daftar dan kumpulkan baris yang berhasil dimapping.
///
/// Ini helper bersama untuk handler dashboard/NBI/CWMP: SQL statis yang gagal
/// prepare (mis. database rusak/skema tidak cocok) menghasilkan daftar kosong
/// dan log, bukan `unwrap()` yang menjatuhkan proses release.
pub fn collect_rows<T, F>(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::types::ToSql],
    mapper: F,
) -> Vec<T>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
{
    let mut stmt = match conn.prepare(sql) {
        Ok(stmt) => stmt,
        Err(error) => {
            eprintln!("[satset-acs] query gagal prepare: {error}: {sql}");
            return Vec::new();
        }
    };
    let rows = match stmt.query_map(rusqlite::params_from_iter(params.iter().copied()), mapper) {
        Ok(rows) => rows.filter_map(|row| row.ok()).collect(),
        Err(error) => {
            eprintln!("[satset-acs] query gagal jalan: {error}: {sql}");
            Vec::new()
        }
    };
    rows
}

#[cfg(test)]
mod status_tests {
    use super::device_status;
    #[test]
    fn ambang_status_tiga_tingkat() {
        let now = 1_000_000;
        // interval 300: active <=600, stale <=3600
        assert_eq!(device_status(Some(now - 600), Some(300), now), "active");
        assert_eq!(device_status(Some(now - 601), Some(300), now), "stale");
        assert_eq!(device_status(Some(now - 3600), Some(300), now), "stale");
        assert_eq!(device_status(Some(now - 3601), Some(300), now), "offline");
        // interval panjang 3600: active <=7200, stale <=21600
        assert_eq!(device_status(Some(now - 7200), Some(3600), now), "active");
        assert_eq!(device_status(Some(now - 7201), Some(3600), now), "stale");
        assert_eq!(device_status(Some(now - 21601), Some(3600), now), "offline");
        // interval kosong/0 -> 300; belum pernah Inform -> offline
        assert_eq!(device_status(Some(now - 601), None, now), "stale");
        assert_eq!(device_status(Some(now - 601), Some(0), now), "stale");
        assert_eq!(device_status(None, Some(300), now), "offline");
    }
}
