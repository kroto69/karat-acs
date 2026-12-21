//! Primitif keamanan kecil: token sesi HMAC, bcrypt password, Basic/Digest auth,
//! dan MD5 khusus HTTP Digest Connection Request (bukan untuk password storage).

use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use sha2::{Digest, Sha256};

pub fn random_bytes(n: usize) -> Vec<u8> {
    use std::io::Read;
    let mut buf = vec![0u8; n];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(&mut buf).is_ok() {
            return buf;
        }
    }
    // fallback lemah (hanya bila /dev/urandom tidak ada)
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        ^ (std::process::id() as u128) << 64;
    let mut x = seed;
    for b in buf.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = (x & 0xff) as u8;
    }
    buf
}
pub fn random_token(nbytes: usize) -> String {
    URL_SAFE_NO_PAD.encode(random_bytes(nbytes))
}
pub fn random_password() -> String {
    const CH: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    random_bytes(16)
        .iter()
        .map(|b| CH[(*b as usize) % CH.len()] as char)
        .collect()
}
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
pub fn hmac_sha256_hex(key: &[u8], msg: &[u8]) -> String {
    let mut k = if key.len() > 64 {
        let mut h = Sha256::new();
        h.update(key);
        h.finalize().to_vec()
    } else {
        key.to_vec()
    };
    k.resize(64, 0);
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let mut h = Sha256::new();
    h.update(&ipad);
    h.update(msg);
    let inner = h.finalize();
    let mut h2 = Sha256::new();
    h2.update(&opad);
    h2.update(inner);
    h2.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
pub fn ct_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}
pub fn hash_password(pw: &str) -> Result<String, String> {
    bcrypt::hash(pw, 10).map_err(|e| e.to_string())
}
pub fn verify_password(pw: &str, hash: &str) -> bool {
    bcrypt::verify(pw, hash).unwrap_or(false)
}
/// Token sesi: base64url(payload_json) + "." + hmac_hex
pub fn sign_token(secret: &str, payload: &serde_json::Value) -> String {
    let body = URL_SAFE_NO_PAD.encode(payload.to_string());
    let sig = hmac_sha256_hex(secret.as_bytes(), body.as_bytes());
    format!("{body}.{sig}")
}
pub fn verify_token(secret: &str, token: &str) -> Option<serde_json::Value> {
    let (body, sig) = token.rsplit_once('.')?;
    let expect = hmac_sha256_hex(secret.as_bytes(), body.as_bytes());
    if !ct_eq(&expect, sig) {
        return None;
    }
    let raw = URL_SAFE_NO_PAD.decode(body).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    let exp = v.get("exp")?.as_i64()?;
    if exp < crate::db::now() {
        return None;
    }
    Some(v)
}
pub fn basic_auth_value(user: &str, pass: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{user}:{pass}")))
}
pub fn parse_basic_auth(header: &str) -> Option<(String, String)> {
    let b64 = header.strip_prefix("Basic ")?;
    let raw = STANDARD.decode(b64.trim()).ok()?;
    let s = String::from_utf8(raw).ok()?;
    let (u, p) = s.split_once(':')?;
    Some((u.to_string(), p.to_string()))
}

