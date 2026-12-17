//! Parser + builder SOAP/CWMP minimal, aman: tolak DOCTYPE/ENTITY (anti entity-expansion),
//! hanya entity XML standar + numeric yang didekode.

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String, // local name tanpa prefix
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Node>,
}
impl Node {
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
    pub fn text_trim(&self) -> &str {
        self.text.trim()
    }
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name || k.ends_with(&format!(":{name}")))
            .map(|(_, v)| v.as_str())
    }
    pub fn find_deep(&self, name: &str) -> Option<&Node> {
        if self.name == name {
            return Some(self);
        }
        for c in &self.children {
            if let Some(n) = c.find_deep(name) {
                return Some(n);
            }
        }
        None
    }
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(end) = tail.find(';') {
            let ent = &tail[1..end];
            let decoded: Option<String> = match ent {
                "amp" => Some("&".into()),
                "lt" => Some("<".into()),
                "gt" => Some(">".into()),
                "quot" => Some("\"".into()),
                "apos" => Some("'".into()),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                }
                _ if ent.starts_with('#') => ent[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string()),
                _ => None,
            };
            if let Some(d) = decoded {
                out.push_str(&d);
                rest = &tail[end + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

pub fn parse_xml(input: &str) -> Result<Node, String> {
    let lower = input.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") {
        return Err("DOCTYPE/ENTITY ditolak".into());
    }
    let bytes = input.as_bytes();
    let mut pos = 0usize;
    let mut stack: Vec<Node> = vec![Node {
        name: "#root".into(),
        ..Default::default()
    }];
    while pos < bytes.len() {
        if bytes[pos] == b'<' {
            if input[pos..].starts_with("<!--") {
                let end = input[pos..].find("-->").ok_or("komentar tidak ditutup")? + pos + 3;
                pos = end;
                continue;
            }
            if input[pos..].starts_with("<![CDATA[") {
                let start = pos + 9;
                let end = input[start..].find("]]>").ok_or("CDATA tidak ditutup")? + start;
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&input[start..end]);
                }
                pos = end + 3;
                continue;
            }
            if input[pos..].starts_with("<?") {
                let end = input[pos..].find("?>").ok_or("PI tidak ditutup")? + pos + 2;
                pos = end;
                continue;
            }
            let end = find_tag_end(input, pos)?;
            let tag = &input[pos + 1..end];
            pos = end + 1;
            if let Some(close) = tag.strip_prefix('/') {
                let name = local_name(close.trim());
                if stack.len() <= 1 {
                    return Err(format!("tag penutup berlebih: {name}"));
                }
                let Some(node) = stack.pop() else {
                    return Err(format!("tag penutup berlebih: {name}"));
                };
                if node.name != name {
                    return Err(format!("tag tidak cocok: {} vs /{}", node.name, name));
                }
                let Some(parent) = stack.last_mut() else {
                    return Err("XML tidak seimbang".into());
                };
                parent.children.push(node);
            } else {
                let self_close = tag.ends_with('/');
                let tag = if self_close {
                    &tag[..tag.len() - 1]
                } else {
                    tag
                };
                let (name, attrs) = parse_tag(tag);
                let node = Node {
                    name: local_name(&name),
                    attrs,
                    text: String::new(),
                    children: vec![],
                };
                if self_close {
                    let Some(parent) = stack.last_mut() else {
                        return Err("XML tidak seimbang".into());
                    };
                    parent.children.push(node);
                } else {
                    stack.push(node);
                    if stack.len() > 64 {
                        return Err("XML terlalu dalam".into());
                    }
                }
            }
        } else {
            let next = input[pos..]
                .find('<')
                .map(|i| i + pos)
                .unwrap_or(bytes.len());
            let text = decode_entities(&input[pos..next]);
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&text);
            }
            pos = next;
        }
    }
    if stack.len() != 1 {
        return Err("XML tidak ditutup".into());
    }
    let Some(root) = stack.pop() else {
        return Err("XML kosong".into());
    };
    root.children
        .into_iter()
        .next()
        .ok_or_else(|| "XML kosong".to_string())
}
fn find_tag_end(input: &str, pos: usize) -> Result<usize, String> {
    let mut in_q: Option<u8> = None;
    for (i, b) in input.bytes().enumerate().skip(pos + 1) {
        match in_q {
            Some(q) if b == q => in_q = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => in_q = Some(b),
            None if b == b'>' => return Ok(i),
            None => {}
        }
    }
    Err("tag tidak ditutup".into())
}
fn local_name(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).trim().to_string()
}
fn parse_tag(tag: &str) -> (String, Vec<(String, String)>) {
    let tag = tag.trim();
    let mut parts = tag.splitn(2, char::is_whitespace);
    let name = parts.next().unwrap_or("").to_string();
    let mut attrs = Vec::new();
    let rest = parts.next().unwrap_or("");
    let mut s = rest;
    loop {
        s = s.trim_start();
        if s.is_empty() {
            break;
        }
        let Some(eq) = s.find('=') else { break };
        let key = s[..eq].trim().to_string();
        let after = s[eq + 1..].trim_start();
        if after.is_empty() {
            break;
        }
        let q = after.as_bytes()[0];
        if q == b'"' || q == b'\'' {
            if let Some(end) = after[1..].find(q as char) {
                attrs.push((key, decode_entities(&after[1..1 + end])));
                s = &after[end + 2..];
                continue;
            }
        }
        break;
    }
    (name, attrs)
}

