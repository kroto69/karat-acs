//! Operasi WAN multi-instance: daftar, probe, create/edit/hapus WAN.
//!
//! Create WAN adalah operasi berurutan (AddObject -> Set batch -> Enable
//! terakhir -> verifikasi baca balik), bukan satu task lepas. State operasi
//! disimpan di tabel `wan_operations` agar kegagalan di tengah terlihat per
//! langkah dan WAN setengah jadi bisa dihapus (rollback) secara eksplisit.
//! Path leaf diambil dari registry parameter vendor (data-driven), bukan
//! hardcode per vendor di sini — kecuali quirk binding yang memang berbeda
//! bentuknya (Huawei `X_HW_LANBIND.*Enable`, ZTE binding menyertakan path
//! WAN itu sendiri). Kelas bukti path: docs/PATH-REFERENCES.md bagian WAN.

use crate::db::{self, now};
use crate::registry::ParamDef;
use crate::AppState;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

pub const WAN_ROOT: &str = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice";
const MAX_PROBE_WCD: i64 = 4;

#[derive(Debug, Clone)]
pub struct WanSpec {
    pub kind: String, // pppoe | ipoe_dhcp | ipoe_static | bridge_pppoe | bridge_ip
    pub name: String,
    pub vlan: Option<i64>,
    pub priority: Option<i64>,
    pub username: String,
    pub password: String,
    pub mtu: Option<i64>,
    pub nat: bool,
    pub service_list: Vec<String>,
    pub binding: Vec<String>,
    pub static_ip: String,
    pub static_mask: String,
    pub static_gateway: String,
    pub dns: String,
    pub target_wcd: Option<i64>,
    pub enable: bool,
}

impl WanSpec {
    pub fn is_ppp(&self) -> bool {
        self.kind == "pppoe" || self.kind == "bridge_pppoe"
    }
    pub fn is_bridge(&self) -> bool {
        self.kind.starts_with("bridge")
    }
    pub fn conn_object(&self) -> &'static str {
        if self.is_ppp() {
            "WANPPPConnection"
        } else {
            "WANIPConnection"
        }
    }
    pub fn connection_type(&self) -> &'static str {
        match self.kind.as_str() {
            "bridge_pppoe" => "PPPoE_Bridged",
            "bridge_ip" => "IP_Bridged",
            _ => "IP_Routed",
        }
    }
    fn to_json(&self) -> Value {
        json!({
            "kind": self.kind, "name": self.name, "vlan": self.vlan,
            "priority": self.priority, "username": self.username,
            "password": self.password, "mtu": self.mtu, "nat": self.nat,
            "service_list": self.service_list, "binding": self.binding,
            "static_ip": self.static_ip, "static_mask": self.static_mask,
            "static_gateway": self.static_gateway, "dns": self.dns,
            "target_wcd": self.target_wcd, "enable": self.enable,
        })
    }
    fn from_json(v: &Value) -> WanSpec {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let arr = |k: &str| {
            v[k].as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|x| x.to_string()))
                        .collect()
                })
                .unwrap_or_default()
        };
        WanSpec {
            kind: s("kind"),
            name: s("name"),
            vlan: v["vlan"].as_i64(),
            priority: v["priority"].as_i64(),
            username: s("username"),
            password: s("password"),
            mtu: v["mtu"].as_i64(),
            nat: v["nat"].as_bool().unwrap_or(true),
            service_list: arr("service_list"),
            binding: arr("binding"),
            static_ip: s("static_ip"),
            static_mask: s("static_mask"),
            static_gateway: s("static_gateway"),
            dns: s("dns"),
            target_wcd: v["target_wcd"].as_i64(),
            enable: v["enable"].as_bool().unwrap_or(true),
        }
    }
}

fn valid_ipv4(s: &str) -> bool {
    s.parse::<std::net::Ipv4Addr>().is_ok()
}

