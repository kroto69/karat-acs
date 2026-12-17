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

/// Bangun header Authorization Digest dari challenge WWW-Authenticate.
pub fn digest_auth_header(
    challenge: &str,
    user: &str,
    pass: &str,
    method: &str,
    uri: &str,
) -> Option<String> {
    let get = |key: &str| -> Option<String> {
        for part in challenge.split(',') {
            let part = part.trim().trim_start_matches("Digest").trim();
            if let Some((k, v)) = part.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    return Some(v.trim().trim_matches('"').to_string());
                }
            }
        }
        None
    };
    let realm = get("realm").unwrap_or_default();
    let nonce = get("nonce")?;
    let qop = get("qop");
    let opaque = get("opaque");
    let ha1 = md5_hex(format!("{user}:{realm}:{pass}").as_bytes());
    let ha2 = md5_hex(format!("{method}:{uri}").as_bytes());
    let (response, extra) = if let Some(q) = &qop {
        let qv = q.split(',').next().unwrap_or("auth").trim();
        let cnonce = random_token(8);
        let nc = "00000001";
        (
            md5_hex(format!("{ha1}:{nonce}:{nc}:{cnonce}:{qv}:{ha2}").as_bytes()),
            format!(", qop={qv}, nc={nc}, cnonce=\"{cnonce}\""),
        )
    } else {
        (
            md5_hex(format!("{ha1}:{nonce}:{ha2}").as_bytes()),
            String::new(),
        )
    };
    let mut h = format!("Digest username=\"{user}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{uri}\", response=\"{response}\"{extra}");
    if let Some(op) = opaque {
        h += &format!(", opaque=\"{op}\"");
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
    fn digest_header_builds() {
        let h = digest_auth_header(
            "Digest realm=\"acs\", nonce=\"abc123\", qop=\"auth\"",
            "user",
            "pass",
            "GET",
            "/",
        )
        .unwrap();
        assert!(h.contains("username=\"user\"") && h.contains("response="));
    }
}