// ---- MD5 (untuk HTTP Digest Connection Request) ----
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut msg = data.to_vec();
    let bitlen = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) =
        (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    for chunk in msg.chunks(64) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(tmp.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    [a0, b0, c0, d0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Challenge Digest terparse (RFC 2617/7616).
#[derive(Debug, Default, Clone)]
pub struct DigestChallenge {
    pub realm: String,
    pub nonce: String,
    pub qop: Option<String>,
    pub opaque: Option<String>,
    pub algorithm: String,
    pub stale: bool,
}

/// Parse header WWW-Authenticate yang mungkin memuat beberapa skema
/// (mis. `Basic realm="x", Digest realm="y", nonce="...", qop="auth,auth-int"`).
/// Parser menghormati quoted-string: koma dan `=` di dalam tanda kutip bukan
/// pemisah — parser lama memecah per koma sehingga qop/realm/opaque rusak.
pub fn parse_digest_challenge(header: &str) -> Option<DigestChallenge> {
    // Temukan skema Digest di awal token (bukan di dalam quoted-string).
    let bytes = header.as_bytes();
    let mut i = 0;
    let mut in_q = false;
    let mut start = None;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_q => i += 1,
            b'"' => in_q = !in_q,
            _ if !in_q
                && (i == 0 || bytes[i - 1] == b',' || bytes[i - 1] == b' ')
                && header[i..].len() >= 6
                && header[i..i + 6].eq_ignore_ascii_case("digest")
                && header[i + 6..].starts_with(|c: char| c.is_whitespace()) =>
            {
                start = Some(i + 6);
                break;
            }
            _ => {}
        }
        i += 1;
    }
    let rest = &header[start?..];
    let mut ch = DigestChallenge {
        algorithm: "MD5".into(),
        ..Default::default()
    };
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i] == b',' || b[i].is_ascii_whitespace()) {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        // Nama atribut; berhenti bila ketemu skema lain (token tanpa '=').
        let ks = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-' || b[i] == b'_') {
            i += 1;
        }
        if ks == i {
            break;
        }
        let key = rest[ks..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'=' {
            break; // skema auth berikutnya, bukan atribut Digest lagi
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < b.len() && b[i] == b'"' {
            i += 1;
            let mut v = String::new();
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' && i + 1 < b.len() {
                    i += 1;
                }
                // Salin satu char UTF-8 utuh.
                let ch_len = rest[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                v.push_str(&rest[i..i + ch_len]);
                i += ch_len;
            }
            i += 1; // kutip penutup
            v
        } else {
            let vs = i;
            while i < b.len() && b[i] != b',' && !b[i].is_ascii_whitespace() {
                i += 1;
            }
            rest[vs..i].to_string()
        };
        match key.as_str() {
            "realm" => ch.realm = value,
            "nonce" => ch.nonce = value,
            "qop" => ch.qop = Some(value),
            "opaque" => ch.opaque = Some(value),
            "algorithm" => ch.algorithm = value,
            "stale" => ch.stale = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    if ch.nonce.is_empty() {
        None
    } else {
        Some(ch)
    }
}

fn quote_digest(v: &str) -> String {
    v.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Bangun header Authorization Digest dari challenge WWW-Authenticate.
/// Mendukung algorithm MD5, MD5-sess, SHA-256, SHA-256-sess dan qop
/// auth/auth-int (auth-int mengasumsikan body kosong: summon = GET tanpa
/// body). Algorithm lain -> None agar pemanggil bisa memberi diagnostik,
/// bukan diam-diam menjawab dengan MD5 yang pasti ditolak.
pub fn digest_auth_header(
    challenge: &str,
    user: &str,
    pass: &str,
    method: &str,
    uri: &str,
) -> Option<String> {
    let ch = parse_digest_challenge(challenge)?;
    digest_auth_header_cnonce(&ch, user, pass, method, uri, &random_token(8))
}

pub fn digest_auth_header_cnonce(
    ch: &DigestChallenge,
    user: &str,
    pass: &str,
    method: &str,
    uri: &str,
    cnonce: &str,
) -> Option<String> {
    let algo = ch.algorithm.to_ascii_uppercase();
    let (sess, hash): (bool, fn(&[u8]) -> String) = match algo.as_str() {
        "MD5" => (false, md5_hex),
        "MD5-SESS" => (true, md5_hex),
        "SHA-256" => (false, sha256_hex),
        "SHA-256-SESS" => (true, sha256_hex),
        _ => return None,
    };
    // qop bisa daftar "auth,auth-int": pilih auth bila ditawarkan.
    let qop = ch.qop.as_ref().and_then(|q| {
        let opts: Vec<&str> = q.split(',').map(|s| s.trim()).collect();
        if opts.iter().any(|o| o.eq_ignore_ascii_case("auth")) {
            Some("auth")
        } else if opts.iter().any(|o| o.eq_ignore_ascii_case("auth-int")) {
            Some("auth-int")
        } else {
            None
        }
    });
    let mut ha1 = hash(format!("{user}:{}:{pass}", ch.realm).as_bytes());
    if sess {
        ha1 = hash(format!("{ha1}:{}:{cnonce}", ch.nonce).as_bytes());
    }
    let ha2 = if qop == Some("auth-int") {
        hash(format!("{method}:{uri}:{}", hash(b"")).as_bytes())
    } else {
        hash(format!("{method}:{uri}").as_bytes())
    };
    let nc = "00000001";
    let (response, extra) = if let Some(qv) = qop {
        (
            hash(format!("{ha1}:{}:{nc}:{cnonce}:{qv}:{ha2}", ch.nonce).as_bytes()),
            format!(", qop={qv}, nc={nc}, cnonce=\"{}\"", quote_digest(cnonce)),
        )
    } else if sess {
        // Tanpa qop tapi -sess: cnonce tetap wajib dikirim (RFC 2617 §3.2.2).
        (
            hash(format!("{ha1}:{}:{ha2}", ch.nonce).as_bytes()),
            format!(", cnonce=\"{}\"", quote_digest(cnonce)),
        )
    } else {
        (
            hash(format!("{ha1}:{}:{ha2}", ch.nonce).as_bytes()),
            String::new(),
        )
    };
    let mut h = format!(
        "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{response}\"{extra}",
        quote_digest(user),
        quote_digest(&ch.realm),
        quote_digest(&ch.nonce),
        quote_digest(uri),
    );
    if !ch.algorithm.is_empty() {
        h += &format!(", algorithm={}", ch.algorithm);
    }
    if let Some(op) = &ch.opaque {
        h += &format!(", opaque=\"{}\"", quote_digest(op));
    }
    Some(h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn md5_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"The quick brown fox jumps over the lazy dog"),
            "9e107d9d372bb6826bd81d3542a419d6"
        );
    }
    #[test]
    fn token_roundtrip_and_tamper() {
        let p = serde_json::json!({"sub":"admin","exp": crate::db::now()+3600});
        let t = sign_token("secret", &p);
        assert_eq!(verify_token("secret", &t).unwrap()["sub"], "admin");
        assert!(verify_token("lain", &t).is_none());
        let mut bad = t.clone();
        bad.push('x');
        assert!(verify_token("secret", &bad).is_none());
    }
    #[test]
    fn password_hash_verify() {
        let h = hash_password("rahasia-123").unwrap();
        assert!(verify_password("rahasia-123", &h));
        assert!(!verify_password("salah", &h));
    }
    #[test]
    fn digest_rfc2617_vector() {
        // Contoh resmi RFC 2617 §3.5: response harus persis ini.
        let ch = parse_digest_challenge(
            "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", \
             nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", \
             opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"",
        )
        .unwrap();
        let h = digest_auth_header_cnonce(
            &ch,
            "Mufasa",
            "Circle Of Life",
            "GET",
            "/dir/index.html",
            "0a4f113b",
        )
        .unwrap();
        assert!(
            h.contains("response=\"6629fae49393a05397450978507c4ef1\""),
            "{h}"
        );
        assert!(h.contains("qop=auth,"), "{h}"); // auth dipilih, bukan auth-int
        assert!(
            h.contains("opaque=\"5ccc069c403ebaf9f0171e9517f40e41\""),
            "{h}"
        );
    }
    #[test]
    fn digest_parse_quoted_commas_and_schemes() {
        let ch = parse_digest_challenge(
            "Basic realm=\"x\", Digest realm=\"acs, home\", nonce=\"n1\", \
             qop=\"auth-int,auth\", algorithm=MD5-sess, stale=true",
        )
        .unwrap();
        assert_eq!(ch.realm, "acs, home");
        assert_eq!(ch.algorithm, "MD5-sess");
        assert!(ch.stale);
        // MD5-sess: HA1 di-hash ulang dengan nonce+cnonce.
        let h = digest_auth_header_cnonce(&ch, "u", "p", "GET", "/", "cn").unwrap();
        let ha1 = md5_hex(format!("{}:n1:cn", md5_hex(b"u:acs, home:p")).as_bytes());
        let ha2 = md5_hex(b"GET:/");
        let expect = md5_hex(format!("{ha1}:n1:00000001:cn:auth:{ha2}").as_bytes());
        assert!(h.contains(&format!("response=\"{expect}\"")), "{h}");
    }
    #[test]
    fn digest_auth_int_and_unknown_algorithm() {
        let ch =
            parse_digest_challenge("Digest realm=\"r\", nonce=\"n\", qop=\"auth-int\"").unwrap();
        let h = digest_auth_header_cnonce(&ch, "u", "p", "GET", "/?a=1", "cn").unwrap();
        let ha1 = md5_hex(b"u:r:p");
        let ha2 = md5_hex(format!("GET:/?a=1:{}", md5_hex(b"")).as_bytes());
        let expect = md5_hex(format!("{ha1}:n:00000001:cn:auth-int:{ha2}").as_bytes());
        assert!(h.contains(&format!("response=\"{expect}\"")), "{h}");
        let bad = parse_digest_challenge("Digest realm=\"r\", nonce=\"n\", algorithm=SHA-512-256")
            .unwrap();
        assert!(digest_auth_header_cnonce(&bad, "u", "p", "GET", "/", "cn").is_none());
    }
}