/// Validasi form wizard. Pesan Bahasa Indonesia awam untuk UI.
pub fn validate_spec(body: &Value) -> Result<WanSpec, String> {
    let spec = WanSpec::from_json(body);
    if ![
        "pppoe",
        "ipoe_dhcp",
        "ipoe_static",
        "bridge_pppoe",
        "bridge_ip",
    ]
    .contains(&spec.kind.as_str())
    {
        return Err("jenis WAN harus PPPoE, IPoE DHCP, IPoE Static, atau Bridge".into());
    }
    if spec.kind == "pppoe" && spec.username.trim().is_empty() {
        return Err("username PPPoE wajib diisi".into());
    }
    if let Some(v) = spec.vlan {
        if !(1..=4094).contains(&v) {
            return Err("VLAN harus 1–4094".into());
        }
    }
    if let Some(p) = spec.priority {
        if !(0..=7).contains(&p) {
            return Err("prioritas 802.1p harus 0–7".into());
        }
    }
    if let Some(m) = spec.mtu {
        if !(576..=1500).contains(&m) {
            return Err("MTU/MRU harus 576–1500".into());
        }
    }
    if spec.kind == "ipoe_static" {
        for (label, value) in [
            ("IP static", &spec.static_ip),
            ("subnet mask", &spec.static_mask),
            ("gateway", &spec.static_gateway),
        ] {
            if !valid_ipv4(value) {
                return Err(format!("{label} bukan alamat IPv4 yang valid"));
            }
        }
    }
    if !spec.dns.is_empty() && spec.dns.split(',').any(|d| !valid_ipv4(d.trim())) {
        return Err("DNS harus daftar alamat IPv4 dipisah koma".into());
    }
    for svc in &spec.service_list {
        if !["INTERNET", "TR069", "IPTV", "VOIP", "OTHER"].contains(&svc.as_str()) {
            return Err(format!("service list tidak dikenal: {svc}"));
        }
    }
    for b in &spec.binding {
        if !["LAN1", "LAN2", "LAN3", "LAN4", "SSID1", "SSID5"].contains(&b.as_str()) {
            return Err(format!("binding tidak dikenal: {b}"));
        }
    }
    if let Some(w) = spec.target_wcd {
        if !(1..=16).contains(&w) {
            return Err("WANConnectionDevice tujuan harus 1–16".into());
        }
    }
    Ok(spec)
}

// ---------- Resolusi path dari registry ----------

/// Ambil template parameter `key` untuk koneksi PPP/IP pada WCD+conn tertentu.
/// Registry memakai {i}=nomor WANConnectionDevice dan koneksi `.1` tetap;
/// di sini nomor koneksi diganti sesuai instance hasil AddObject/probe.
/// Bila template utama untuk jenis koneksi lain (mis. Huawei VLAN di
/// WANIPConnection) tetapi alternatifnya cocok, alternatif yang dipakai.
pub fn resolve_path(
    defs: &[ParamDef],
    key: &str,
    wcd: i64,
    conn_object: &str,
    conn: i64,
) -> Option<(String, String)> {
    let def = defs.iter().find(|d| d.key == key && d.enabled)?;
    let mut candidates = vec![def.path_template.clone()];
    candidates.extend(def.alternatives.clone());
    let chosen = candidates
        .iter()
        .find(|p| p.contains(conn_object))
        .cloned()
        .unwrap_or_else(|| candidates[0].clone());
    // Hanya pakai path yang memang untuk jenis koneksi ini, kecuali key
    // generik tanpa segmen koneksi. Ini mencegah VLAN PPP terkirim ke IP.
    if (chosen.contains("WANPPPConnection") && conn_object != "WANPPPConnection")
        || (chosen.contains("WANIPConnection") && conn_object != "WANIPConnection")
    {
        return None;
    }
    let path = chosen.replace("{i}", &wcd.to_string()).replace(
        &format!("{conn_object}.1."),
        &format!("{conn_object}.{conn}."),
    );
    Some((path, def.datatype.clone()))
}

fn def_exists(defs: &[ParamDef], key: &str, conn_object: &str) -> bool {
    resolve_path(defs, key, 1, conn_object, 1).is_some()
}

/// Kemampuan vendor untuk wizard: leaf mana yang terbukti ada di registry.
pub fn capabilities(st: &Arc<AppState>, vendor_id: &str) -> Value {
    let defs = st.effective_parameters(vendor_id);
    let cap = |key: &str| {
        json!({
            "pppoe": def_exists(&defs, key, "WANPPPConnection"),
            "ipoe": def_exists(&defs, key, "WANIPConnection"),
        })
    };
    // Default topologi: ZTE/keluarga CT-COM satu WCD banyak koneksi;
    // Huawei/FiberHome tiap WAN WCD sendiri (kelas B, lihat PATH-REFERENCES).
    let default_target = match vendor_id {
        "huawei" | "fiberhome" => "new_wcd",
        _ => "existing_wcd_1",
    };
    json!({
        "vendor_id": vendor_id,
        "discovery": st.setting_bool("discovery", false),
        "default_target": default_target,
        "vlan": cap("wan_vlan"),
        "vlan_ipoe": cap("wanip_vlan"),
        "service_list": cap("wan_service_list"),
        "binding": cap("wan_binding"),
        "priority": cap("wan_vlan_priority"),
        "binding_note": if vendor_id == "huawei" {
            "Binding Huawei memakai X_HW_LANBIND.*Enable"
        } else if vendor_id == "zte" {
            "Binding ZTE menyertakan path WAN itu sendiri (quirk F670L)"
        } else {
            "Binding memakai leaf LanInterface vendor/generik bila ada di registry"
        },
    })
}

// ---------- Daftar WAN yang diketahui dari parameter tersimpan ----------