pub fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn envelope(id: &str, body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:soap-enc="http://schemas.xmlsoap.org/soap/encoding/" xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
<soap-env:Header><cwmp:ID soap-env:mustUnderstand="1">{}</cwmp:ID></soap-env:Header>
<soap-env:Body>{}</soap-env:Body>
</soap-env:Envelope>"#,
        escape_xml(id),
        body
    )
}
pub fn inform_response(id: &str) -> String {
    envelope(
        id,
        "<cwmp:InformResponse><MaxEnvelopes>1</MaxEnvelopes></cwmp:InformResponse>",
    )
}
pub fn get_parameter_values(id: &str, paths: &[String]) -> String {
    let items: String = paths
        .iter()
        .map(|p| format!("<string>{}</string>", escape_xml(p)))
        .collect();
    envelope(
        id,
        &format!(
            r#"<cwmp:GetParameterValues><ParameterNames soap-enc:arrayType="xsd:string[{}]">{}</ParameterNames></cwmp:GetParameterValues>"#,
            paths.len(),
            items
        ),
    )
}
pub fn set_parameter_values(id: &str, values: &[(String, String, String)]) -> String {
    let items: String = values.iter().map(|(n, v, t)| format!(
        "<ParameterValueStruct><Name>{}</Name><Value xsi:type=\"{}\">{}</Value></ParameterValueStruct>",
        escape_xml(n), escape_xml(t), escape_xml(v))).collect();
    envelope(
        id,
        &format!(
            r#"<cwmp:SetParameterValues><ParameterList soap-enc:arrayType="cwmp:ParameterValueStruct[{}]">{}</ParameterList><ParameterKey>satset</ParameterKey></cwmp:SetParameterValues>"#,
            values.len(),
            items
        ),
    )
}
pub fn add_object(id: &str, object: &str) -> String {
    envelope(id, &format!("<cwmp:AddObject><ObjectName>{}</ObjectName><ParameterKey>satset</ParameterKey></cwmp:AddObject>", escape_xml(object)))
}
pub fn delete_object(id: &str, object: &str) -> String {
    envelope(id, &format!("<cwmp:DeleteObject><ObjectName>{}</ObjectName><ParameterKey>satset</ParameterKey></cwmp:DeleteObject>", escape_xml(object)))
}
pub fn reboot(id: &str) -> String {
    envelope(
        id,
        "<cwmp:Reboot><CommandKey>satset</CommandKey></cwmp:Reboot>",
    )
}
pub fn factory_reset(id: &str) -> String {
    envelope(id, "<cwmp:FactoryReset/>")
}
pub fn download(
    id: &str,
    url: &str,
    file_type: &str,
    file_name: &str,
    user: &str,
    pass: &str,
) -> String {
    envelope(id, &format!(
        "<cwmp:Download><CommandKey>satset</CommandKey><FileType>{}</FileType><URL>{}</URL><Username>{}</Username><Password>{}</Password><FileSize>0</FileSize><TargetFileName>{}</TargetFileName><DelaySeconds>0</DelaySeconds><SuccessURL></SuccessURL><FailureURL></FailureURL></cwmp:Download>",
        escape_xml(file_type), escape_xml(url), escape_xml(user), escape_xml(pass), escape_xml(file_name)))
}
pub fn get_parameter_names(id: &str, path: &str, next_level: bool) -> String {
    envelope(id, &format!(
        "<cwmp:GetParameterNames><ParameterPath>{}</ParameterPath><NextLevel>{}</NextLevel></cwmp:GetParameterNames>",
        escape_xml(path), if next_level { 1 } else { 0 }))
}

/// Ambil body SOAP (anak pertama Body) + cwmp:ID.
pub fn soap_body(root: &Node) -> Option<(String, &Node)> {
    let id = root
        .find_deep("ID")
        .map(|n| n.text_trim().to_string())
        .unwrap_or_else(|| "1".into());
    let body = root.child("Body").or_else(|| root.find_deep("Body"))?;
    let first = body.children.first()?;
    Some((id, first))
}

