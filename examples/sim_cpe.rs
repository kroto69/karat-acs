//! Simulator CPE TR-069: pura-pura jadi ONU ZTE F670L / Huawei / GM220 / custom.
//! Pakai: cargo run --example sim_cpe -- --acs http://127.0.0.1:7547/ --vendor zte
//! Opsi: --serial X --manufacturer Y --model Z --count 10 --fault-paths a,b
//!       --listen 7548 (terima Connection Request, lalu Inform lagi) --seconds 60
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

struct Args {
    acs: String,
    vendor: String,
    serial: String,
    manufacturer: String,
    model: String,
    count: usize,
    fault_paths: Vec<String>,
    fault_contains: Vec<String>,
    listen: u16,
    seconds: u64,
}
fn parse_args() -> Args {
    let mut a = Args {
        acs: "http://127.0.0.1:7547/".into(),
        vendor: "zte".into(),
        serial: String::new(),
        manufacturer: String::new(),
        model: String::new(),
        count: 1,
        fault_paths: vec![],
        fault_contains: vec![],
        listen: 0,
        seconds: 0,
    };
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < argv.len() {
        let v = argv.get(i + 1).cloned().unwrap_or_default();
        match argv[i].as_str() {
            "--acs" => a.acs = v,
            "--vendor" => a.vendor = v,
            "--serial" => a.serial = v,
            "--manufacturer" => a.manufacturer = v,
            "--model" => a.model = v,
            "--count" => a.count = v.parse().unwrap_or(1),
            "--fault-paths" => a.fault_paths = v.split(',').map(|s| s.trim().to_string()).collect(),
            "--fault-contains" => {
                a.fault_contains = v.split(',').map(|s| s.trim().to_string()).collect()
            }
            "--listen" => a.listen = v.parse().unwrap_or(0),
            "--seconds" => a.seconds = v.parse().unwrap_or(0),
            "--help" | "-h" => {
                println!("sim_cpe --acs URL --vendor zte|huawei|gm220|custom --serial X --manufacturer Y --model Z --count N --fault-paths a,b --listen PORT --seconds N");
                std::process::exit(0);
            }
            other => eprintln!("argumen tidak dikenal: {other}"),
        }
        i += 2;
    }
    let (manuf, model, serial) = match a.vendor.as_str() {
        "huawei" => ("Huawei", "HG8245H", "HWTC12345678"),
        "gm220" => ("CIOT", "GM220-S", "CIOT87654321"),
        "custom" => ("ACME", "X1", "ACME0001"),
        _ => ("ZTE", "F670L", "ZTEGC1234567"),
    };
    if a.manufacturer.is_empty() {
        a.manufacturer = manuf.into();
    }
    if a.model.is_empty() {
        a.model = model.into();
    }
    if a.serial.is_empty() {
        a.serial = serial.into();
    }
    a
}

struct Sim {
    args_manufacturer: String,
    args_model: String,
    serial: String,
    values: HashMap<String, String>,
    wan_objects: HashSet<String>,
    fault_paths: Vec<String>,
    fault_contains: Vec<String>,
    cookie: String,
    conn_req_url: String,
}
impl Sim {
    fn fault_match(&self, path: &str) -> bool {
        self.fault_paths.iter().any(|f| f == path)
            || self
                .fault_contains
                .iter()
                .any(|f| !f.is_empty() && path.contains(f.as_str()))
    }
    /// Objek WAN dari sebuah path leaf, mis. ...WANConnectionDevice.1.WANPPPConnection.2.Enable
    /// -> ...WANConnectionDevice.1.WANPPPConnection.2. None bila bukan path WAN koneksi.
    fn wan_object_of(path: &str) -> Option<String> {
        let marker = "WANConnectionDevice.";
        let i = path.find(marker)?;
        let rest = &path[i + marker.len()..];
        let parts: Vec<&str> = rest.split('.').collect();
        if parts.len() < 3 || (parts[1] != "WANPPPConnection" && parts[1] != "WANIPConnection") {
            return None;
        }
        Some(format!(
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.{}.{}.{}.",
            parts[0], parts[1], parts[2]
        ))
    }
    fn wan_exists(&self, path: &str) -> bool {
        match Self::wan_object_of(path) {
            Some(obj) => self.wan_objects.contains(&obj),
            None => true,
        }
    }
    fn fault_xml(wrap: &dyn Fn(String) -> String, code: &str) -> String {
        wrap(format!("<soap-env:Fault><faultcode>Client</faultcode><faultstring>CWMP fault</faultstring><detail><cwmp:Fault><FaultCode>{code}</FaultCode><FaultString>Invalid parameter name</FaultString></cwmp:Fault></detail></soap-env:Fault>"))
    }