pub fn known_wans(st: &Arc<AppState>, device_id: &str) -> Vec<Value> {
    let mut map: BTreeMap<(i64, String, i64), BTreeMap<String, String>> = BTreeMap::new();
    for (path, value, _, _) in db::device_params(&st.db, device_id) {
        let Some(rest) = path.strip_prefix(&format!("{WAN_ROOT}.")) else {
            continue;
        };
        let parts: Vec<&str> = rest.split('.').collect();
        if parts.len() < 4 {
            continue;
        }
        let Ok(wcd) = parts[0].parse::<i64>() else {
            continue;
        };
        let conn_object = parts[1].to_string();
        if conn_object != "WANPPPConnection" && conn_object != "WANIPConnection" {
            continue;
        }
        let Ok(conn) = parts[2].parse::<i64>() else {
            continue;
        };
        let field = parts[3..].join(".");
        map.entry((wcd, conn_object, conn))
            .or_default()
            .insert(field, value);
    }
    map.into_iter()
        .map(|((wcd, conn_object, conn), fields)| {
            let get = |names: &[&str]| {
                names
                    .iter()
                    .find_map(|n| fields.get(*n).cloned())
                    .unwrap_or_default()
            };
            let service = get(&[
                "X_ZTE-COM_ServiceList",
                "X_HW_SERVICELIST",
                "X_FH_ServiceList",
                "X_CT-COM_ServiceList",
                "X_CMCC_ServiceList",
            ]);
            let vlan = get(&[
                "X_ZTE-COM_VlanID",
                "X_HW_VLAN",
                "X_FH_VLAN",
                "X_FH_VLANID",
                "VLANID",
                "VLANId",
                "X_CT-COM_VLANID",
            ]);
            let name = get(&["Name"]);
            let carries_tr069 = service.to_ascii_uppercase().contains("TR069")
                || name.to_ascii_uppercase().contains("TR069")
                || name.to_ascii_uppercase().contains("MGMT");
            json!({
                "wcd": wcd, "conn_object": conn_object, "conn": conn,
                "type": if conn_object == "WANPPPConnection" { "pppoe" } else { "ipoe" },
                "object_path": format!("{WAN_ROOT}.{wcd}.{conn_object}.{conn}."),
                "name": name,
                "enable": get(&["Enable"]),
                "status": get(&["ConnectionStatus"]),
                "ip": get(&["ExternalIPAddress"]),
                "username": get(&["Username"]),
                "connection_type": get(&["ConnectionType"]),
                "addressing_type": get(&["AddressingType"]),
                "nat": get(&["NATEnabled"]),
                "vlan": vlan,
                "service_list": service,
                "carries_tr069": carries_tr069,
                "fields": fields,
            })
        })
        .collect()
}

// ---------- Operasi berurutan ----------

fn op_row(st: &Arc<AppState>, op_id: i64) -> Option<Value> {
    let c = st.db.lock();
    c.query_row(
        "SELECT id,device_id,kind,spec,status,step,steps,object_path,error,created_at,updated_at \
         FROM wan_operations WHERE id=?1",
        params![op_id],
        |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "device_id": r.get::<_, String>(1)?,
                "kind": r.get::<_, String>(2)?,
                "spec": serde_json::from_str::<Value>(&r.get::<_, String>(3)?).unwrap_or(json!({})),
                "status": r.get::<_, String>(4)?, "step": r.get::<_, String>(5)?,
                "steps": serde_json::from_str::<Value>(&r.get::<_, String>(6)?).unwrap_or(json!([])),
                "object_path": r.get::<_, String>(7)?, "error": r.get::<_, String>(8)?,
                "created_at": r.get::<_, i64>(9)?, "updated_at": r.get::<_, i64>(10)?,
            }))
        },
    )
    .ok()
}

pub fn list_operations(st: &Arc<AppState>, device_id: &str) -> Vec<Value> {
    let ids: Vec<i64> = {
        let c = st.db.lock();
        db::collect_rows(
            &c,
            "SELECT id FROM wan_operations WHERE device_id=?1 ORDER BY id DESC LIMIT 10",
            &[&device_id],
            |r| r.get::<_, i64>(0),
        )
    };
    ids.iter().filter_map(|id| op_row(st, *id)).collect()
}

fn create_op(st: &Arc<AppState>, device_id: &str, kind: &str, spec: &Value) -> i64 {
    let c = st.db.lock();
    let _ = c.execute(
        "INSERT INTO wan_operations(device_id,kind,spec,status,step,steps,object_path,error,created_at,updated_at) \
         VALUES(?1,?2,?3,'running','mulai','[]','','',?4,?4)",
        params![device_id, kind, spec.to_string(), now()],
    );
    c.last_insert_rowid()
}

fn log_step(st: &Arc<AppState>, op_id: i64, step: &str, label: &str, status: &str, detail: &str) {
    if let Some(op) = op_row(st, op_id) {
        let mut steps = op["steps"].as_array().cloned().unwrap_or_default();
        steps.push(json!({"step": step, "label": label, "status": status,
            "detail": detail, "at": now()}));
        let c = st.db.lock();
        let _ = c.execute(
            "UPDATE wan_operations SET step=?2,steps=?3,updated_at=?4 WHERE id=?1",
            params![op_id, step, json!(steps).to_string(), now()],
        );
    }
}