#[derive(Debug, Clone, Default)]
pub struct Inform {
    pub oui: String,
    pub manufacturer: String,
    pub product_class: String,
    pub serial: String,
    pub events: Vec<String>,
    pub params: Vec<(String, String, String)>, // name, value, type
}
pub fn parse_inform(node: &Node) -> Option<Inform> {
    if node.name != "Inform" {
        return None;
    }
    let mut inf = Inform::default();
    if let Some(did) = node.child("DeviceId") {
        inf.oui = did
            .child("OUI")
            .map(|n| n.text_trim().into())
            .unwrap_or_default();
        inf.manufacturer = did
            .child("Manufacturer")
            .map(|n| n.text_trim().into())
            .unwrap_or_default();
        inf.product_class = did
            .child("ProductClass")
            .map(|n| n.text_trim().into())
            .unwrap_or_default();
        inf.serial = did
            .child("SerialNumber")
            .map(|n| n.text_trim().into())
            .unwrap_or_default();
    }
    if let Some(ev) = node.child("Event") {
        for e in ev.children_named("EventStruct") {
            if let Some(c) = e.child("EventCode") {
                inf.events.push(c.text_trim().into());
            }
        }
    }
    if let Some(list) = node.child("ParameterList") {
        inf.params = parse_param_list(list);
    }
    Some(inf)
}
pub fn parse_param_list(list: &Node) -> Vec<(String, String, String)> {
    list.children_named("ParameterValueStruct")
        .filter_map(|p| {
            let name = p.child("Name")?.text_trim().to_string();
            let val = p.child("Value")?;
            let ty = val.attr("type").unwrap_or("xsd:string").to_string();
            Some((name, val.text_trim().to_string(), ty))
        })
        .collect()
}
#[derive(Debug, Clone)]
pub struct Fault {
    pub code: String,
    pub message: String,
}
pub fn parse_fault(node: &Node) -> Option<Fault> {
    if node.name != "Fault" {
        return None;
    }
    // CWMP fault ada di detail/Fault/FaultCode; SOAP faultcode sebagai cadangan
    if let Some(detail) = node.find_deep("FaultCode") {
        let msg = node
            .find_deep("FaultString")
            .map(|n| n.text_trim().to_string())
            .unwrap_or_default();
        return Some(Fault {
            code: detail.text_trim().into(),
            message: msg,
        });
    }
    let code = node
        .child("faultcode")
        .map(|n| n.text_trim().into())
        .unwrap_or_else(|| "unknown".into());
    let msg = node
        .child("faultstring")
        .map(|n| n.text_trim().into())
        .unwrap_or_default();
    Some(Fault { code, message: msg })
}

#[cfg(test)]
mod tests {
    use super::*;
    const INFORM: &str = r#"<?xml version="1.0"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
<soap-env:Header><cwmp:ID>42</cwmp:ID></soap-env:Header>
<soap-env:Body><cwmp:Inform>
<DeviceId><Manufacturer>ZTE</Manufacturer><OUI>001122</OUI><ProductClass>F670L</ProductClass><SerialNumber>ZTE123</SerialNumber></DeviceId>
<Event><EventStruct><EventCode>2 PERIODIC</EventCode><CommandKey></CommandKey></EventStruct></Event>
<MaxEnvelopes>1</MaxEnvelopes><CurrentTime>2026-12-15T22:00:00</CurrentTime><RetryCount>0</RetryCount>
<ParameterList><ParameterValueStruct><Name>InternetGatewayDevice.ManagementServer.ConnectionRequestURL</Name><Value xsi:type="xsd:string" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">http://192.168.1.5:7547/</Value></ParameterValueStruct></ParameterList>
</cwmp:Inform></soap-env:Body></soap-env:Envelope>"#;
    #[test]
    fn parse_inform_ok() {
        let root = parse_xml(INFORM).unwrap();
        let (id, body) = soap_body(&root).unwrap();
        assert_eq!(id, "42");
        let inf = parse_inform(body).unwrap();
        assert_eq!(inf.manufacturer, "ZTE");
        assert_eq!(inf.serial, "ZTE123");
        assert_eq!(inf.events, vec!["2 PERIODIC"]);
        assert_eq!(inf.params[0].1, "http://192.168.1.5:7547/");
    }
    #[test]
    fn reject_doctype() {
        assert!(parse_xml("<!DOCTYPE x [<!ENTITY a \"b\">]><x/>").is_err());
    }
    #[test]
    fn build_and_reparse_rpc() {
        let xml = get_parameter_values("7", &["Device.DeviceInfo.UpTime".into()]);
        let root = parse_xml(&xml).unwrap();
        let (_, body) = soap_body(&root).unwrap();
        assert_eq!(body.name, "GetParameterValues");
        let xml = set_parameter_values("7", &[("A.B".into(), "x<&".into(), "xsd:string".into())]);
        assert!(xml.contains("x&lt;&amp;"));
        assert!(parse_xml(&xml).is_ok());
    }
    #[test]
    fn parse_cwmp_fault_9005() {
        let xml = envelope("1", "<soap-env:Fault><faultcode>Client</faultcode><faultstring>CWMP fault</faultstring><detail><cwmp:Fault><FaultCode>9005</FaultCode><FaultString>Invalid parameter name</FaultString></cwmp:Fault></detail></soap-env:Fault>");
        let root = parse_xml(&xml).unwrap();
        let (_, body) = soap_body(&root).unwrap();
        let f = parse_fault(body).unwrap();
        assert_eq!(f.code, "9005");
    }
}
