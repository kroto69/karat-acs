//! Registry vendor/parameter data-driven: match vendor, pewarisan parameter,
//! transform nilai optik, dan seed/import/export profil TOML/JSON.
//!
//! Database adalah sumber kebenaran runtime sesudah seed; file `profiles/*.toml`
//! hanya seed/reload/import/export. Parameter vendor dengan key sama menimpa
//! warisan generic, sedangkan `enabled=false` adalah tombstone.

use crate::db::{self, now, Db};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Vendor {
    pub id: String,
    pub name: String,
    pub data_model: String,
    pub extends: String,
    pub priority: i64,
    pub enabled: bool,
    pub builtin: bool,
    pub match_oui: Vec<String>,
    pub match_manufacturer: Vec<String>,
    pub match_model: Vec<String>,
    pub notes: String,
}
impl Default for Vendor {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            data_model: "tr098".into(),
            extends: String::new(),
            priority: 0,
            enabled: true,
            builtin: false,
            match_oui: vec![],
            match_manufacturer: vec![],
            match_model: vec![],
            notes: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ParamDef {
    pub id: i64,
    pub vendor_id: String, // "" = global, berlaku semua vendor (di-override vendor)
    pub key: String,
    pub label: String,
    pub group: String,
    /// core (tiap periodic) | standard (boot/berkala/manual) | detail (eksplisit saja)
    #[serde(default = "default_tier")]
    pub tier: String,
    pub path_template: String,
    pub alternatives: Vec<String>,
    pub instances: Vec<i64>,
    pub datatype: String,
    pub writable: bool,
    pub transform: String,
    pub unit: String,
    pub validation: Value,
    pub sort: i64,
    pub enabled: bool,
    pub builtin: bool,
}
pub fn default_tier() -> String {
    "standard".into()
}
pub const TIERS: &[&str] = &["core", "standard", "detail"];
/// Apakah parameter tier `tier` ikut mode refresh `mode` (core|standard|detail)?
pub fn tier_included(tier: &str, mode: &str) -> bool {
    match mode {
        "core" => tier == "core",
        "standard" => tier == "core" || tier == "standard",
        _ => true, // detail/full: semua
    }
}
impl Default for ParamDef {
    fn default() -> Self {
        Self {
            id: 0,
            vendor_id: String::new(),
            key: String::new(),
            label: String::new(),
            group: "summary".into(),
            tier: default_tier(),
            path_template: String::new(),
            alternatives: vec![],
            instances: vec![1],
            datatype: "xsd:string".into(),
            writable: false,
            transform: "none".into(),
            unit: String::new(),
            validation: json!({}),
            sort: 0,
            enabled: true,
            builtin: false,
        }
    }
}

pub const TRANSFORMS: &[&str] = &[
    "none",
    "dbm",
    "dbm_auto",
    "hundredths_dbm",
    "uw01",
    "div10",
    "div100",
    "div1000",
    "bool",
    "int",
    "float",
];
pub const GROUPS: &[&str] = &[
    "summary", "optical", "wan", "wlan", "lan", "hosts", "user", "custom",
];

/// Normalisasi nilai optik dll. Mengembalikan angka bila bisa.
pub fn apply_transform(transform: &str, raw: &str) -> Option<f64> {
    let v: f64 = raw.trim().parse().ok()?;
    match transform {
        "dbm" | "float" | "int" | "none" => Some(v),
        // Satuan optik vendor tidak seragam: dBm desimal langsung (-50..+10),
        // per-seratus dBm (<= -50, mis. -2155), atau 0.1 uW SFF-8472 (>10).
        // TX positif kecil (+2.59 dBm) tetap dibaca dBm, bukan uW.
        "dbm_auto" => {
            if (-50.0..=10.0).contains(&v) {
                Some(v)
            } else if (-5000.0..=-50.0).contains(&v) {
                Some(v / 100.0)
            } else if v > 10.0 {
                Some(10.0 * (v * 0.0001).log10())
            } else {
                None
            }
        }
        "hundredths_dbm" => Some(v / 100.0),
        "uw01" => {
            // satuan 0.1 uW (SFF-8472) -> dBm
            if v <= 0.0 {
                None
            } else {
                Some(10.0 * (v * 0.0001).log10())
            }
        }
        "div10" => Some(v / 10.0),
        "div100" => Some(v / 100.0),
        "div1000" => Some(v / 1000.0),
        _ => Some(v),
    }
}
/// Sanitasi RX/TX: di luar -50..+10 dBm dianggap sampah/sentinel.
pub fn sanitize_dbm(v: f64) -> Option<f64> {
    if (-50.0..=10.0).contains(&v) {
        Some((v * 100.0).round() / 100.0)
    } else {
        None
    }
}

/// Glob sederhana: * = apa saja, case-insensitive.
pub fn glob_match(pattern: &str, value: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let v = value.to_ascii_lowercase();
    if !p.contains('*') {
        return p == v;
    }
    let parts: Vec<&str> = p.split('*').collect();
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            if !v[pos..].starts_with(part) {
                return false;
            }
            pos += part.len();
        } else if i == parts.len() - 1 {
            return v[pos..].ends_with(part) && v.len() - part.len() >= pos;
        } else {
            match v[pos..].find(part) {
                Some(idx) => pos += idx + part.len(),
                None => return false,
            }
        }
    }
    true
}