fn set_op(st: &Arc<AppState>, op_id: i64, status: &str, error: &str, object_path: Option<&str>) {
    let c = st.db.lock();
    match object_path {
        Some(p) => {
            let _ = c.execute(
                "UPDATE wan_operations SET status=?2,error=?3,object_path=?4,updated_at=?5 WHERE id=?1",
                params![op_id, status, error, p, now()],
            );
        }
        None => {
            let _ = c.execute(
                "UPDATE wan_operations SET status=?2,error=?3,updated_at=?4 WHERE id=?1",
                params![op_id, status, error, now()],
            );
        }
    }
}

fn enqueue_step(
    st: &Arc<AppState>,
    device_id: &str,
    op_id: i64,
    step: &str,
    name: &str,
    mut payload: Value,
) {
    payload["wan_op_id"] = json!(op_id);
    payload["wan_step"] = json!(step);
    st.db.enqueue_task(device_id, name, &payload, 20, "wan-op");
}

fn vendor_defs(st: &Arc<AppState>, device_id: &str) -> (String, Vec<ParamDef>) {
    let vendor = db::get_device(&st.db, device_id)
        .and_then(|d| d["vendor_id"].as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "generic-tr098".into());
    let defs = st.effective_parameters(&vendor);
    (vendor, defs)
}

/// Nilai Set batch-1 (Enable=false) untuk WAN baru/edit.
fn set_values(
    st: &Arc<AppState>,
    device_id: &str,
    spec: &WanSpec,
    wcd: i64,
    conn: i64,
    include_enable_false: bool,
) -> Vec<Value> {
    let (vendor, defs) = vendor_defs(st, device_id);
    let obj = spec.conn_object();
    let mut values: Vec<Value> = Vec::new();
    macro_rules! push {
        ($key:expr, $value:expr) => {
            if let Some((path, datatype)) = resolve_path(&defs, $key, wcd, obj, conn) {
                values.push(json!([path, $value, datatype]));
            }
        };
    }
    let (enable_key, name_key, type_key, nat_key) = if spec.is_ppp() {
        (
            "wan_enable",
            "wan_name",
            "wan_connection_type",
            "wan_nat_enable",
        )
    } else {
        (
            "wanip_enable",
            "wanip_name",
            "wanip_connection_type",
            "wanip_nat_enable",
        )
    };
    if include_enable_false {
        push!(enable_key, json!("0"));
    }
    push!(type_key, json!(spec.connection_type()));
    let name = if spec.name.trim().is_empty() {
        match spec.vlan {
            Some(v) => format!(
                "{}_{}_R_VID_{}",
                wcd,
                if spec.service_list.iter().any(|s| s == "VOIP") {
                    "VOIP"
                } else {
                    "INTERNET"
                },
                v
            ),
            None => format!("{wcd}_INTERNET_R"),
        }
    } else {
        spec.name.trim().to_string()
    };
    push!(name_key, json!(name));
    if !spec.is_bridge() {
        push!(nat_key, json!(if spec.nat { "1" } else { "0" }));
    }
    if !spec.service_list.is_empty() {
        push!("wan_service_list", json!(spec.service_list.join(",")));
    }
    if let Some(v) = spec.vlan {
        push!(
            if spec.is_ppp() {
                "wan_vlan"
            } else {
                "wanip_vlan"
            },
            json!(v.to_string())
        );
    }
    if let Some(p) = spec.priority {
        push!("wan_vlan_priority", json!(p.to_string()));
    }
    // Binding: bentuknya beda per vendor.
    if !spec.binding.is_empty() {
        if vendor == "huawei" {
            let base = format!("{WAN_ROOT}.{wcd}.{obj}.{conn}.X_HW_LANBIND.");
            for b in &spec.binding {
                let leaf = match b.as_str() {
                    "LAN1" => "Lan1Enable",
                    "LAN2" => "Lan2Enable",
                    "LAN3" => "Lan3Enable",
                    "LAN4" => "Lan4Enable",
                    "SSID1" => "SSID1Enable",
                    "SSID5" => "SSID5Enable",
                    _ => continue,
                };
                values.push(json!([format!("{base}{leaf}"), "1", "xsd:unsignedInt"]));
            }
        } else {
            let mut paths: Vec<String> = Vec::new();
            // Quirk F670L/ZTE: binding menyertakan path WAN itu sendiri.
            if vendor == "zte" {
                paths.push(format!("{WAN_ROOT}.{wcd}.{obj}.{conn}"));
            }
            for b in &spec.binding {
                paths.push(match b.as_str() {
                    "LAN1" => {
                        "InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.1".into()
                    }
                    "LAN2" => {
                        "InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.2".into()
                    }
                    "LAN3" => {
                        "InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.3".into()
                    }
                    "LAN4" => {
                        "InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.4".into()
                    }
                    "SSID1" => "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1".into(),
                    "SSID5" => "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5".into(),
                    _ => continue,
                });
            }
            push!("wan_binding", json!(paths.join(",")));
        }
    }
    if spec.kind == "pppoe" {
        push!("wan_username", json!(spec.username.trim()));
        if !spec.password.is_empty() {
            push!("wan_password", json!(spec.password));
        }
    }
    if !spec.is_ppp() {
        let addressing = if spec.kind == "ipoe_static" {
            "Static"
        } else {
            "DHCP"
        };
        push!("wanip_addressing_type", json!(addressing));
        if spec.kind == "ipoe_static" {
            push!("wanip_ip", json!(spec.static_ip));
            push!("wanip_mask", json!(spec.static_mask));
            push!("wanip_gateway", json!(spec.static_gateway));
        }
        if !spec.dns.is_empty() {
            push!("wanip_dns", json!(spec.dns.replace(' ', "")));
        }
    }
    if let Some(m) = spec.mtu {
        push!(
            if spec.is_ppp() {
                "wan_mtu"
            } else {
                "wanip_mtu"
            },
            json!(m.to_string())
        );
    }
    values
}