    fn instance_of(path: &str, marker: &str) -> usize {
        path.split(marker)
            .nth(1)
            .and_then(|r| r.split('.').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(1)
    }
    fn value_for(&self, path: &str) -> String {
        if let Some(v) = self.values.get(path) {
            return v.clone();
        }
        let p = path;
        if p.ends_with("RXPower") || p.ends_with("RxPower") || p.ends_with("OpticalPower") {
            "-24.50".into()
        } else if p.ends_with("TXPower") || p.ends_with("TxPower") {
            "2.59".into()
        } else if p.ends_with("TransceiverTemperature") {
            "35.31".into()
        } else if p.ends_with("BiasCurrent") {
            "13.7".into()
        } else if p.ends_with("DeviceInfo.Manufacturer") {
            self.args_manufacturer.clone()
        } else if p.ends_with("DeviceInfo.ModelName") || p.ends_with("DeviceInfo.ProductClass") {
            self.args_model.clone()
        } else if p.ends_with("DeviceInfo.SerialNumber") {
            self.serial.clone()
        } else if p.ends_with("HardwareVersion") {
            "V1.0".into()
        } else if p.ends_with("SoftwareVersion") {
            "V9.0.10P1N12A".into()
        } else if p.ends_with("UpTime") || p.ends_with(".Uptime") {
            "86400".into()
        } else if p.ends_with("ConnectionRequestURL") {
            self.conn_req_url.clone()
        } else if p.ends_with("PeriodicInformInterval") {
            "60".into()
        } else if p.ends_with("PeriodicInformEnable") {
            "1".into()
        } else if p.ends_with("ExternalIPAddress") {
            "100.64.1.23".into()
        } else if p.ends_with("ConnectionStatus") {
            "Connected".into()
        } else if p.ends_with(".Username") {
            "pelanggan@isp".into()
        } else if p.ends_with(".Password")
            || p.contains("Password")
            || p.contains("Passphrase")
            || p.contains("PreSharedKey")
        {
            String::new()
        } else if p.ends_with(".SSID") {
            let i = Self::instance_of(p, "WLANConfiguration.");
            [
                "WiFi-Simulator",
                "WiFi-Tamu",
                "WiFi-Keluarga",
                "WiFi-IoT",
                "WiFi-Simulator-5G",
            ]
            .get(i - 1)
            .unwrap_or(&"WiFi-Simulator")
            .to_string()
        } else if p.ends_with(".Enable")
            || p.ends_with("DHCPServerEnable")
            || p.ends_with(".Active")
        {
            "1".into()
        } else if p.ends_with(".Channel") {
            let i = Self::instance_of(p, "WLANConfiguration.");
            ["6", "1", "11", "6", "36"]
                .get(i - 1)
                .unwrap_or(&"6")
                .to_string()
        } else if p.ends_with("TotalAssociations") || p.ends_with("AssociatedDeviceNumberOfEntries")
        {
            let i = Self::instance_of(p, "WLANConfiguration.");
            ["3", "1", "2", "0", "4"]
                .get(i - 1)
                .unwrap_or(&"0")
                .to_string()
        } else if p.ends_with("InterfaceType") {
            let i = Self::instance_of(p, "Hosts.Host.");
            if i.is_multiple_of(3) {
                "Ethernet".into()
            } else {
                "802.11".into()
            }
        } else if p.ends_with("Layer1Interface") {
            "Device.WiFi.SSID.1".into()
        } else if (p.ends_with("MACAddress") || p.ends_with("PhysAddress"))
            && p.contains("Hosts.Host.")
        {
            format!("AA:BB:CC:DD:EE:{:02X}", Self::instance_of(p, "Hosts.Host."))
        } else if p.ends_with("BSSID") || p.ends_with("MACAddress") || p.ends_with("PhysAddress") {
            "AA:BB:CC:DD:EE:01".into()
        } else if p.ends_with("BeaconType") {
            "11i".into()
        } else if p.ends_with("IPAddress") && p.contains("Hosts.Host.") {
            format!("192.168.1.{}", 100 + Self::instance_of(p, "Hosts.Host."))
        } else if p.ends_with("IPAddress") {
            "192.168.1.100".into()
        } else if p.ends_with("IPInterfaceIPAddress") {
            "192.168.1.1".into()
        } else if p.ends_with("SubnetMask") {
            "255.255.255.0".into()
        } else if p.ends_with("MinAddress") {
            "192.168.1.100".into()
        } else if p.ends_with("MaxAddress") {
            "192.168.1.200".into()
        } else if p.ends_with("HostName") {
            let i = Self::instance_of(p, "Hosts.Host.");
            [
                "HP-Pelanggan",
                "Laptop-Kerja",
                "TV-Ruang-Tamu",
                "Printer",
                "CCTV-Depan",
                "Tablet-Anak",
            ]
            .get(i - 1)
            .map(|v| v.to_string())
            .unwrap_or_else(|| format!("Klien-{i}"))
        } else if p.ends_with("DNSServers") {
            "8.8.8.8,1.1.1.1".into()
        } else if p.ends_with("NTPServer1") {
            "id.pool.ntp.org".into()
        } else if p.ends_with("ManagementServer.URL") {
            "http://127.0.0.1:7547/".into()
        } else {
            "0".into()
        }
    }
    fn inform_xml(&self) -> String {
        format!(
            r#"<?xml version="1.0"?><soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<soap-env:Header><cwmp:ID>1</cwmp:ID></soap-env:Header><soap-env:Body><cwmp:Inform>
<DeviceId><Manufacturer>{}</Manufacturer><OUI>001122</OUI><ProductClass>{}</ProductClass><SerialNumber>{}</SerialNumber></DeviceId>
<Event><EventStruct><EventCode>2 PERIODIC</EventCode><CommandKey></CommandKey></EventStruct></Event>
<MaxEnvelopes>1</MaxEnvelopes><CurrentTime>2026-12-15T22:00:00</CurrentTime><RetryCount>0</RetryCount>
<ParameterList>
<ParameterValueStruct><Name>InternetGatewayDevice.ManagementServer.ConnectionRequestURL</Name><Value xsi:type="xsd:string">{}</Value></ParameterValueStruct>
<ParameterValueStruct><Name>InternetGatewayDevice.ManagementServer.PeriodicInformInterval</Name><Value xsi:type="xsd:unsignedInt">60</Value></ParameterValueStruct>
<ParameterValueStruct><Name>InternetGatewayDevice.DeviceInfo.ModelName</Name><Value xsi:type="xsd:string">{}</Value></ParameterValueStruct>
</ParameterList></cwmp:Inform></soap-env:Body></soap-env:Envelope>"#,
            self.args_manufacturer,
            self.args_model,
            self.serial,
            self.conn_req_url,
            self.args_model
        )
    }
    fn respond(&mut self, xml: &str) -> Option<String> {
        let id = extract(xml, "<cwmp:ID", "</cwmp:ID>")
            .and_then(|s| s.rsplit('>').next().map(|x| x.to_string()))
            .unwrap_or_else(|| "1".into());
        let wrap = |body: String| {
            format!(
                r#"<?xml version="1.0"?><soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><soap-env:Header><cwmp:ID>{id}</cwmp:ID></soap-env:Header><soap-env:Body>{body}</soap-env:Body></soap-env:Envelope>"#
            )
        };
        if xml.contains("GetParameterValues") && !xml.contains("Response") {
            let paths = extract_all(xml, "<string>", "</string>");
            if let Some(bad) = paths
                .iter()
                .find(|p| self.fault_match(p) || !self.wan_exists(p))
            {
                println!("[sim {}] fault 9005 untuk {bad}", self.serial);
                return Some(wrap(r#"<soap-env:Fault><faultcode>Client</faultcode><faultstring>CWMP fault</faultstring><detail><cwmp:Fault><FaultCode>9005</FaultCode><FaultString>Invalid parameter name</FaultString></cwmp:Fault></detail></soap-env:Fault>"#.into()));
            }
            let items: String = paths.iter().map(|p| format!(
                "<ParameterValueStruct><Name>{p}</Name><Value xsi:type=\"xsd:string\">{}</Value></ParameterValueStruct>",
                self.value_for(p))).collect();
            println!(
                "[sim {}] GetParameterValues {} path",
                self.serial,
                paths.len()
            );
            return Some(wrap(format!("<cwmp:GetParameterValuesResponse><ParameterList>{items}</ParameterList></cwmp:GetParameterValuesResponse>")));
        }
        if xml.contains("SetParameterValues") && !xml.contains("Response") {
            let names: Vec<String> = extract_all(xml, "<Name>", "</Name>");
            if let Some(bad) = names
                .iter()
                .find(|p| self.fault_match(p) || !self.wan_exists(p))
            {
                println!("[sim {}] SET fault 9005 untuk {bad}", self.serial);
                return Some(Self::fault_xml(&wrap, "9005"));
            }
            for chunk in xml.split("<ParameterValueStruct>").skip(1) {
                if let (Some(name), Some(val)) = (
                    extract(chunk, "<Name>", "</Name>"),
                    extract(chunk, "<Value", "</Value>")
                        .and_then(|s| s.rsplit('>').next().map(|x| x.to_string())),
                ) {
                    println!("[sim {}] SET {name} = {val}", self.serial);
                    if name.ends_with(".Enable") {
                        if let Some(obj) = Self::wan_object_of(&name) {
                            let on = val == "1" || val.eq_ignore_ascii_case("true");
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
            return Some(wrap("<cwmp:SetParameterValuesResponse><Status>0</Status></cwmp:SetParameterValuesResponse>".into()));
        }
        if xml.contains("GetParameterNames") {
            let prefix = extract(xml, "<ParameterPath>", "</ParameterPath>").unwrap_or_default();
            let mut names: Vec<String> = self
                .values
                .keys()
                .filter(|k| prefix.is_empty() || k.starts_with(&prefix))
                .cloned()
                .collect();
            for obj in &self.wan_objects {
                for leaf in ["Enable", "Name", "ConnectionStatus", "ExternalIPAddress"] {
                    let n = format!("{obj}{leaf}");
                    if (prefix.is_empty() || n.starts_with(&prefix)) && !names.contains(&n) {
                        names.push(n);
                    }
                }
            }
            if names.is_empty() {
                names.push("InternetGatewayDevice.DeviceInfo.UpTime".into());
            }
            names.sort();
            let items: String = names
                .iter()
                .map(|n| format!("<ParameterInfoStruct><Name>{n}</Name><Writable>1</Writable></ParameterInfoStruct>"))
                .collect();
            return Some(wrap(format!(
                "<cwmp:GetParameterNamesResponse><ParameterList>{items}</ParameterList></cwmp:GetParameterNamesResponse>"
            )));
        }
        if xml.contains("AddObject") && !xml.contains("Response") {
            let object = extract(xml, "<ObjectName>", "</ObjectName>").unwrap_or_default();
            let wan_root = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.";
            let instance = if object == wan_root {
                let next = self
                    .wan_objects
                    .iter()
                    .filter_map(|o| {
                        o.strip_prefix(wan_root)
                            .and_then(|r| r.split('.').next())
                            .and_then(|n| n.parse::<i64>().ok())
                    })
                    .max()
                    .unwrap_or(0)
                    + 1;
                // WCD kosong belum punya koneksi; tandai lewat placeholder object.
                self.wan_objects.insert(format!("{wan_root}{next}."));
                next
            } else if let Some(rest) = object.strip_prefix(wan_root) {
                // rest = "{wcd}.WANPPPConnection." atau "{wcd}.WANIPConnection."
                let parts: Vec<&str> = rest.split('.').collect();
                if parts.len() < 2 {
                    return Some(Self::fault_xml(&wrap, "9005"));
                }
                let (wcd, conn_obj) = (parts[0], parts[1]);
                let wcd_exists = self
                    .wan_objects
                    .iter()
                    .any(|o| o.starts_with(&format!("{wan_root}{wcd}.")));
                if !wcd_exists {
                    println!("[sim {}] AddObject fault: WCD.{wcd} tidak ada", self.serial);
                    return Some(Self::fault_xml(&wrap, "9005"));
                }
                let prefix = format!("{wan_root}{wcd}.{conn_obj}.");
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
                println!(
                    "[sim {}] AddObject {object} -> instance {next}",
                    self.serial
                );
                next
            } else {
                2
            };
            return Some(wrap(format!("<cwmp:AddObjectResponse><InstanceNumber>{instance}</InstanceNumber><Status>0</Status></cwmp:AddObjectResponse>")));
        }
        if xml.contains("DeleteObject") {
            let object = extract(xml, "<ObjectName>", "</ObjectName>").unwrap_or_default();
            let existed = self.wan_objects.iter().any(|o| o.starts_with(&object));
            if object.contains("WANConnectionDevice") && !existed {
                return Some(Self::fault_xml(&wrap, "9005"));
            }
            self.wan_objects.retain(|o| !o.starts_with(&object));
            self.values.retain(|k, _| !k.starts_with(&object));
            println!("[sim {}] DeleteObject {object}", self.serial);
            return Some(wrap(
                "<cwmp:DeleteObjectResponse><Status>0</Status></cwmp:DeleteObjectResponse>".into(),
            ));
        }
        if xml.contains("Download") && !xml.contains("Response") {
            println!(
                "[sim {}] Download firmware diterima (simulasi)",
                self.serial
            );
            return Some(wrap("<cwmp:DownloadResponse><Status>0</Status><StartTime>2026-12-15T22:00:00</StartTime><CompleteTime>2026-12-15T22:00:05</CompleteTime></cwmp:DownloadResponse>".into()));
        }
        if xml.contains("FactoryReset") {
            println!("[sim {}] FactoryReset (simulasi)", self.serial);
            return Some(wrap("<cwmp:FactoryResetResponse/>".into()));
        }
        if xml.contains("Reboot") {
            println!("[sim {}] Reboot (simulasi)", self.serial);
            return Some(wrap("<cwmp:RebootResponse/>".into()));
        }
        None
    }
    fn session(&mut self, acs: &str) {
        let (status, _body) = http_post(acs, &self.inform_xml(), &mut self.cookie);
        println!("[sim {}] Inform -> HTTP {status}", self.serial);
        let mut next = String::new();
        for _ in 0..200 {
            let (status, body) = http_post(acs, &next, &mut self.cookie);
            if status == 204 || body.trim().is_empty() {
                break;
            }
            match self.respond(&body) {
                Some(resp) => next = resp,
                None => break,
            }
        }
        println!("[sim {}] sesi selesai", self.serial);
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
        let Some(end_index) = rest.find(end) else {
            break;
        };
        let adv = end_index + end.len();
        out.push(v);
        rest = &rest[adv..];
    }
    out
}
fn http_post(url: &str, body: &str, cookie: &mut String) -> (u16, String) {
    let stripped = url.strip_prefix("http://").unwrap_or(url);
    let (hostport, path) = match stripped.find('/') {
        Some(i) => (&stripped[..i], &stripped[i..]),
        None => (stripped, "/"),
    };
    let mut stream = match TcpStream::connect(hostport) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[sim] konek {hostport} gagal: {e}");
            return (0, String::new());
        }
    };
    let cookie_hdr = if cookie.is_empty() {
        String::new()
    } else {
        format!("Cookie: ACSSESSION={cookie}\r\n")
    };
    let req = format!("POST {path} HTTP/1.1\r\nHost: {hostport}\r\nContent-Type: text/xml\r\nContent-Length: {}\r\n{cookie_hdr}Connection: close\r\n\r\n{body}",
        body.len());
    if stream.write_all(req.as_bytes()).is_err() {
        return (0, String::new());
    }
    let mut raw = String::new();
    let _ = stream.read_to_string(&mut raw);
    let status: u16 = raw
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    // Cari nama cookie case-insensitive, tapi nilai cookie case-sensitive: jangan di-lowercase.
    let lower = raw.to_ascii_lowercase();
    if let Some(i) = lower.find("acssession=") {
        let rest = &raw[i + "acssession=".len()..];
        let end = rest.find([';', '\r', '\n']).unwrap_or(rest.len());
        *cookie = rest[..end].trim().to_string();
    }
    let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn main() {
    let args = parse_args();
    let summoned = Arc::new(AtomicBool::new(false));
    let conn_req_url = if args.listen > 0 {
        let flag = summoned.clone();
        let port = args.listen;
        std::thread::spawn(move || {
            if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
                println!("[sim] dengar Connection Request di 127.0.0.1:{port}");
                for mut s in listener.incoming().flatten() {
                    let mut buf = [0u8; 2048];
                    let _ = s.read(&mut buf);
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    println!("[sim] Connection Request diterima -> Inform");
                    flag.store(true, Ordering::SeqCst);
                }
            }
        });
        format!("http://127.0.0.1:{}/", args.listen)
    } else {
        "http://127.0.0.1:7548/".to_string()
    };
    let mut sims: Vec<Sim> = (0..args.count)
        .map(|i| Sim {
            args_manufacturer: args.manufacturer.clone(),
            args_model: args.model.clone(),
            serial: if args.count > 1 {
                format!("{}-{:03}", args.serial, i + 1)
            } else {
                args.serial.clone()
            },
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
                // F460/F609 keluarga CT-COM: leaf service/binding CT-COM +
                // link-config level WCD (jalur deteksi leaf + VLAN CT-COM).
                let m = args.model.to_ascii_uppercase();
                if m.contains("F460") || m.contains("F609") {
                    v.insert(format!("{base}X_CT-COM_ServiceList"), "TR069,INTERNET".into());
                    v.insert(
                        format!("{base}X_CT-COM_LanInterface"),
                        "InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.1".into(),
                    );
                    let link = if m.contains("F609") {
                        "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.X_CT-COM_WANEponLinkConfig."
                    } else {
                        "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.X_CT-COM_WANGponLinkConfig."
                    };
                    v.insert(format!("{link}Enable"), "1".into());
                    v.insert(format!("{link}Mode"), "2".into());
                    v.insert(format!("{link}VLANIDMark"), "99".into());
                }
                v
            },
            wan_objects: {
                let mut s = HashSet::new();
                s.insert(
                    "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1."
                        .to_string(),
                );
                s
            },
            fault_paths: args.fault_paths.clone(),
            fault_contains: args.fault_contains.clone(),
            cookie: String::new(),
            conn_req_url: conn_req_url.clone(),
        })
        .collect();
    for sim in sims.iter_mut() {
        sim.session(&args.acs);
    }
    if args.listen > 0 || args.seconds > 0 {
        let deadline = std::time::Instant::now()
            + std::time::Duration::from_secs(if args.seconds > 0 { args.seconds } else { 3600 });
        while std::time::Instant::now() < deadline {
            if summoned.swap(false, Ordering::SeqCst) {
                for sim in sims.iter_mut() {
                    sim.session(&args.acs);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
}