pub fn list_vendors(db: &Db) -> Vec<Vendor> {
    let c = db.lock();
    let mut st = match c.prepare(
        "SELECT id,name,data_model,extends_id,priority,enabled,builtin,\
        match_oui,match_manufacturer,match_model,notes FROM vendors ORDER BY priority DESC,id",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    let rows = st.query_map([], |r| {
        let j = |i: usize| -> Vec<String> {
            let s: String = r.get(i).unwrap_or_else(|_| "[]".into());
            serde_json::from_str(&s).unwrap_or_default()
        };
        Ok(Vendor {
            id: r.get(0)?,
            name: r.get(1)?,
            data_model: r.get(2)?,
            extends: r.get(3)?,
            priority: r.get(4)?,
            enabled: r.get::<_, i64>(5)? != 0,
            builtin: r.get::<_, i64>(6)? != 0,
            match_oui: j(7),
            match_manufacturer: j(8),
            match_model: j(9),
            notes: r.get(10)?,
        })
    });
    match rows {
        Ok(it) => it.filter_map(|r| r.ok()).collect(),
        Err(_) => vec![],
    }
}
pub fn get_vendor(db: &Db, id: &str) -> Option<Vendor> {
    list_vendors(db).into_iter().find(|v| v.id == id)
}
pub fn upsert_vendor(db: &Db, v: &Vendor) -> Result<(), String> {
    if v.id.is_empty()
        || !v
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("id vendor hanya boleh huruf/angka/-/_".into());
    }
    if v.extends == v.id {
        return Err("vendor tidak boleh extends dirinya sendiri".into());
    }
    let c = db.lock();
    c.execute("INSERT INTO vendors(id,name,data_model,extends_id,priority,enabled,builtin,match_oui,match_manufacturer,match_model,notes,updated_at)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
        ON CONFLICT(id) DO UPDATE SET name=?2,data_model=?3,extends_id=?4,priority=?5,enabled=?6,match_oui=?8,match_manufacturer=?9,match_model=?10,notes=?11,updated_at=?12",
        params![v.id, v.name, v.data_model, v.extends, v.priority, v.enabled as i64, v.builtin as i64,
            serde_json::to_string(&v.match_oui).unwrap_or_else(|_| "[]".into()), serde_json::to_string(&v.match_manufacturer).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&v.match_model).unwrap_or_else(|_| "[]".into()), v.notes, now()])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn list_parameters(db: &Db, vendor_id: Option<&str>) -> Vec<ParamDef> {
    let c = db.lock();
    let sql_all = "SELECT id,vendor_id,key,label,grp,tier,path_template,alternatives,instances,datatype,writable,transform,unit,validation,sort,enabled,builtin FROM parameters ORDER BY vendor_id,sort,key";
    let sql_one = "SELECT id,vendor_id,key,label,grp,tier,path_template,alternatives,instances,datatype,writable,transform,unit,validation,sort,enabled,builtin FROM parameters WHERE vendor_id=?1 ORDER BY sort,key";
    let map_row = |r: &rusqlite::Row| -> rusqlite::Result<ParamDef> {
        Ok(ParamDef {
            id: r.get(0)?,
            vendor_id: r.get(1)?,
            key: r.get(2)?,
            label: r.get(3)?,
            group: r.get(4)?,
            tier: {
                let t: String = r.get(5)?;
                if TIERS.contains(&t.as_str()) {
                    t
                } else {
                    default_tier()
                }
            },
            path_template: r.get(6)?,
            alternatives: serde_json::from_str(&r.get::<_, String>(7)?).unwrap_or_default(),
            instances: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_else(|_| vec![1]),
            datatype: r.get(9)?,
            writable: r.get::<_, i64>(10)? != 0,
            transform: r.get(11)?,
            unit: r.get(12)?,
            validation: serde_json::from_str(&r.get::<_, String>(13)?).unwrap_or(json!({})),
            sort: r.get(14)?,
            enabled: r.get::<_, i64>(15)? != 0,
            builtin: r.get::<_, i64>(16)? != 0,
        })
    };
    match vendor_id {
        Some(vendor_id) => db::collect_rows(&c, sql_one, &[&vendor_id], map_row),
        None => db::collect_rows(&c, sql_all, &[], map_row),
    }
}
pub fn upsert_parameter(db: &Db, p: &ParamDef) -> Result<i64, String> {
    if p.key.is_empty() {
        return Err("key parameter wajib".into());
    }
    if p.enabled && p.path_template.is_empty() {
        return Err("path_template wajib (atau disable untuk tombstone)".into());
    }
    if !TIERS.contains(&p.tier.as_str()) {
        return Err(format!(
            "tier tidak dikenal: {} (pilihan: core, standard, detail)",
            p.tier
        ));
    }
    if !TRANSFORMS.contains(&p.transform.as_str()) {
        return Err(format!(
            "transform tidak dikenal: {} (pilihan: {})",
            p.transform,
            TRANSFORMS.join(", ")
        ));
    }
    let c = db.lock();
    c.execute("INSERT INTO parameters(vendor_id,key,label,grp,tier,path_template,alternatives,instances,datatype,writable,transform,unit,validation,sort,enabled,builtin)
        VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
        ON CONFLICT(vendor_id,key) DO UPDATE SET label=?3,grp=?4,tier=?5,path_template=?6,alternatives=?7,instances=?8,datatype=?9,writable=?10,transform=?11,unit=?12,validation=?13,sort=?14,enabled=?15",
        params![p.vendor_id, p.key, p.label, p.group, p.tier, p.path_template,
            serde_json::to_string(&p.alternatives).unwrap_or_else(|_| "[]".into()), serde_json::to_string(&p.instances).unwrap_or_else(|_| "[1]".into()),
            p.datatype, p.writable as i64, p.transform, p.unit, p.validation.to_string(),
            p.sort, p.enabled as i64, p.builtin as i64])
        .map_err(|e| e.to_string())?;
    Ok(c.last_insert_rowid())
}