fn verify_items(
    st: &Arc<AppState>,
    device_id: &str,
    spec: &WanSpec,
    wcd: i64,
    conn: i64,
) -> Vec<Value> {
    let (_, defs) = vendor_defs(st, device_id);
    let obj = spec.conn_object();
    let keys: &[&str] = if spec.is_ppp() {
        &[
            "wan_enable",
            "wan_name",
            "wan_connection_type",
            "wan_status",
            "wan_ip",
            "wan_username",
            "wan_vlan",
            "wan_service_list",
        ]
    } else {
        &[
            "wanip_enable",
            "wanip_name",
            "wanip_connection_type",
            "wanip_status",
            "wanip_ip",
            "wanip_addressing_type",
            "wanip_vlan",
            "wan_service_list",
        ]
    };
    keys.iter()
        .filter_map(|k| {
            resolve_path(&defs, k, wcd, obj, conn).map(|(path, _)| {
                json!({"logical": format!("wan-verify:{path}"), "key": k,
                    "path": path, "alternatives": [], "transform": "none"})
            })
        })
        .collect()
}

pub fn start_create(st: &Arc<AppState>, device_id: &str, spec: &WanSpec) -> i64 {
    let op_id = create_op(st, device_id, "create", &spec.to_json());
    match spec.target_wcd {
        Some(wcd) => {
            log_step(
                st,
                op_id,
                "add_conn",
                &format!("Tambah {} di WANConnectionDevice.{wcd}", spec.conn_object()),
                "running",
                "",
            );
            enqueue_step(
                st,
                device_id,
                op_id,
                "add_conn",
                "addObject",
                json!({"kind": "add", "object": format!("{WAN_ROOT}.{wcd}.{}.", spec.conn_object()),
                    "wan_wcd": wcd}),
            );
        }
        None => {
            log_step(
                st,
                op_id,
                "add_wcd",
                "Tambah WANConnectionDevice baru",
                "running",
                "",
            );
            enqueue_step(
                st,
                device_id,
                op_id,
                "add_wcd",
                "addObject",
                json!({"kind": "add", "object": format!("{WAN_ROOT}.")}),
            );
        }
    }
    op_id
}

pub fn start_edit(st: &Arc<AppState>, device_id: &str, spec: &WanSpec, wcd: i64, conn: i64) -> i64 {
    let mut spec_json = spec.to_json();
    spec_json["edit_wcd"] = json!(wcd);
    spec_json["edit_conn"] = json!(conn);
    let op_id = create_op(st, device_id, "edit", &spec_json);
    let object = format!("{WAN_ROOT}.{wcd}.{}.{conn}.", spec.conn_object());
    set_op(st, op_id, "running", "", Some(&object));
    log_step(st, op_id, "set_batch", "Kirim perubahan WAN", "running", "");
    let values = set_values(st, device_id, spec, wcd, conn, false);
    enqueue_step(
        st,
        device_id,
        op_id,
        "set_batch",
        "setParameterValues",
        json!({"kind": "set", "values": values, "wan_wcd": wcd, "wan_conn": conn}),
    );
    op_id
}

pub fn start_delete(st: &Arc<AppState>, device_id: &str, object_path: &str, label: &str) -> i64 {
    let op_id = create_op(
        st,
        device_id,
        "delete",
        &json!({"object_path": object_path, "label": label}),
    );
    set_op(st, op_id, "running", "", Some(object_path));
    log_step(
        st,
        op_id,
        "delete_object",
        &format!("Hapus {label}"),
        "running",
        object_path,
    );
    enqueue_step(
        st,
        device_id,
        op_id,
        "delete_object",
        "deleteObject",
        json!({"kind": "delete", "object": object_path}),
    );
    op_id
}

