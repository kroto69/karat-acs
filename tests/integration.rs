use satset_acs::config::Config;
use satset_acs::Running;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

async fn start_test(name: &str) -> (Running, reqwest::Client, String) {
    let dir = std::env::temp_dir().join(format!("satset-test-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut cfg = Config::default();
    cfg.server.bind = "127.0.0.1".into();
    cfg.server.cwmp_port = 0;
    cfg.server.nbi_port = 0;
    cfg.server.admin_port = 0;
    cfg.server.db_path = dir.join("test.db").to_str().unwrap().into();
    cfg.server.profiles_dir = format!("{}/profiles", env!("CARGO_MANIFEST_DIR"));
    cfg.server.firmware_dir = dir.join("firmware").to_str().unwrap().into();
    cfg.auth.admin_password = "admin-test-123".into();
    let running = satset_acs::start(cfg).await.expect("start server tes");
    let client = reqwest::Client::new();
    let token = login(&client, &running, "admin-test-123").await;
    (running, client, token)
}
async fn login(client: &reqwest::Client, r: &Running, pw: &str) -> String {
    let resp: Value = client
        .post(format!("http://{}/api/login", r.admin_addr))
        .json(&json!({"username":"admin","password":pw}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    resp["token"].as_str().unwrap_or("").to_string()
}
fn auth(token: &str) -> String {
    format!("Bearer {token}")
}

struct Sim {
    manufacturer: String,
    model: String,
    serial: String,
    oui: String,
    values: HashMap<String, String>,
    wan_objects: HashSet<String>,
    fault_paths: HashSet<String>,
    fault_contains: Vec<String>,
    strict_wan: bool,
    cookie: String,
    requested: Vec<String>,
    conn_req_url: String,
}
impl Sim {
    fn new(manufacturer: &str, model: &str, serial: &str) -> Self {
        Self {
            manufacturer: manufacturer.into(),
            model: model.into(),
            serial: serial.into(),
            oui: "001122".into(),
            values: {
                let base =
                    "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.";
                let mut v = HashMap::new();
                for (leaf, val) in [
                    ("Enable", "1"),
                    ("Name", "1_TR069_INTERNET_R_VID_99"),
                    ("ConnectionType", "IP_Routed"),
                    ("ConnectionStatus", "Connected"),
                    ("ExternalIPAddress", "100.64.1.23"),
                    ("Username", "pelanggan@isp"),
                    ("NATEnabled", "1"),
                    ("X_ZTE-COM_VlanID", "99"),
                    ("X_ZTE-COM_ServiceList", "TR069,INTERNET"),
                    ("X_HW_VLAN", "99"),
                    ("X_HW_SERVICELIST", "TR069,INTERNET"),
                ] {
                    v.insert(format!("{base}{leaf}"), val.to_string());
                }
                v
            },
            wan_objects: HashSet::from([
                "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1."
                    .to_string(),
            ]),
            fault_paths: HashSet::new(),
            fault_contains: vec![],
            strict_wan: false,
            cookie: String::new(),
            requested: vec![],
            conn_req_url: "http://127.0.0.1:9/".into(),
        }
    }
    fn fault_match(&self, path: &str) -> bool {
        self.fault_paths.contains(path)
            || self
                .fault_contains
                .iter()
                .any(|f| !f.is_empty() && path.contains(f.as_str()))
    }
    fn wan_object_of(path: &str) -> Option<String> {
        let marker = "WANConnectionDevice.";
        let i = path.find(marker)?;
        let parts: Vec<&str> = path[i + marker.len()..].split('.').collect();
        if parts.len() < 3 || (parts[1] != "WANPPPConnection" && parts[1] != "WANIPConnection") {
            return None;
        }
        Some(format!(
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.{}.{}.{}.",
            parts[0], parts[1], parts[2]
        ))
    }
    fn wan_exists(&self, path: &str) -> bool {
        // Tes lama mengasumsikan semua path registry ada; tes WAN menyalakan
        // strict_wan agar instance yang tidak ada benar-benar fault 9005.
        if !self.strict_wan {
            return true;
        }
        Self::wan_object_of(path)
            .map(|o| self.wan_objects.contains(&o))
            .unwrap_or(true)
    }
    fn value_for(&self, path: &str) -> String {
        if let Some(v) = self.values.get(path) {
            return v.clone();
        }
        if path.ends_with("RXPower") || path.ends_with("RxPower") || path.ends_with("OpticalPower")
        {
            "-24.50".into()
        } else if path.ends_with("TXPower") || path.ends_with("TxPower") {
            "2.59".into()
        } else if path.ends_with("DeviceInfo.Manufacturer") {
            self.manufacturer.clone()
        } else if path.ends_with("ModelName") || path.ends_with("ProductClass") {
            self.model.clone()
        } else if path.ends_with("SerialNumber") {
            self.serial.clone()
        } else if path.ends_with("UpTime") || path.ends_with(".Uptime") {
            "86400".into()
        } else if path.ends_with("ConnectionRequestURL") {
            self.conn_req_url.clone()
        } else if path.ends_with("ExternalIPAddress") {
            "100.64.1.23".into()
        } else if path.ends_with("ConnectionStatus") {
            "Connected".into()
        } else if path.ends_with(".Username") {
            "pelanggan@isp".into()
        } else if path.ends_with(".SSID") {
            "WiFi-Awal".into()
        } else if path.contains("X_ACME.Temp") {
            "36.5".into()
        } else if path.ends_with(".Enable") || path.ends_with(".Active") {
            "1".into()
        } else {
            "0".into()
        }
    }
    async fn session(&mut self, client: &reqwest::Client, cwmp: std::net::SocketAddr) {
        self.session_event(client, cwmp, "2 PERIODIC").await;
    }
    async fn session_event(
        &mut self,
        client: &reqwest::Client,
        cwmp: std::net::SocketAddr,
        event: &str,
    ) {
        self.requested.clear();
        let inform = format!(
            r#"<?xml version="1.0"?><soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<soap-env:Header><cwmp:ID>1</cwmp:ID></soap-env:Header><soap-env:Body><cwmp:Inform>
<DeviceId><Manufacturer>{}</Manufacturer><OUI>{}</OUI><ProductClass>{}</ProductClass><SerialNumber>{}</SerialNumber></DeviceId>
<Event><EventStruct><EventCode>{}</EventCode></EventStruct></Event>
<ParameterList>
<ParameterValueStruct><Name>InternetGatewayDevice.ManagementServer.ConnectionRequestURL</Name><Value xsi:type="xsd:string">{}</Value></ParameterValueStruct>
<ParameterValueStruct><Name>InternetGatewayDevice.DeviceInfo.ModelName</Name><Value xsi:type="xsd:string">{}</Value></ParameterValueStruct>
</ParameterList></cwmp:Inform></soap-env:Body></soap-env:Envelope>"#,
            self.manufacturer,
            self.oui,
            self.model,
            self.serial,
            event,
            self.conn_req_url,
            self.model
        );
        self.post(client, cwmp, inform).await;
        let mut next = String::new();
        for _ in 0..200 {
            let (status, body) = self.post(client, cwmp, next.clone()).await;
            if status == 204 || body.trim().is_empty() {
                break;
            }
            next = self.respond(&body);
            if next.is_empty() {
                break;
            }
        }
    }
    async fn post(
        &mut self,
        client: &reqwest::Client,
        cwmp: std::net::SocketAddr,
        body: String,
    ) -> (u16, String) {
        let mut req = client
            .post(format!("http://{cwmp}/"))
            .header("content-type", "text/xml")
            .body(body);
        if !self.cookie.is_empty() {
            req = req.header("cookie", format!("ACSSESSION={}", self.cookie));
        }
        let resp = req.send().await.unwrap();
        let status = resp.status().as_u16();
        if let Some(c) = resp
            .headers()
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
        {
            if let Some(v) = c
                .split(';')
                .next()
                .and_then(|p| p.strip_prefix("ACSSESSION="))
            {
                self.cookie = v.to_string();
            }
        }
        (status, resp.text().await.unwrap_or_default())
    }
    fn respond(&mut self, xml: &str) -> String {
        let wrap = |body: String| {
            format!(
                r#"<?xml version="1.0"?><soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><soap-env:Header><cwmp:ID>1</cwmp:ID></soap-env:Header><soap-env:Body>{body}</soap-env:Body></soap-env:Envelope>"#
            )
        };
        if xml.contains("GetParameterValues") && !xml.contains("Response") {
            let paths = extract_all(xml, "<string>", "</string>");
            self.requested.extend(paths.clone());
            if paths
                .iter()
                .any(|p| self.fault_match(p) || !self.wan_exists(p))
            {
                return wrap("<soap-env:Fault><faultcode>Client</faultcode><faultstring>CWMP fault</faultstring><detail><cwmp:Fault><FaultCode>9005</FaultCode><FaultString>Invalid parameter name</FaultString></cwmp:Fault></detail></soap-env:Fault>".into());
            }
            let items: String = paths.iter().map(|p| format!(
                "<ParameterValueStruct><Name>{p}</Name><Value xsi:type=\"xsd:string\">{}</Value></ParameterValueStruct>",
                self.value_for(p))).collect();
            return wrap(format!("<cwmp:GetParameterValuesResponse><ParameterList>{items}</ParameterList></cwmp:GetParameterValuesResponse>"));
        }
        if xml.contains("SetParameterValues") && !xml.contains("Response") {
            let names = extract_all(xml, "<Name>", "</Name>");
            if names
                .iter()
                .any(|p| self.fault_match(p) || !self.wan_exists(p))
            {
                return wrap("<soap-env:Fault><faultcode>Client</faultcode><faultstring>CWMP fault</faultstring><detail><cwmp:Fault><FaultCode>9005</FaultCode><FaultString>Invalid parameter name</FaultString></cwmp:Fault></detail></soap-env:Fault>".into());
            }
            for chunk in xml.split("<ParameterValueStruct>").skip(1) {
                if let (Some(name), Some(val)) = (
                    extract(chunk, "<Name>", "</Name>"),
                    extract(chunk, "<Value", "</Value>")
                        .and_then(|s| s.rsplit('>').next().map(|x| x.to_string())),
                ) {
                    if name.ends_with(".Enable") {
                        if let Some(obj) = Self::wan_object_of(&name) {
                            let on = val == "1";
                            self.values.insert(
                                format!("{obj}ConnectionStatus"),
                                if on {
                                    "Connected".into()
                                } else {
                                    "Disconnected".into()
                                },
                            );
                            if on {
                                let ip = self
                                    .values
                                    .entry(format!("{obj}ExternalIPAddress"))
                                    .or_insert_with(|| "100.64.9.9".into());
                                if ip == "0.0.0.0" {
                                    *ip = "100.64.9.9".into();
                                }
                            }
                        }
                    }
                    self.values.insert(name, val);
                }
            }
            return wrap("<cwmp:SetParameterValuesResponse><Status>0</Status></cwmp:SetParameterValuesResponse>".into());
        }
        if xml.contains("Download") && !xml.contains("Response") {
            return wrap(
                "<cwmp:DownloadResponse><Status>0</Status></cwmp:DownloadResponse>".into(),
            );
        }
        if xml.contains("Reboot") {
            return wrap("<cwmp:RebootResponse/>".into());
        }
        if xml.contains("FactoryReset") {
            return wrap("<cwmp:FactoryResetResponse/>".into());
        }
        if xml.contains("AddObject") && !xml.contains("Response") {
            let object = extract(xml, "<ObjectName>", "</ObjectName>").unwrap_or_default();
            let root = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.";
            let fault = wrap("<soap-env:Fault><faultcode>Client</faultcode><faultstring>CWMP fault</faultstring><detail><cwmp:Fault><FaultCode>9005</FaultCode><FaultString>Invalid parameter name</FaultString></cwmp:Fault></detail></soap-env:Fault>".into());
            let instance = if object == root {
                let next = self
                    .wan_objects
                    .iter()
                    .filter_map(|o| {
                        o.strip_prefix(root)
                            .and_then(|r| r.split('.').next())
                            .and_then(|n| n.parse::<i64>().ok())
                    })
                    .max()
                    .unwrap_or(0)
                    + 1;
                self.wan_objects.insert(format!("{root}{next}."));
                next
            } else if let Some(rest) = object.strip_prefix(root) {
                let parts: Vec<&str> = rest.split('.').collect();
                if parts.len() < 2
                    || !self
                        .wan_objects
                        .iter()
                        .any(|o| o.starts_with(&format!("{root}{}.", parts[0])))
                {
                    return fault;
                }
                let prefix = format!("{root}{}.{}.", parts[0], parts[1]);
                let next = self
                    .wan_objects
                    .iter()
                    .filter_map(|o| {
                        o.strip_prefix(&prefix)
                            .and_then(|r| r.split('.').next())
                            .and_then(|n| n.parse::<i64>().ok())
                    })
                    .max()
                    .unwrap_or(0)
                    + 1;
                let obj = format!("{prefix}{next}.");
                self.wan_objects.insert(obj.clone());
                for (leaf, val) in [
                    ("Enable", "0"),
                    ("Name", ""),
                    ("ConnectionStatus", "Disconnected"),
                    ("ExternalIPAddress", "0.0.0.0"),
                    ("Username", ""),
                    ("ConnectionType", "IP_Routed"),
                    ("AddressingType", "DHCP"),
                ] {
                    self.values.insert(format!("{obj}{leaf}"), val.into());
                }
                next
            } else {
                2
            };
            return wrap(format!("<cwmp:AddObjectResponse><InstanceNumber>{instance}</InstanceNumber><Status>0</Status></cwmp:AddObjectResponse>"));
        }
        if xml.contains("DeleteObject") {
            let object = extract(xml, "<ObjectName>", "</ObjectName>").unwrap_or_default();
            if object.contains("WANConnectionDevice")
                && !self.wan_objects.iter().any(|o| o.starts_with(&object))
            {
                return wrap("<soap-env:Fault><faultcode>Client</faultcode><faultstring>CWMP fault</faultstring><detail><cwmp:Fault><FaultCode>9005</FaultCode><FaultString>Invalid parameter name</FaultString></cwmp:Fault></detail></soap-env:Fault>".into());
            }
            self.wan_objects.retain(|o| !o.starts_with(&object));
            self.values.retain(|k, _| !k.starts_with(&object));
            return wrap(
                "<cwmp:DeleteObjectResponse><Status>0</Status></cwmp:DeleteObjectResponse>".into(),
            );
        }
        if xml.contains("GetParameterNames") {
            let prefix = extract(xml, "<ParameterPath>", "</ParameterPath>").unwrap_or_default();
            let mut names: Vec<String> = self
                .values
                .keys()
                .filter(|k| prefix.is_empty() || k.starts_with(&prefix))
                .cloned()
                .collect();
            names.sort();
            let items: String = names
                .iter()
                .map(|n| format!("<ParameterInfoStruct><Name>{n}</Name><Writable>1</Writable></ParameterInfoStruct>"))
                .collect();
            return wrap(format!("<cwmp:GetParameterNamesResponse><ParameterList>{items}</ParameterList></cwmp:GetParameterNamesResponse>"));
        }
        String::new()
    }
}
fn extract(s: &str, start: &str, end: &str) -> Option<String> {
    let i = s.find(start)? + start.len();
    let j = s[i..].find(end)? + i;
    Some(s[i..j].to_string())
}
fn extract_all(s: &str, start: &str, end: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(v) = extract(rest, start, end) {
        let adv = rest.find(end).unwrap() + end.len();
        out.push(v);
        rest = &rest[adv..];
    }
    out
}

#[tokio::test]
async fn inform_refresh_set_reboot() {
    let (r, client, token) = start_test("basic").await;
    let mut sim = Sim::new("ZTE", "F670L", "ZTEGC0001");
    sim.session(&client, r.cwmp_addr).await;
    let devs: Value = client
        .get(format!("http://{}/api/devices", r.admin_addr))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devs["total"], 1);
    let dev = &devs["items"][0];
    assert_eq!(dev["vendor_id"], "zte");
    assert_eq!(dev["rx_dbm"], -24.5);
    assert_eq!(dev["ssid"], "WiFi-Awal");
    let id = dev["_id"].as_str().unwrap().to_string();
    // Set SSID lewat API admin, lalu sesi berikutnya menerapkannya
    let resp = client.post(format!("http://{}/api/devices/{id}/set", r.admin_addr))
        .header("authorization", auth(&token))
        .json(&json!({"values":[["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID","WiFi-Baru","xsd:string"]]}))
        .send().await.unwrap();
    assert!(resp.status().is_success());
    sim.session(&client, r.cwmp_addr).await;
    assert_eq!(
        sim.values
            .get("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID")
            .unwrap(),
        "WiFi-Baru"
    );
    // Reboot task
    client
        .post(format!("http://{}/api/devices/{id}/reboot", r.admin_addr))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap();
    sim.session(&client, r.cwmp_addr).await;
    let tasks: Value = client
        .get(format!("http://{}/api/devices/{id}/tasks", r.admin_addr))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(tasks
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["name"] == "reboot" && t["status"] == "done"));
    r.shutdown();
}

#[tokio::test]
async fn fault_9005_blacklist_dan_alternatif() {
    let (r, client, token) = start_test("fault").await;
    let mut sim = Sim::new("ZTE", "F670L", "ZTEGC0002");
    let primary = "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower";
    sim.fault_paths.insert(primary.into());
    sim.session(&client, r.cwmp_addr).await;
    let devs: Value = client
        .get(format!("http://{}/api/devices", r.admin_addr))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let dev = &devs["items"][0];
    // RX tetap dapat dari path alternatif CT-COM
    assert_eq!(dev["rx_dbm"], -24.5);
    let id = dev["_id"].as_str().unwrap().to_string();
    let bl: Value = client
        .get(format!(
            "http://{}/api/devices/{id}/blacklist",
            r.admin_addr
        ))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        bl.as_array().unwrap().iter().any(|b| b["path"] == primary),
        "path fault harus diblacklist: {bl}"
    );
    // Sesi berikutnya: path blacklist tidak diminta lagi
    sim.session(&client, r.cwmp_addr).await;
    assert!(
        !sim.requested.iter().any(|p| p == primary),
        "batch berikutnya harus bersih dari path blacklist"
    );
    r.shutdown();
}

#[tokio::test]
async fn nbi_query_dan_task_download() {
    let (r, client, _token) = start_test("nbi").await;
    let mut sim = Sim::new("Huawei", "HG8245H", "HWTC0001");
    sim.session(&client, r.cwmp_addr).await;
    let query = urlencoding(&json!({"DeviceID.SerialNumber":"HWTC0001"}).to_string());
    let devs: Value = client
        .get(format!("http://{}/devices?query={query}", r.nbi_addr))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devs.as_array().unwrap().len(), 1);
    assert_eq!(devs[0]["DeviceID"]["Manufacturer"], "Huawei");
    let id = devs[0]["_id"].as_str().unwrap().to_string();
    // Task download (celah Rust-ACS) harus terantre
    let resp = client.post(format!("http://{}/devices/{id}/tasks", r.nbi_addr))
        .json(&json!({"name":"download","fileName":"firmware-v2.bin","fileType":"1 Firmware Upgrade Image"}))
        .send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 201);
    sim.session(&client, r.cwmp_addr).await;
    let tasks: Value = client
        .get(format!("http://{}/tasks", r.nbi_addr))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let dl = tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "download")
        .expect("task download ada");
    assert_eq!(dl["status"], "done");
    assert!(dl["payload"]["url"]
        .as_str()
        .unwrap()
        .contains("/firmware/firmware-v2.bin"));
    r.shutdown();
}
fn urlencoding(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn login_salah_kena_rate_limit() {
    let (r, client, _token) = start_test("ratelimit").await;
    for i in 0..5 {
        let resp = client
            .post(format!("http://{}/api/login", r.admin_addr))
            .json(&json!({"username":"admin","password":"salah"}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 401, "percobaan {i}");
    }
    let resp = client
        .post(format!("http://{}/api/login", r.admin_addr))
        .json(&json!({"username":"admin","password":"admin-test-123"}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        resp.status().as_u16(),
        429,
        "setelah 5x gagal harus kena rate limit"
    );
    r.shutdown();
}

#[tokio::test]
async fn kustomisasi_vendor_parameter_tombstone_import_export_custom_action() {
    let (r, client, token) = start_test("custom").await;
    let a = auth(&token);
    // 1) Tambah vendor baru via API
    let resp = client
        .post(format!("http://{}/api/vendors", r.admin_addr))
        .header("authorization", &a)
        .json(
            &json!({"id":"acme","name":"ACME","data_model":"tr098","extends":"generic-tr098",
            "priority":60,"enabled":true,"match_manufacturer":["ACME*"],"match_model":["X1*"]}),
        )
        .send()
        .await
        .unwrap();
    assert!(
        resp.status().is_success(),
        "create vendor: {}",
        resp.text().await.unwrap()
    );
    // 2) Tambah parameter custom untuk vendor itu
    let resp = client.post(format!("http://{}/api/parameters", r.admin_addr))
        .header("authorization", &a)
        .json(&json!({"vendor_id":"acme","key":"custom_temp","label":"Suhu Board","group":"summary",
            "path_template":"InternetGatewayDevice.X_ACME.Temp","transform":"float","unit":"°C","sort":15}))
        .send().await.unwrap();
    assert!(resp.status().is_success());
    // 3) Device simulator ACME ter-match + parameter custom ikut refresh
    let mut sim = Sim::new("ACME", "X1", "ACME0001");
    sim.session(&client, r.cwmp_addr).await;
    let devs: Value = client
        .get(format!("http://{}/api/devices", r.admin_addr))
        .header("authorization", &a)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devs["items"][0]["vendor_id"], "acme");
    let id = devs["items"][0]["_id"].as_str().unwrap().to_string();
    let params: Value = client
        .get(format!("http://{}/api/devices/{id}/params", r.admin_addr))
        .header("authorization", &a)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        params
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["path"] == "InternetGatewayDevice.X_ACME.Temp" && p["value"] == "36.5"),
        "parameter custom harus ter-refresh: {params}"
    );
    // 4) Tombstone: disable wifi_ssid warisan di vendor acme -> tidak diminta lagi
    let resp = client
        .post(format!("http://{}/api/parameters", r.admin_addr))
        .header("authorization", &a)
        .json(
            &json!({"vendor_id":"acme","key":"wifi_ssid","label":"WiFi SSID","group":"wlan",
            "path_template":"","enabled":false}),
        )
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    sim.session(&client, r.cwmp_addr).await;
    assert!(
        !sim.requested.iter().any(|p| p.ends_with(".SSID")),
        "parameter tombstone tidak boleh diminta: {:?}",
        sim.requested
    );
    // generic tetap punya wifi_ssid (tombstone tidak menghapus generic)
    let eff: Value = client
        .get(format!(
            "http://{}/api/parameters?vendor_id=generic-tr098&effective=1",
            r.admin_addr
        ))
        .header("authorization", &a)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(eff
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["key"] == "wifi_ssid" && p["enabled"] == true));
    // 5) Export TOML -> import sebagai vendor lain (round-trip)
    let toml_text = client
        .get(format!(
            "http://{}/api/vendors/acme/export?format=toml",
            r.admin_addr
        ))
        .header("authorization", &a)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(toml_text.contains("custom_temp"));
    let renamed = toml_text.replace("id = \"acme\"", "id = \"acme-copy\"");
    let resp = client
        .post(format!("http://{}/api/vendors/import", r.admin_addr))
        .header("authorization", &a)
        .json(&json!({"format":"toml","content":renamed,"force":true}))
        .send()
        .await
        .unwrap();
    assert!(
        resp.status().is_success(),
        "import: {}",
        resp.text().await.unwrap()
    );
    let v: Value = client
        .get(format!("http://{}/api/vendors/acme-copy", r.admin_addr))
        .header("authorization", &a)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(v["own_parameters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["key"] == "custom_temp"));
    // 6) Custom action template jalan ke simulator
    let resp = client.post(format!("http://{}/api/docs/custom_actions", r.admin_addr))
        .header("authorization", &a)
        .json(&json!({"_id":"ganti-ssid","name":"Ganti SSID Cepat","rpc":"set",
            "parameterValues":[["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID","{{input:ssid}}","xsd:string"]]}))
        .send().await.unwrap();
    assert!(resp.status().is_success());
    let resp = client
        .post(format!(
            "http://{}/api/custom-actions/ganti-ssid/execute",
            r.admin_addr
        ))
        .header("authorization", &a)
        .json(&json!({"device_id":id,"inputs":{"ssid":"SSID-Dari-Template"}}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    sim.session(&client, r.cwmp_addr).await;
    assert_eq!(
        sim.values
            .get("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID")
            .unwrap(),
        "SSID-Dari-Template"
    );
    r.shutdown();
}

#[tokio::test]
async fn tier_core_standard_detail_pagination_settings() {
    let (r, client, token) = start_test("tier").await;
    let a = auth(&token);
    let mut sim = Sim::new("ZTE", "F670L", "ZTEGC-TIER1");
    // Sesi pertama device baru = standard (core+standard), tanpa detail
    sim.session(&client, r.cwmp_addr).await;
    assert!(
        sim.requested.len() > 7 && sim.requested.len() <= 40,
        "standard F670L harus 1 RPC <=40 path, dapat {}: {:?}",
        sim.requested.len(),
        sim.requested
    );
    assert!(sim
        .requested
        .iter()
        .any(|p| p.ends_with("DeviceInfo.Manufacturer")));
    assert!(
        !sim.requested.iter().any(|p| p.contains("Hosts.Host")),
        "hosts (detail) tidak boleh ikut standard"
    );
    assert!(
        !sim.requested
            .iter()
            .any(|p| p.contains("PreSharedKey") || p.ends_with(".Password")),
        "password (detail) tidak boleh ikut standard: {:?}",
        sim.requested
    );
    // Periodic berikutnya = core persis 7 path F670L
    sim.session(&client, r.cwmp_addr).await;
    assert_eq!(
        sim.requested.len(),
        7,
        "core F670L harus 7 path: {:?}",
        sim.requested
    );
    assert!(sim.requested.iter().any(|p| p.ends_with("RXPower")));
    assert!(!sim.requested.iter().any(|p| p.contains("Hosts.Host")));
    // BOOT memicu standard lagi
    sim.session_event(&client, r.cwmp_addr, "1 BOOT").await;
    assert!(
        sim.requested.len() > 7,
        "BOOT harus standard, dapat {}",
        sim.requested.len()
    );
    // Refresh Lengkap eksplisit = detail (hosts+password ikut)
    let devs: Value = client
        .get(format!(
            "http://{}/api/devices?limit=1&offset=0",
            r.admin_addr
        ))
        .header("authorization", &a)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devs["total"], 1);
    assert_eq!(devs["items"].as_array().unwrap().len(), 1);
    let id = devs["items"][0]["_id"].as_str().unwrap().to_string();
    let resp = client
        .post(format!(
            "http://{}/api/devices/{id}/refresh?mode=detail",
            r.admin_addr
        ))
        .header("authorization", &a)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    sim.session(&client, r.cwmp_addr).await;
    assert!(
        sim.requested.iter().any(|p| p.contains("Hosts.Host")),
        "detail harus memuat hosts: {:?}",
        sim.requested
    );
    // Settings skala dari API (menu Pengaturan), tanpa restart + validasi rentang
    let resp = client
        .put(format!("http://{}/api/settings", r.admin_addr))
        .header("authorization", &a)
        .json(
            &json!({"periodic_inform_interval":300,"periodic_jitter_percent":20,
            "standard_refresh_interval_secs":21600,"max_concurrent_cwmp_sessions":64,
            "max_concurrent_summons":16}),
        )
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    let s: Value = resp.json().await.unwrap();
    assert_eq!(s["periodic_inform_interval"], 300);
    assert_eq!(s["max_concurrent_cwmp_sessions"], 64);
    let resp = client
        .put(format!("http://{}/api/settings", r.admin_addr))
        .header("authorization", &a)
        .json(&json!({"periodic_inform_interval":10}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 400, "interval <30 harus ditolak");
    r.shutdown();
}

#[tokio::test]
async fn virtual_parameter_ekspresi_dan_paths_lama() {
    let (r, client, token) = start_test("vp-expr").await;
    let a = auth(&token);
    let mut sim = Sim::new("ZTE", "F670L", "ZTEGCVP01");
    sim.session(&client, r.cwmp_addr).await;
    // VP lama paths[] tetap jalan
    for doc in [
        json!({"_id":"rx_lama","name":"rx_lama","paths":["InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower"]}),
        json!({"_id":"status_rx","name":"status_rx","expression":"rx_power < -27 ? \"kritis\" : rx_power < -25 ? \"cukup\" : \"baik\""}),
        json!({"_id":"label","name":"label","expression":"concat(wifi_ssid, \" @ \", coalesce(wan_ip, \"offline\"))"}),
        json!({"_id":"margin","name":"margin","expression":"round(abs(rx_power - tx_power), 1)"}),
        // Rujukan VP lain (margin) dari VP baru
        json!({"_id":"margin2","name":"margin2","expression":"margin * 2"}),
    ] {
        let resp = client
            .post(format!(
                "http://{}/api/docs/virtual_parameters",
                r.admin_addr
            ))
            .header("authorization", &a)
            .json(&doc)
            .send()
            .await
            .unwrap();
        assert!(
            resp.status().is_success(),
            "simpan VP {doc}: {}",
            resp.status()
        );
    }
    // Ekspresi invalid dan siklus ditolak saat simpan
    for doc in [
        json!({"_id":"rusak","name":"rusak","expression":"rx_power -"}),
        json!({"_id":"siklus_a","name":"siklus_a","expression":"siklus_b + 1"}),
    ] {
        let resp = client
            .post(format!(
                "http://{}/api/docs/virtual_parameters",
                r.admin_addr
            ))
            .header("authorization", &a)
            .json(&doc)
            .send()
            .await
            .unwrap();
        // siklus_a sendiri belum siklus sampai siklus_b menunjuk balik
        if doc["_id"] == "rusak" {
            assert_eq!(resp.status().as_u16(), 400);
        }
    }
    let resp = client
        .post(format!(
            "http://{}/api/docs/virtual_parameters",
            r.admin_addr
        ))
        .header("authorization", &a)
        .json(&json!({"_id":"siklus_b","name":"siklus_b","expression":"siklus_a + 1"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 400, "siklus VP harus ditolak");
    // Pratinjau terhadap device simulator
    let devs: Value = client
        .get(format!("http://{}/devices", r.nbi_addr))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = devs[0]["_id"].as_str().unwrap().to_string();
    let prev: Value = client
        .post(format!(
            "http://{}/api/virtual-parameters/preview",
            r.admin_addr
        ))
        .header("authorization", &a)
        .json(&json!({"expression":"rx_power - tx_power","device_id":id}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(prev["result"], -27.09);
    // Hasil di NBI
    let vp = &devs[0]["VirtualParameters"];
    assert_eq!(vp["rx_lama"]["_value"], "-24.50");
    assert_eq!(vp["status_rx"]["_value"], "baik");
    assert_eq!(vp["label"]["_value"], "WiFi-Awal @ 100.64.1.23");
    assert_eq!(vp["margin"]["_value"], 27.1);
    assert_eq!(vp["margin2"]["_value"], 54.2);
    r.shutdown();
}

async fn device_id(client: &reqwest::Client, r: &Running, token: &str) -> String {
    let devs: Value = client
        .get(format!("http://{}/api/devices", r.admin_addr))
        .header("authorization", auth(token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    devs["items"][0]["_id"].as_str().unwrap().to_string()
}
async fn wan_data(client: &reqwest::Client, r: &Running, token: &str, id: &str) -> Value {
    client
        .get(format!("http://{}/api/devices/{id}/wan", r.admin_addr))
        .header("authorization", auth(token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[tokio::test]
async fn create_wan_pppoe_f670l_probe_dan_verifikasi() {
    let (r, client, token) = start_test("wan-f670l").await;
    let mut sim = Sim::new("ZTE", "F670L", "ZTEGCWAN01");
    sim.strict_wan = true;
    sim.session(&client, r.cwmp_addr).await;
    let id = device_id(&client, &r, &token).await;
    // Probe whitelist (discovery mati): menemukan WAN TR069 yang ada.
    let resp = client
        .post(format!(
            "http://{}/api/devices/{id}/wan/probe",
            r.admin_addr
        ))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    sim.session(&client, r.cwmp_addr).await;
    let data = wan_data(&client, &r, &token, &id).await;
    assert_eq!(data["capabilities"]["vendor_id"], "zte");
    assert_eq!(data["capabilities"]["default_target"], "existing_wcd_1");
    assert!(data["wans"].as_array().unwrap().iter().any(|w| {
        w["carries_tr069"] == true && w["vlan"] == "99" && w["status"] == "Connected"
    }));
    // Create PPPoE di WANConnectionDevice.1 (topologi ZTE): koneksi PPP ke-2.
    let resp = client
        .post(format!("http://{}/api/devices/{id}/wan", r.admin_addr))
        .header("authorization", auth(&token))
        .json(&json!({"kind":"pppoe","target_wcd":1,"vlan":100,
            "username":"baru@isp","password":"rahasia","nat":true,"enable":true,
            "service_list":["INTERNET"],"binding":["LAN1","SSID1"],"mtu":1492}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "create WAN: {}", resp.status());
    sim.session(&client, r.cwmp_addr).await;
    let base = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.2.";
    assert_eq!(sim.values[&format!("{base}Username")], "baru@isp");
    assert_eq!(sim.values[&format!("{base}X_ZTE-COM_VlanID")], "100");
    assert_eq!(
        sim.values[&format!("{base}X_ZTE-COM_ServiceList")],
        "INTERNET"
    );
    assert_eq!(sim.values[&format!("{base}Name")], "1_INTERNET_R_VID_100");
    assert_eq!(sim.values[&format!("{base}Enable")], "1");
    // Quirk binding F670L: path WAN itu sendiri ikut di daftar binding.
    let binding = &sim.values[&format!("{base}X_ZTE-COM_LanInterface")];
    assert!(binding.contains("WANPPPConnection.2"), "binding: {binding}");
    assert!(binding.contains("LANEthernetInterfaceConfig.1"));
    let data = wan_data(&client, &r, &token, &id).await;
    assert_eq!(data["operations"][0]["status"], "done");
    assert!(data["wans"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| { w["conn"] == 2 && w["username"] == "baru@isp" && w["status"] == "Connected" }));
    r.shutdown();
}

#[tokio::test]
async fn create_wan_f609_deteksi_leaf_ctcom_dan_link_config() {
    let (r, client, token) = start_test("wan-f609").await;
    let mut sim = Sim::new("ZTE", "F609", "ZTEGCWAN609");
    sim.strict_wan = true;
    // F609 keluarga CT-COM: leaf service/binding CT-COM + link-config EPON
    // level WANConnectionDevice, bukan leaf ZTE-COM F670L.
    let base1 = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.";
    sim.values.insert(
        format!("{base1}X_CT-COM_ServiceList"),
        "TR069,INTERNET".into(),
    );
    sim.values.insert(
        format!("{base1}X_CT-COM_LanInterface"),
        "InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.1".into(),
    );
    let link =
        "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.X_CT-COM_WANEponLinkConfig.";
    sim.values.insert(format!("{link}Enable"), "1".into());
    sim.values.insert(format!("{link}Mode"), "2".into());
    sim.values.insert(format!("{link}VLANIDMark"), "99".into());
    sim.session(&client, r.cwmp_addr).await;
    let id = device_id(&client, &r, &token).await;
    // Discovery mengisi cache parameter: deteksi leaf membaca dari sana.
    client
        .put(format!("http://{}/api/settings", r.admin_addr))
        .header("authorization", auth(&token))
        .json(&json!({"discovery": true}))
        .send()
        .await
        .unwrap();
    client
        .post(format!(
            "http://{}/api/devices/{id}/wan/probe",
            r.admin_addr
        ))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap();
    sim.session(&client, r.cwmp_addr).await;
    let data = wan_data(&client, &r, &token, &id).await;
    let leaves = &data["capabilities"]["leaves"]["pppoe"];
    assert_eq!(leaves["service_list"]["leaf"], "X_CT-COM_ServiceList");
    assert_eq!(leaves["service_list"]["source"], "cache");
    assert_eq!(leaves["binding"]["leaf"], "X_CT-COM_LanInterface");
    assert_eq!(
        leaves["link_config"]["object"],
        "X_CT-COM_WANEponLinkConfig"
    );
    assert_eq!(leaves["link_config"]["source"], "cache");
    // Create PPPoE VLAN 100: link-config ditulis di batch Enable mati,
    // Enable WAN tetap terakhir, leaf service/binding dari cache.
    let resp = client
        .post(format!("http://{}/api/devices/{id}/wan", r.admin_addr))
        .header("authorization", auth(&token))
        .json(
            &json!({"kind":"pppoe","target_wcd":1,"vlan":100,"priority":5,
            "username":"f609@isp","password":"rahasia","nat":true,"enable":true,
            "service_list":["INTERNET"],"binding":["LAN1"]}),
        )
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "create F609: {}", resp.status());
    sim.session(&client, r.cwmp_addr).await;
    assert_eq!(sim.values[&format!("{link}Enable")], "1");
    assert_eq!(sim.values[&format!("{link}Mode")], "2");
    assert_eq!(sim.values[&format!("{link}VLANIDMark")], "100");
    assert_eq!(sim.values[&format!("{link}802-1pMark")], "5");
    let base2 = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.2.";
    assert_eq!(
        sim.values[&format!("{base2}X_CT-COM_ServiceList")],
        "INTERNET"
    );
    assert!(sim.values[&format!("{base2}X_CT-COM_LanInterface")]
        .contains("LANEthernetInterfaceConfig.1"));
    assert_eq!(sim.values[&format!("{base2}Enable")], "1");
    let data = wan_data(&client, &r, &token, &id).await;
    assert_eq!(data["operations"][0]["status"], "done");
    r.shutdown();
}

#[tokio::test]
async fn create_wan_ipoe_dhcp_edit_hapus_dan_proteksi_tr069() {
    let (r, client, token) = start_test("wan-ipoe").await;
    let mut sim = Sim::new("Huawei", "HG8245H", "HWTCWAN01");
    sim.strict_wan = true;
    sim.session(&client, r.cwmp_addr).await;
    let id = device_id(&client, &r, &token).await;
    client
        .post(format!(
            "http://{}/api/devices/{id}/wan/probe",
            r.admin_addr
        ))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap();
    sim.session(&client, r.cwmp_addr).await;
    // Hapus WAN TR069 tanpa konfirmasi eksplisit ditolak.
    let resp = client
        .post(format!(
            "http://{}/api/devices/{id}/wan/delete",
            r.admin_addr
        ))
        .header("authorization", auth(&token))
        .json(&json!({"wcd":1,"conn":1,"conn_object":"WANPPPConnection"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 409);
    // Create IPoE DHCP di WANConnectionDevice baru (topologi Huawei).
    let resp = client
        .post(format!("http://{}/api/devices/{id}/wan", r.admin_addr))
        .header("authorization", auth(&token))
        .json(&json!({"kind":"ipoe_dhcp","target_wcd":null,"vlan":200,
            "nat":true,"enable":true,"service_list":["INTERNET"],
            "binding":["LAN2","SSID5"],"dns":"8.8.8.8,1.1.1.1"}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "create IPoE: {}", resp.status());
    sim.session(&client, r.cwmp_addr).await;
    let base = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANIPConnection.1.";
    assert_eq!(sim.values[&format!("{base}AddressingType")], "DHCP");
    assert_eq!(sim.values[&format!("{base}X_HW_VLAN")], "200");
    assert_eq!(sim.values[&format!("{base}X_HW_SERVICELIST")], "INTERNET");
    assert_eq!(sim.values[&format!("{base}X_HW_LANBIND.Lan2Enable")], "1");
    assert_eq!(sim.values[&format!("{base}X_HW_LANBIND.SSID5Enable")], "1");
    assert_eq!(sim.values[&format!("{base}Enable")], "1");
    // Edit VLAN IPoE 200 -> 201.
    let resp = client
        .post(format!("http://{}/api/devices/{id}/wan/edit", r.admin_addr))
        .header("authorization", auth(&token))
        .json(&json!({"kind":"ipoe_dhcp","wcd":2,"conn":1,"vlan":201,
            "name":"2_INTERNET_R_VID_201","nat":true,"enable":true,
            "service_list":["INTERNET"]}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "edit IPoE: {}", resp.status());
    sim.session(&client, r.cwmp_addr).await;
    assert_eq!(sim.values[&format!("{base}X_HW_VLAN")], "201");
    // Hapus WAN IPoE (bukan TR069): objek hilang dan terverifikasi.
    let resp = client
        .post(format!(
            "http://{}/api/devices/{id}/wan/delete",
            r.admin_addr
        ))
        .header("authorization", auth(&token))
        .json(&json!({"wcd":2,"conn":1,"conn_object":"WANIPConnection"}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    sim.session(&client, r.cwmp_addr).await;
    assert!(!sim.wan_objects.iter().any(|o| o.starts_with(base)));
    let data = wan_data(&client, &r, &token, &id).await;
    assert_eq!(data["operations"][0]["kind"], "delete");
    assert_eq!(data["operations"][0]["status"], "done");
    r.shutdown();
}

#[tokio::test]
async fn create_wan_fault_tengah_jalan_partial_lalu_rollback() {
    let (r, client, token) = start_test("wan-fault").await;
    let mut sim = Sim::new("ZTE", "F670L", "ZTEGCWAN02");
    sim.strict_wan = true;
    // Leaf binding ditolak firmware: batch Set gagal sesudah AddObject.
    sim.fault_contains.push("X_ZTE-COM_LanInterface".into());
    sim.session(&client, r.cwmp_addr).await;
    let id = device_id(&client, &r, &token).await;
    let resp = client
        .post(format!("http://{}/api/devices/{id}/wan", r.admin_addr))
        .header("authorization", auth(&token))
        .json(&json!({"kind":"pppoe","target_wcd":1,"vlan":100,
            "username":"gagal@isp","password":"x","service_list":["INTERNET"],
            "binding":["LAN1"]}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    sim.session(&client, r.cwmp_addr).await;
    let data = wan_data(&client, &r, &token, &id).await;
    let op = &data["operations"][0];
    assert_eq!(op["status"], "partial", "operasi: {op}");
    assert!(op["object_path"]
        .as_str()
        .unwrap()
        .contains("WANPPPConnection.2"));
    let op_id = op["id"].as_i64().unwrap();
    // Fault operasi WAN tidak boleh mempolusi blacklist anti-fault generik.
    let bl: Value = client
        .get(format!(
            "http://{}/api/devices/{id}/blacklist",
            r.admin_addr
        ))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        !bl.as_array()
            .unwrap()
            .iter()
            .any(|b| b["path"].as_str().unwrap_or("").contains("LanInterface")),
        "blacklist: {bl}"
    );
    // Rollback menghapus WAN setengah jadi.
    let resp = client
        .post(format!(
            "http://{}/api/devices/{id}/wan/operations/{op_id}/rollback",
            r.admin_addr
        ))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "rollback: {}", resp.status());
    sim.session(&client, r.cwmp_addr).await;
    assert!(!sim
        .wan_objects
        .iter()
        .any(|o| o.contains("WANPPPConnection.2")));
    let data = wan_data(&client, &r, &token, &id).await;
    assert_eq!(data["operations"][0]["kind"], "delete");
    assert_eq!(data["operations"][0]["status"], "done");
    r.shutdown();
}

#[tokio::test]
async fn peta_odp_crud_assign_bentrok_agregat_dan_csv() {
    let (r, client, token) = start_test("odp").await;
    let base = format!("http://{}", r.admin_addr);
    // Dua device: satu sehat, satu RX kritis (untuk agregat status ODP).
    let mut sim1 = Sim::new("ZTE", "F670L", "ZTEGCODP01");
    sim1.session(&client, r.cwmp_addr).await;
    let mut sim2 = Sim::new("ZTE", "F670L", "ZTEGCODP02");
    sim2.values.insert(
        "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower".into(),
        "-29.50".into(),
    );
    sim2.session(&client, r.cwmp_addr).await;
    let devs: Value = client
        .get(format!("{base}/api/devices?limit=10"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id_of = |serial: &str| {
        devs["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["serial"] == serial)
            .unwrap()["_id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (dev1, dev2) = (id_of("ZTEGCODP01"), id_of("ZTEGCODP02"));

    // Tanpa login ditolak.
    let resp = client.get(format!("{base}/api/odp")).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 401);

    // Buat ODP lewat tempelan koordinat Google Maps.
    let resp = client
        .post(format!("{base}/api/odp"))
        .header("authorization", auth(&token))
        .json(
            &json!({"name":"ODP-RMB-01","coords":"-6.974500, 110.412300",
            "capacity":16,"address":"Jl. Pemuda, Rembang","notes":"splitter 1:16"}),
        )
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "create ODP: {}", resp.status());
    let odp_id = resp.json::<Value>().await.unwrap()["id"].as_i64().unwrap();

    // Nama dobel + koordinat di luar rentang ditolak.
    let resp = client
        .post(format!("{base}/api/odp"))
        .header("authorization", auth(&token))
        .json(&json!({"name":"odp-rmb-01","latitude":-6.9,"longitude":110.4}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 409);
    let resp = client
        .post(format!("{base}/api/odp"))
        .header("authorization", auth(&token))
        .json(&json!({"name":"ODP-X","latitude":-96.0,"longitude":110.4}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 400);

    // Assign port 3 + 5; bentrok port ditolak menyebut penghuninya.
    for (dev, port) in [(&dev1, 3), (&dev2, 5)] {
        let resp = client
            .post(format!("{base}/api/odp/{odp_id}/assign"))
            .header("authorization", auth(&token))
            .json(&json!({"device_id": dev, "port": port}))
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success(), "assign: {}", resp.status());
    }
    let resp = client
        .post(format!("{base}/api/odp/{odp_id}/assign"))
        .header("authorization", auth(&token))
        .json(&json!({"device_id": dev1, "port": 5}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 409);
    let msg = resp.json::<Value>().await.unwrap()["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(msg.contains("ZTEGCODP02"), "pesan bentrok: {msg}");
    // Port melebihi kapasitas ditolak.
    let resp = client
        .post(format!("{base}/api/odp/{odp_id}/assign"))
        .header("authorization", auth(&token))
        .json(&json!({"device_id": dev1, "port": 17}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 400);

    // Agregat: 2 terisi, 2 online, 1 kritis -> status critical.
    let list: Value = client
        .get(format!("{base}/api/odp"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let o = &list["items"][0];
    assert_eq!(o["filled"], 2);
    assert_eq!(o["online"], 2);
    assert_eq!(o["critical"], 1);
    assert_eq!(o["status"], "critical");
    assert_eq!(o["devices"].as_array().unwrap().len(), 2);

    // Kapasitas menyusut melewati port terisi ditolak; edit normal jalan.
    let resp = client
        .put(format!("{base}/api/odp/{odp_id}"))
        .header("authorization", auth(&token))
        .json(&json!({"name":"ODP-RMB-01","latitude":-6.9745,"longitude":110.4123,"capacity":4}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 409);
    let resp = client
        .put(format!("{base}/api/odp/{odp_id}"))
        .header("authorization", auth(&token))
        .json(
            &json!({"name":"ODP-RMB-01","latitude":-6.975,"longitude":110.413,
            "capacity":16,"address":"Jl. Pemuda No. 1, Rembang"}),
        )
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());

    // Impor CSV: 1 baru, 1 update nama sama, 2 baris rusak dilaporkan.
    let csv = "nama,latitude,longitude,kapasitas,alamat,catatan\n\
        ODP-RMB-02,-6.9801,110.4201,1:8,\"Jl. Kartini, Rembang\",dekat pasar\n\
        ODP-RMB-01,-6.9750,110.4130,16,Jl. Pemuda No. 1,hasil impor\n\
        ODP-RUSAK,bukan-angka,110.4,16,,\n\
        ,-6.9,110.4,16,,\n";
    let report: Value = client
        .post(format!("{base}/api/odp/import"))
        .header("authorization", auth(&token))
        .json(&json!({"csv": csv}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(report["created"], 1, "report: {report}");
    assert_eq!(report["updated"], 1);
    assert_eq!(report["failed"].as_array().unwrap().len(), 2);
    assert_eq!(report["failed"][0]["row"], 4);

    // Ekspor lalu impor ulang: round-trip tanpa ODP baru/gagal.
    let exported = client
        .get(format!("{base}/api/odp/export.csv"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(exported.contains("ODP-RMB-01") && exported.contains("ODP-RMB-02"));
    let report: Value = client
        .post(format!("{base}/api/odp/import"))
        .header("authorization", auth(&token))
        .json(&json!({"csv": exported}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(report["created"], 0, "round-trip: {report}");
    assert_eq!(report["updated"], 2);
    assert_eq!(report["failed"].as_array().unwrap().len(), 0);

    // Lepas device, lalu hapus ODP: device tersisa ikut dilepas, tidak terhapus.
    let resp = client
        .post(format!("{base}/api/odp/unassign"))
        .header("authorization", auth(&token))
        .json(&json!({"device_id": dev2}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    let resp = client
        .delete(format!("{base}/api/odp/{odp_id}"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap();
    let del: Value = resp.json().await.unwrap();
    assert_eq!(del["released"], 1);
    let list: Value = client
        .get(format!("{base}/api/odp"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["name"], "ODP-RMB-02");
    assert_eq!(list["items"][0]["status"], "empty");
    r.shutdown();
}

#[tokio::test]
async fn assign_massal_csv_bulk_search_dan_olt() {
    let (r, client, token) = start_test("odp-bulk").await;
    let base = format!("http://{}", r.admin_addr);
    let post = |path: String, body: Value| {
        client
            .post(path)
            .header("authorization", auth(&token))
            .json(&body)
    };
    // Tiga ODP: A ber-OLT, B tanpa OLT, C tanpa OLT (diisi lewat CSV).
    let mut odp_ids = HashMap::new();
    for (name, cap, olt, pon) in [
        ("ODP-A", 128, "OLT-ZTE-1", "1/2/3"),
        ("ODP-B", 16, "", ""),
        ("ODP-C", 32, "", ""),
    ] {
        let resp = post(
            format!("{base}/api/odp"),
            json!({"name":name,"latitude":-6.97,"longitude":110.41,"capacity":cap,
                   "olt":olt,"pon_port":pon}),
        )
        .send()
        .await
        .unwrap();
        assert!(resp.status().is_success(), "buat {name}");
        odp_ids.insert(
            name.to_string(),
            resp.json::<Value>().await.unwrap()["id"].as_i64().unwrap(),
        );
    }
    // Seed fleet 320 device langsung ke DB tes (Inform 320x tidak perlu
    // untuk menguji penugasan; jalur CWMP sudah dites di tempat lain).
    {
        let dir = std::env::temp_dir().join(format!("satset-test-odp-bulk-{}", std::process::id()));
        let db = satset_acs::db::Db::open(dir.join("test.db").to_str().unwrap()).unwrap();
        let c = db.lock();
        for i in 1..=320 {
            let id = format!("001122-BULK{i:04}");
            c.execute(
                "INSERT INTO devices(id,manufacturer,model,serial,vendor_id,online,ssid,last_inform) \
                 VALUES(?1,'ZTE','F670L',?2,'zte',1,?3,1000)",
                rusqlite::params![id, format!("BULK{i:04}"), format!("Pelanggan-{i}")],
            )
            .unwrap();
            c.execute(
                "INSERT INTO params(device_id,path,value,vtype,updated_at) VALUES(?1,\
                 'InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username',\
                 ?2,'xsd:string',1000)",
                rusqlite::params![id, format!("user{i}@isp")],
            )
            .unwrap();
            c.execute(
                "INSERT INTO params(device_id,path,value,vtype,updated_at) VALUES(?1,\
                 'InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANIPConnection.1.MACAddress',\
                 ?2,'xsd:string',1000)",
                rusqlite::params![id, format!("AA:BB:CC:00:{:02X}:{:02X}", i / 256, i % 256)],
            )
            .unwrap();
        }
    }
    // Ekspor belum terpasang: bahan isian spreadsheet.
    let exported = client
        .get(format!("{base}/api/odp/assign/unassigned.csv"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(exported.lines().count(), 321, "header + 320 device");
    assert!(exported.contains("user7@isp") && exported.contains("Pelanggan-7"));

    // CSV penugasan 250 baris campuran.
    let mut csv = String::from("serial,username_pppoe,mac,odp,port,olt,pon_port\n");
    for i in 1..=100 {
        csv += &format!("BULK{i:04},,,ODP-A,{i},,\n"); // valid eksplisit
    }
    for i in 101..=150 {
        csv += &format!(",user{i}@isp,,ODP-A,,,\n"); // username, port otomatis
    }
    for i in 151..=170 {
        csv += &format!("BULK{i:04},,,ODP-B,,,\n"); // 16 muat, 4 penuh
    }
    for i in 171..=180 {
        csv += &format!("BULK{i:04},,,ODP-A,{},,\n", i - 170); // bentrok port 1-10
    }
    for i in 181..=190 {
        csv += &format!("TIDAKADA{i},,,ODP-A,,,\n"); // device tidak ditemukan
    }
    for i in 191..=200 {
        csv += &format!("BULK{i:04},,,ODP-GAIB,,,\n"); // ODP tidak ditemukan
    }
    for i in 1..=10 {
        csv += &format!("BULK{i:04},,,ODP-B,,,\n"); // duplikat device
    }
    for i in 211..=220 {
        csv += &format!("BULK{i:04},,,ODP-B,abc,,\n"); // port tidak valid
    }
    for i in 221..=230 {
        csv += &format!(",,AA:BB:CC:00:{:02X}:{:02X},ODP-B,,,\n", i / 256, i % 256);
        // MAC, B penuh
    }
    for i in 231..=240 {
        csv += &format!("BULK{i:04},,,ODP-B,99,,\n"); // melebihi kapasitas
    }
    for i in 241..=250 {
        csv += &format!("BULK{i:04},,,ODP-C,,OLT-Hioso-2,0/1\n"); // valid + isi OLT
    }
    let preview: Value = post(
        format!("{base}/api/odp/assign/preview"),
        json!({"csv": csv}),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let s = &preview["summary"];
    assert_eq!(s["total"], 250, "pratinjau: {s}");
    assert_eq!(s["ok"], 154, "pratinjau: {s}");
    assert_eq!(s["conflict"], 10, "pratinjau: {s}");
    assert_eq!(s["device_not_found"], 10, "pratinjau: {s}");
    assert_eq!(s["odp_not_found"], 10, "pratinjau: {s}");
    assert_eq!(s["over_capacity"], 46, "pratinjau: {s}");
    assert_eq!(s["duplicate"], 10, "pratinjau: {s}");
    assert_eq!(s["invalid"], 10, "pratinjau: {s}");
    // Pratinjau tidak mengubah apa pun.
    let list: Value = client
        .get(format!("{base}/api/odp"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(list["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|o| o["filled"] == 0));

    let report: Value = post(format!("{base}/api/odp/assign/import"), json!({"csv": csv}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(report["applied"], 154, "eksekusi: {}", report["summary"]);
    let list: Value = client
        .get(format!("{base}/api/odp"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let filled = |name: &str| {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["name"] == name)
            .unwrap()["filled"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(
        (filled("ODP-A"), filled("ODP-B"), filled("ODP-C")),
        (128, 16, 10)
    );
    let odp_c = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["name"] == "ODP-C")
        .unwrap();
    assert_eq!(odp_c["olt"], "OLT-Hioso-2", "OLT terisi dari CSV penugasan");
    assert_eq!(odp_c["pon_port"], "0/1");

    // Pewarisan + filter OLT di daftar perangkat.
    let devs: Value = client
        .get(format!("{base}/api/devices?limit=5&olt=OLT-ZTE-1"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(devs["total"], 128, "filter OLT: {devs}");
    assert_eq!(devs["items"][0]["odp_olt"], "OLT-ZTE-1");
    assert_eq!(devs["items"][0]["odp_pon_port"], "1/2/3");

    // Pencarian lokal: ODP, pelanggan via SSID/username, tidak ketemu.
    let search = |q: &str| {
        let (client, token, base) = (client.clone(), token.clone(), base.clone());
        let q = q.to_string();
        async move {
            client
                .get(format!("{base}/api/odp/search?q={q}"))
                .header("authorization", auth(&token))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()
        }
    };
    let found = search("ODP-A").await;
    assert_eq!(found["odps"][0]["name"], "ODP-A");
    assert_eq!(found["odps"][0]["olt"], "OLT-ZTE-1");
    let found = search("Pelanggan-7").await;
    let cust = found["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["serial"] == "BULK0007")
        .expect("pelanggan ketemu via SSID");
    assert_eq!(cust["odp_name"], "ODP-A");
    assert_eq!(cust["odp_port"], 7);
    let found = search("user8@isp").await;
    assert!(
        found["devices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["serial"] == "BULK0008"),
        "ketemu via username: {found}"
    );
    let found = search("zzz-tidak-ada").await;
    assert!(found["odps"].as_array().unwrap().is_empty());
    assert!(found["devices"].as_array().unwrap().is_empty());

    // Assign massal UI API: 50 device, port berurutan, dry-run dulu.
    let resp = post(
        format!("{base}/api/odp"),
        json!({"name":"ODP-D","latitude":-6.98,"longitude":110.42,"capacity":64}),
    )
    .send()
    .await
    .unwrap();
    let odp_d = resp.json::<Value>().await.unwrap()["id"].as_i64().unwrap();
    let ids: Vec<String> = (251..=300).map(|i| format!("001122-BULK{i:04}")).collect();
    let dry: Value = post(
        format!("{base}/api/odp/{odp_d}/assign-bulk"),
        json!({"device_ids": ids, "dry_run": true}),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(dry["summary"]["ok"], 50, "dry-run: {}", dry["summary"]);
    assert_eq!(dry["rows"][0]["port"], 1);
    assert_eq!(dry["rows"][49]["port"], 50);
    let done: Value = post(
        format!("{base}/api/odp/{odp_d}/assign-bulk"),
        json!({"device_ids": ids}),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(done["applied"], 50);

    // Bentrok yang muncul antara pratinjau dan eksekusi: dilaporkan,
    // penghuni port tidak ditimpa.
    let csv2 = "serial,odp,port\nBULK0301,ODP-D,51\n";
    let preview: Value = post(
        format!("{base}/api/odp/assign/preview"),
        json!({"csv": csv2}),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(preview["summary"]["ok"], 1);
    let resp = post(
        format!("{base}/api/odp/{odp_d}/assign"),
        json!({"device_id":"001122-BULK0302","port":51}),
    )
    .send()
    .await
    .unwrap();
    assert!(resp.status().is_success());
    let report: Value = post(
        format!("{base}/api/odp/assign/import"),
        json!({"csv": csv2}),
    )
    .send()
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(report["applied"], 0);
    assert_eq!(report["summary"]["conflict"], 1);
    let list: Value = client
        .get(format!("{base}/api/odp"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let port51 = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["name"] == "ODP-D")
        .unwrap()["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["port"] == 51)
        .unwrap();
    assert_eq!(port51["serial"], "BULK0302", "penghuni tidak tertimpa");

    // CSV ODP round-trip kolom OLT/PON.
    let exported = client
        .get(format!("{base}/api/odp/export.csv"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        exported.contains("OLT-ZTE-1,1/2/3"),
        "ekspor ODP: {exported}"
    );
    let report: Value = post(format!("{base}/api/odp/import"), json!({"csv": exported}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(report["created"], 0);
    assert_eq!(report["updated"], 4);
    assert_eq!(report["failed"].as_array().unwrap().len(), 0);

    // Audit satu entri ringkas per batch.
    let audit: Value = client
        .get(format!("{base}/api/audit"))
        .header("authorization", auth(&token))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let text = audit.to_string();
    assert!(
        text.contains("odp_assign_csv") && text.contains("154 diterapkan"),
        "audit: {text}"
    );
    assert!(text.contains("odp_assign_bulk"));
    let _ = odp_ids;
    r.shutdown();
}

#[tokio::test]
async fn status_tiga_tingkat_dan_filter() {
    let (r, client, token) = start_test("status3").await;
    let mut sim = Sim::new("ZTE", "F670L", "ZTEGCSTATUS");
    sim.session(&client, r.cwmp_addr).await;
    let get = |path: String| {
        let (c, t) = (client.clone(), token.clone());
        async move {
            c.get(path)
                .header("authorization", auth(&t))
                .send()
                .await
                .unwrap()
                .json::<Value>()
                .await
                .unwrap()
        }
    };
    let base = format!("http://{}", r.admin_addr);
    // Baru Inform -> active, filter active menemukan, stale/offline tidak.
    let devs = get(format!("{base}/api/devices?filter=active")).await;
    assert_eq!(devs["total"], 1);
    assert_eq!(devs["items"][0]["status"], "active");
    assert_eq!(
        get(format!("{base}/api/devices?filter=stale")).await["total"],
        0
    );
    // Mundurkan last_inform 30 menit (interval 300: stale <=3600).
    {
        let c = r.state.db.lock();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        c.execute(
            &format!(
                "UPDATE devices SET last_inform={}, periodic_interval=300",
                now - 1800
            ),
            [],
        )
        .unwrap();
    }
    let devs = get(format!("{base}/api/devices?filter=stale")).await;
    assert_eq!(devs["total"], 1);
    assert_eq!(devs["items"][0]["status"], "stale");
    let stats = get(format!("{base}/api/stats")).await;
    assert_eq!(stats["stale"], 1);
    assert_eq!(stats["active"], 0);
    // Mundurkan 2 jam -> offline.
    {
        let c = r.state.db.lock();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        c.execute(
            &format!("UPDATE devices SET last_inform={}", now - 7200),
            [],
        )
        .unwrap();
    }
    assert_eq!(
        get(format!("{base}/api/devices?filter=offline")).await["total"],
        1
    );
    r.shutdown();
}

#[tokio::test]
async fn detail_satset_odp_lite_ports_dan_etag_index() {
    let (r, client, token) = start_test("detail-satset").await;
    let base = format!("http://{}", r.admin_addr);
    let a = auth(&token);
    // Satu ODP + device terpasang langsung di DB.
    let odp_id: i64 = {
        let c = r.state.db.lock();
        c.execute(
            "INSERT INTO odp(name,latitude,longitude,capacity,olt,pon_port) VALUES('ODP-LITE',-6.9,110.4,16,'OLT-1','PON1')",
            [],
        )
        .unwrap();
        let id = c.last_insert_rowid();
        c.execute(
            "INSERT INTO devices(id,manufacturer,model,serial,vendor_id,odp_id,odp_port) VALUES('dev-lite','ZTE','F670L','SN-LITE','zte',?1,3)",
            [id],
        )
        .unwrap();
        id
    };
    // lite: opsi dropdown tanpa penghuni semua ODP.
    let lite: Value = client
        .get(format!("{base}/api/odp?lite=1"))
        .header("Authorization", &a)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(lite["items"][0]["name"], "ODP-LITE");
    assert_eq!(lite["items"][0]["filled"], 1);
    assert!(lite["items"][0].get("devices").is_none());
    // ports: penghuni satu ODP saja.
    let ports: Value = client
        .get(format!("{base}/api/odp/{odp_id}/ports"))
        .header("Authorization", &a)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ports["devices"][0]["port"], 3);
    assert_eq!(ports["devices"][0]["serial"], "SN-LITE");
    // Index: ETag lalu revalidasi 304 tanpa body.
    let first = client.get(format!("{base}/")).send().await.unwrap();
    assert_eq!(first.status(), 200);
    let etag = first
        .headers()
        .get("etag")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let second = client
        .get(format!("{base}/"))
        .header("If-None-Match", &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(second.status(), 304);
    assert!(second.bytes().await.unwrap().is_empty());
    r.shutdown();
}