/// Rantai pewarisan vendor: [generic..., vendor] (root dulu).
pub fn vendor_chain(db: &Db, vendor_id: &str) -> Vec<Vendor> {
    let all: HashMap<String, Vendor> = list_vendors(db)
        .into_iter()
        .map(|v| (v.id.clone(), v))
        .collect();
    let mut chain = Vec::new();
    let mut cur = vendor_id.to_string();
    let mut seen = std::collections::HashSet::new();
    while let Some(v) = all.get(&cur) {
        if !seen.insert(cur.clone()) {
            break;
        } // anti siklus
        chain.push(v.clone());
        if v.extends.is_empty() {
            break;
        }
        cur = v.extends.clone();
    }
    chain.reverse();
    chain
}

/// Parameter efektif untuk vendor: global -> rantai pewarisan -> vendor.
pub fn effective_parameters(db: &Db, vendor_id: &str) -> Vec<ParamDef> {
    let mut map: HashMap<String, ParamDef> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let apply =
        |defs: Vec<ParamDef>, map: &mut HashMap<String, ParamDef>, order: &mut Vec<String>| {
            for d in defs {
                if !map.contains_key(&d.key) {
                    order.push(d.key.clone());
                }
                map.insert(d.key.clone(), d);
            }
        };
    apply(list_parameters(db, Some("")), &mut map, &mut order);
    for v in vendor_chain(db, vendor_id) {
        apply(list_parameters(db, Some(&v.id)), &mut map, &mut order);
    }
    let mut out: Vec<ParamDef> = order.iter().filter_map(|k| map.remove(k)).collect();
    out.sort_by(|a, b| (a.sort, &a.key).cmp(&(b.sort, &b.key)));
    out
}