fn probe_items(
    st: &Arc<AppState>,
    device_id: &str,
    wcd: i64,
    conn_object: &str,
    conn: i64,
) -> Vec<Value> {
    let (_, defs) = vendor_defs(st, device_id);
    let keys: &[&str] = if conn_object == "WANPPPConnection" {
        &[
            "wan_enable",
            "wan_name",
            "wan_connection_type",
            "wan_connection_type",
            "wan_status",
            "wan_ip",
            "wan_username",
            "wan_nat_enable",
            "wan_vlan",
            "wan_service_list",
            "wan_binding",
        ]
    } else {
        &[
            "wanip_enable",
            "wanip_name",
            "wanip_connection_type",
            "wanip_connection_type",
            "wanip_status",
            "wanip_ip",
            "wanip_addressing_type",
            "wanip_nat_enable",
            "wanip_vlan",
            "wan_service_list",
            "wan_binding",
        ]
    };
    // Satu batch per koneksi: instance yang tidak ada fault 9005 untuk
    // batch itu saja, tidak menggagalkan pembacaan koneksi lain.
    keys.iter()
        .filter_map(|k| {
            resolve_path(&defs, k, wcd, conn_object, conn).map(|(path, _)| {
                json!({"logical": format!("wan-probe:{path}"), "key": k,
                    "path": path, "alternatives": [], "transform": "none"})
            })
        })
        .collect()
}

pub fn start_probe(st: &Arc<AppState>, device_id: &str) -> i64 {
    let discovery = st.setting_bool("discovery", false);
    let op_id = create_op(
        st,
        device_id,
        "probe",
        &json!({"discovery": discovery, "max_wcd": MAX_PROBE_WCD}),
    );
    if discovery {
        log_step(
            st,
            op_id,
            "probe_names",
            "Discovery subtree WAN (GetParameterNames)",
            "running",
            "Discovery aktif di Pengaturan",
        );
        enqueue_step(
            st,
            device_id,
            op_id,
            "probe_names",
            "getParameterNames",
            json!({"kind": "get_names", "path": format!("{WAN_ROOT}."), "next_level": false}),
        );
    } else {
        log_step(
            st,
            op_id,
            "probe_1_ppp_1",
            "Probe WANConnectionDevice.1 (whitelist, discovery mati)",
            "running",
            "",
        );
        enqueue_step(
            st,
            device_id,
            op_id,
            "probe_1_ppp_1",
            "getParameterValues",
            json!({"kind": "get", "items": probe_items(st, device_id, 1, "WANPPPConnection", 1)}),
        );
    }
    op_id
}

fn next_probe_step(step: &str) -> Option<(String, i64, &'static str, i64)> {
    // probe_{wcd}_{ppp|ip}_{conn}: WCD 1..=4, PPP/IP, koneksi 1..=2
    // (topologi ZTE: banyak WANPPPConnection di satu WANConnectionDevice).
    let parts: Vec<&str> = step.split('_').collect();
    if parts.len() != 4 {
        return None;
    }
    let wcd: i64 = parts[1].parse().ok()?;
    let conn: i64 = parts[3].parse().ok()?;
    if conn < 2 {
        let obj = if parts[2] == "ppp" {
            "WANPPPConnection"
        } else {
            "WANIPConnection"
        };
        Some((
            format!("probe_{wcd}_{}_{}", parts[2], conn + 1),
            wcd,
            obj,
            conn + 1,
        ))
    } else if parts[2] == "ppp" {
        Some((format!("probe_{wcd}_ip_1"), wcd, "WANIPConnection", 1))
    } else if wcd < MAX_PROBE_WCD {
        Some((
            format!("probe_{}_ppp_1", wcd + 1),
            wcd + 1,
            "WANPPPConnection",
            1,
        ))
    } else {
        None
    }
}

/// Dipanggil CWMP sesudah respons/fault task yang membawa wan_op_id.
/// Mengembalikan true bila task ini milik operasi WAN (anti-fault generik
/// tidak boleh ikut campur: fault probe = instance tidak ada).
pub fn on_task_result(
    st: &Arc<AppState>,
    device_id: &str,
    payload: &Value,
    outcome: &Result<Value, String>,
) -> bool {
    let Some(op_id) = payload["wan_op_id"].as_i64() else {
        return false;
    };
    let step = payload["wan_step"].as_str().unwrap_or("").to_string();
    let Some(op) = op_row(st, op_id) else {
        return true;
    };
    let kind = op["kind"].as_str().unwrap_or("").to_string();
    let spec = WanSpec::from_json(&op["spec"]);

    // Probe: fault per langkah bukan kegagalan operasi.
    if kind == "probe" {
        match outcome {
            Ok(result) => {
                let detail = if step == "probe_names" {
                    format!(
                        "{} nama parameter terbaca",
                        result["count"].as_i64().unwrap_or(0)
                    )
                } else {
                    format!("{} nilai terbaca", result["count"].as_i64().unwrap_or(0))
                };
                log_step(st, op_id, &step, "Probe selesai", "done", &detail);
            }
            Err(e) => log_step(
                st,
                op_id,
                &step,
                "Instance tidak ada / ditolak",
                "skipped",
                e,
            ),
        }
        if step == "probe_names" {
            // Sesudah discovery, baca field WAN yang ditemukan via probe whitelist.
            log_step(st, op_id, "probe_1_ppp_1", "Baca field WAN", "running", "");
            enqueue_step(
                st,
                device_id,
                op_id,
                "probe_1_ppp_1",
                "getParameterValues",
                json!({"kind": "get", "items": probe_items(st, device_id, 1, "WANPPPConnection", 1)}),
            );
            return true;
        }
        match next_probe_step(&step) {
            Some((next, wcd, obj, conn)) => {
                enqueue_step(
                    st,
                    device_id,
                    op_id,
                    &next,
                    "getParameterValues",
                    json!({"kind": "get", "items": probe_items(st, device_id, wcd, obj, conn)}),
                );
            }
            None => {
                log_step(st, op_id, "selesai", "Daftar WAN diperbarui", "done", "");
                set_op(st, op_id, "done", "", None);
            }
        }
        return true;
    }

    if let Err(e) = outcome {
        // Verifikasi hapus: fault saat baca balik = objek memang sudah hilang.
        if step == "verify_delete" {
            log_step(st, op_id, &step, "Objek terkonfirmasi hilang", "done", e);
            set_op(st, op_id, "done", "", None);
            return true;
        }
        let object = op["object_path"].as_str().unwrap_or("").to_string();
        let partial = kind == "create" && !object.is_empty();
        log_step(
            st,
            op_id,
            &step,
            "Langkah gagal",
            "failed",
            &format!(
                "{e}{}",
                if partial {
                    " — WAN setengah jadi masih ada, bisa dihapus dari tombol rollback"
                } else {
                    ""
                }
            ),
        );
        set_op(
            st,
            op_id,
            if partial { "partial" } else { "failed" },
            e,
            None,
        );
        return true;
    }
    let result = outcome.as_ref().unwrap();
    match (kind.as_str(), step.as_str()) {
        ("create", "add_wcd") => {
            let Some(wcd) = result["instance"]
                .as_str()
                .and_then(|s| s.parse::<i64>().ok())
            else {
                log_step(
                    st,
                    op_id,
                    &step,
                    "InstanceNumber tidak terbaca",
                    "failed",
                    "",
                );
                set_op(
                    st,
                    op_id,
                    "failed",
                    "AddObjectResponse tanpa InstanceNumber",
                    None,
                );
                return true;
            };
            let object = format!("{WAN_ROOT}.{wcd}.");
            set_op(st, op_id, "running", "", Some(&object));
            log_step(
                st,
                op_id,
                &step,
                &format!("WANConnectionDevice.{wcd} tercipta"),
                "done",
                &object,
            );
            log_step(
                st,
                op_id,
                "add_conn",
                &format!("Tambah {}", spec.conn_object()),
                "running",
                "",
            );
            enqueue_step(
                st,
                device_id,
                op_id,
                "add_conn",
                "addObject",
                json!({"kind": "add",
                    "object": format!("{WAN_ROOT}.{wcd}.{}.", spec.conn_object()),
                    "wan_wcd": wcd}),
            );
        }
        ("create", "add_conn") => {
            let wcd = payload["wan_wcd"].as_i64().unwrap_or(1);
            let Some(conn) = result["instance"]
                .as_str()
                .and_then(|s| s.parse::<i64>().ok())
            else {
                log_step(
                    st,
                    op_id,
                    &step,
                    "InstanceNumber tidak terbaca",
                    "failed",
                    "",
                );
                set_op(
                    st,
                    op_id,
                    "partial",
                    "AddObjectResponse tanpa InstanceNumber",
                    None,
                );
                return true;
            };
            let object = format!("{WAN_ROOT}.{wcd}.{}.{conn}.", spec.conn_object());
            set_op(st, op_id, "running", "", Some(&object));
            log_step(
                st,
                op_id,
                &step,
                &format!("{}.{conn} tercipta", spec.conn_object()),
                "done",
                &object,
            );
            log_step(
                st,
                op_id,
                "set_batch",
                "Isi parameter WAN (Enable masih mati)",
                "running",
                "",
            );
            let values = set_values(st, device_id, &spec, wcd, conn, true);
            enqueue_step(
                st,
                device_id,
                op_id,
                "set_batch",
                "setParameterValues",
                json!({"kind": "set", "values": values, "wan_wcd": wcd, "wan_conn": conn}),
            );
        }
        ("create", "set_batch") | ("edit", "set_batch") => {
            let wcd = payload["wan_wcd"].as_i64().unwrap_or(1);
            let conn = payload["wan_conn"].as_i64().unwrap_or(1);
            log_step(st, op_id, &step, "Parameter WAN terkirim", "done", "");
            if spec.enable {
                let (_, defs) = vendor_defs(st, device_id);
                let enable_key = if spec.is_ppp() {
                    "wan_enable"
                } else {
                    "wanip_enable"
                };
                if let Some((path, datatype)) =
                    resolve_path(&defs, enable_key, wcd, spec.conn_object(), conn)
                {
                    log_step(
                        st,
                        op_id,
                        "enable",
                        "Aktifkan WAN (Enable terakhir)",
                        "running",
                        "",
                    );
                    enqueue_step(
                        st,
                        device_id,
                        op_id,
                        "enable",
                        "setParameterValues",
                        json!({"kind": "set", "values": [[path, "1", datatype]],
                            "wan_wcd": wcd, "wan_conn": conn}),
                    );
                    return true;
                }
            }
            enqueue_verify(st, device_id, op_id, &spec, wcd, conn);
        }
        ("create", "enable") | ("edit", "enable") => {
            let wcd = payload["wan_wcd"].as_i64().unwrap_or(1);
            let conn = payload["wan_conn"].as_i64().unwrap_or(1);
            log_step(st, op_id, &step, "WAN diaktifkan", "done", "");
            enqueue_verify(st, device_id, op_id, &spec, wcd, conn);
        }
        ("create", "verify") | ("edit", "verify") => {
            log_step(
                st,
                op_id,
                &step,
                "Verifikasi baca balik selesai",
                "done",
                &format!(
                    "{} nilai terbaca; status/IP ada di daftar WAN",
                    result["count"].as_i64().unwrap_or(0)
                ),
            );
            set_op(st, op_id, "done", "", None);
        }
        ("delete", "delete_object") => {
            log_step(st, op_id, &step, "DeleteObject terkirim", "done", "");
            let object = op["object_path"].as_str().unwrap_or("").to_string();
            // Baca balik Enable di bawah objek yang dihapus; fault = hilang.
            let probe_path =
                if object.contains("WANPPPConnection") || object.contains("WANIPConnection") {
                    format!("{object}Enable")
                } else {
                    format!("{object}WANPPPConnection.1.Enable")
                };
            log_step(
                st,
                op_id,
                "verify_delete",
                "Verifikasi objek hilang",
                "running",
                "",
            );
            enqueue_step(
                st,
                device_id,
                op_id,
                "verify_delete",
                "getParameterValues",
                json!({"kind": "get", "items": [{
                    "logical": format!("wan-verify-delete:{probe_path}"),
                    "key": "wan_enable", "path": probe_path,
                    "alternatives": [], "transform": "none"}]}),
            );
        }
        ("delete", "verify_delete") => {
            // Masih terbaca: perangkat mengaku hapus tapi objek masih ada
            // (quirk FiberHome). Laporkan jujur, jangan klaim berhasil.
            log_step(
                st,
                op_id,
                &step,
                "Objek masih terbaca sesudah DeleteObject",
                "failed",
                "perangkat mungkin mengunci objek WAN; cek tree dump unit ini",
            );
            set_op(
                st,
                op_id,
                "failed",
                "objek WAN masih ada sesudah DeleteObject",
                None,
            );
        }
        _ => {
            log_step(st, op_id, &step, "Langkah selesai", "done", "");
            set_op(st, op_id, "done", "", None);
        }
    }
    true
}

fn enqueue_verify(
    st: &Arc<AppState>,
    device_id: &str,
    op_id: i64,
    spec: &WanSpec,
    wcd: i64,
    conn: i64,
) {
    log_step(
        st,
        op_id,
        "verify",
        "Verifikasi baca balik status/IP",
        "running",
        "",
    );
    enqueue_step(
        st,
        device_id,
        op_id,
        "verify",
        "getParameterValues",
        json!({"kind": "get", "items": verify_items(st, device_id, spec, wcd, conn),
            "wan_wcd": wcd, "wan_conn": conn}),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validasi_spec_wan() {
        assert!(validate_spec(&json!({"kind":"pppoe","username":"a@isp","vlan":100})).is_ok());
        assert!(validate_spec(&json!({"kind":"pppoe"})).is_err());
        assert!(
            validate_spec(&json!({"kind":"ipoe_static","static_ip":"10.0.0.2",
            "static_mask":"255.255.255.0","static_gateway":"10.0.0.1"}))
            .is_ok()
        );
        assert!(validate_spec(&json!({"kind":"ipoe_static","static_ip":"bukan-ip"})).is_err());
        assert!(validate_spec(&json!({"kind":"pppoe","username":"x","vlan":5000})).is_err());
    }
}