/// Cocokkan device ke vendor. Skor: OUI 100, manufacturer 50, model 50.
pub fn match_vendor(
    db: &Db,
    oui: &str,
    manufacturer: &str,
    model: &str,
    data_model: &str,
) -> String {
    match_vendor_in(&list_vendors(db), oui, manufacturer, model, data_model)
}
pub fn match_vendor_in(
    vendors: &[Vendor],
    oui: &str,
    manufacturer: &str,
    model: &str,
    data_model: &str,
) -> String {
    let mut best: Option<(i64, i64, String)> = None;
    for v in vendors.iter().cloned() {
        if !v.enabled {
            continue;
        }
        if v.match_oui.is_empty() && v.match_manufacturer.is_empty() && v.match_model.is_empty() {
            continue;
        }
        let mut score = 0i64;
        if v.match_oui.iter().any(|p| glob_match(p, oui)) {
            score += 100;
        }
        if v.match_manufacturer
            .iter()
            .any(|p| glob_match(p, manufacturer))
        {
            score += 50;
        }
        if v.match_model.iter().any(|p| glob_match(p, model)) {
            score += 50;
        }
        if score == 0 {
            continue;
        }
        let cand = (score, v.priority, v.id.clone());
        if best
            .as_ref()
            .map(|b| (cand.0, cand.1) > (b.0, b.1))
            .unwrap_or(true)
        {
            best = Some(cand);
        }
    }
    if let Some((_, _, id)) = best {
        return id;
    }
    // fallback generic sesuai data model — tidak boleh gagal total
    let generic = if data_model == "tr181" {
        "generic-tr181"
    } else {
        "generic-tr098"
    };
    if vendors.iter().any(|v| v.id == generic) {
        generic.to_string()
    } else if data_model == "tr181" {
        "generic-tr098".into()
    } else {
        generic.into()
    }
}

// ---------- Profil TOML: seed / reload / export / import ----------
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileFile {
    pub vendor: Vendor,
    #[serde(default)]
    pub parameters: Vec<ParamDef>,
}

pub fn seed_profiles(db: &Db, dir: &str, force: bool) -> Result<Vec<String>, String> {
    let mut report = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => return Err(format!("folder profiles {dir}: {e}")),
    };
    let mut files: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "toml").unwrap_or(false))
        .collect();
    files.sort();
    for f in files {
        let text = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        match import_profile_toml(db, &text, true, force) {
            Ok(id) => report.push(format!(
                "{} -> {id}",
                f.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| f.display().to_string())
            )),
            Err(e) => report.push(format!("{} GAGAL: {e}", f.display())),
        }
    }
    Ok(report)
}

/// Import satu profil. force=false: vendor yang sudah ada tidak ditimpa (seed first-run).
pub fn import_profile_toml(
    db: &Db,
    text: &str,
    builtin: bool,
    force: bool,
) -> Result<String, String> {
    let mut pf: ProfileFile = toml::from_str(text).map_err(|e| format!("TOML tidak valid: {e}"))?;
    pf.vendor.builtin = builtin;
    if !force && get_vendor(db, &pf.vendor.id).is_some() {
        return Ok(format!("{} (sudah ada, dilewati)", pf.vendor.id));
    }
    upsert_vendor(db, &pf.vendor)?;
    for mut p in pf.parameters {
        p.vendor_id = pf.vendor.id.clone();
        p.builtin = builtin;
        upsert_parameter(db, &p).map_err(|e| format!("parameter {}: {e}", p.key))?;
    }
    Ok(pf.vendor.id)
}
pub fn import_profile_json(db: &Db, text: &str, force: bool) -> Result<String, String> {
    let mut pf: ProfileFile =
        serde_json::from_str(text).map_err(|e| format!("JSON tidak valid: {e}"))?;
    pf.vendor.builtin = false;
    if !force && get_vendor(db, &pf.vendor.id).is_some() {
        return Ok(format!("{} (sudah ada, dilewati)", pf.vendor.id));
    }
    upsert_vendor(db, &pf.vendor)?;
    for mut p in pf.parameters {
        p.vendor_id = pf.vendor.id.clone();
        upsert_parameter(db, &p).map_err(|e| format!("parameter {}: {e}", p.key))?;
    }
    Ok(pf.vendor.id)
}
pub fn export_profile(db: &Db, vendor_id: &str) -> Option<ProfileFile> {
    let vendor = get_vendor(db, vendor_id)?;
    let parameters = list_parameters(db, Some(vendor_id));
    Some(ProfileFile { vendor, parameters })
}
pub fn profile_to_toml(pf: &ProfileFile) -> Result<String, String> {
    toml::to_string_pretty(pf).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glob_patterns() {
        assert!(glob_match("F6*", "F670L"));
        assert!(glob_match("*zte*", "ZTE Corporation"));
        assert!(glob_match("HG824*", "hg8245h"));
        assert!(!glob_match("F6*", "HG8245H"));
        assert!(glob_match("ZTE", "zte"));
    }
    #[test]
    fn rx_transforms() {
        assert_eq!(apply_transform("dbm", "-25.08"), Some(-25.08));
        assert_eq!(apply_transform("hundredths_dbm", "-2508"), Some(-25.08));
        // 0.1uW: 10000 * 0.1uW = 1mW = 0 dBm
        let v = apply_transform("uw01", "10000").unwrap();
        assert!(v.abs() < 0.01);
        assert_eq!(apply_transform("dbm_auto", "-25.08"), Some(-25.08));
        assert_eq!(apply_transform("dbm_auto", "2.59"), Some(2.59));
        assert_eq!(apply_transform("dbm_auto", "-2155"), Some(-21.55));
        let uw = apply_transform("dbm_auto", "70").unwrap();
        assert!((uw - -21.55).abs() < 0.01);
        assert_eq!(sanitize_dbm(-25.0), Some(-25.0));
        assert_eq!(sanitize_dbm(65535.0), None);
        assert_eq!(sanitize_dbm(-99.0), None);
    }
    #[test]
    fn builtin_profiles_match_expanded_vendors() {
        let db = Db::open(":memory:").unwrap();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/profiles");
        let report = seed_profiles(&db, dir, true).unwrap();
        assert!(
            report.iter().all(|line| !line.contains("GAGAL")),
            "{report:?}"
        );
        assert_eq!(list_vendors(&db).len(), 26);

        let cases = [
            ("", "ZTE", "F670L", "tr098", "zte"),
            ("", "Global", "F670L", "tr098", "global"),
            ("", "", "F670L", "tr098", "zte"),
            ("", "MikroTik", "hAPaclite", "tr181", "mikrotik-routeros"),
            ("", "Realtek", "V2802DAC", "tr098", "realtek-xpon"),
            ("", "VSOL", "V2802DAC", "tr098", "vsol"),
            ("", "Netlink", "HG323RGW", "tr098", "netlink"),
            ("", "HSGQ", "X411AXF", "tr098", "hsgq"),
            ("", "BDCOM", "GP1704-2F-E", "tr098", "bdcom"),
            ("", "Raisecom", "HT803G-WS2", "tr098", "raisecom"),
            ("487746", "", "ONT", "tr098", "calix"),
            ("3C9066", "SmartRG", "963138_T281_C", "tr098", "smartrg"),
            ("", "DZS Inc", "HX2466GN", "tr098", "dzs-zhone"),
            ("001E42", "Teltonika", "RUTX14", "tr181", "teltonika"),
        ];
        for (oui, manufacturer, model, data_model, expected) in cases {
            assert_eq!(
                match_vendor(&db, oui, manufacturer, model, data_model),
                expected,
                "{oui} {manufacturer} {model}"
            );
        }

        let zte_core_paths: usize = effective_parameters(&db, "zte")
            .iter()
            .filter(|p| p.enabled && p.tier == "core")
            .map(|p| p.instances.len())
            .sum();
        assert_eq!(zte_core_paths, 7, "tier core F670L harus tetap 7 path");
        assert!(effective_parameters(&db, "mikrotik-routeros")
            .iter()
            .any(|p| p.key == "rx_power" && !p.enabled));
    }
}
