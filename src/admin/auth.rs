//! Autentikasi dashboard, header keamanan/CORS, dan helper respons API admin.
use crate::db::now;
use crate::util;
use crate::{crypto, AppState};
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;

pub(super) async fn security_mw(
    State(st): State<Arc<AppState>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let is_options = req.method() == axum::http::Method::OPTIONS;
    let mut resp = if is_options {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let h = resp.headers_mut();
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    // CSP ketat; pengecualian hanya untuk peta ODP: Leaflet (unpkg) dimuat
    // lazy saat menu Peta ODP dibuka, tile gambar langsung dari Esri
    // (jalan + satelit) ke browser. Tidak ada data device yang dikirim ke pihak ketiga:
    // request tile hanya berisi koordinat area+zoom yang sedang dilihat.
    h.insert("content-security-policy", HeaderValue::from_static(
        "default-src 'self'; script-src 'self' 'unsafe-inline' https://unpkg.com; style-src 'self' 'unsafe-inline' https://unpkg.com; img-src 'self' data: https://server.arcgisonline.com https://unpkg.com; connect-src 'self' https://nominatim.openstreetmap.org"));
    if let Some(o) = origin {
        if st.cfg.server.cors_origins.contains(&o) {
            if let Ok(v) = HeaderValue::from_str(&o) {
                h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
                h.insert(
                    header::ACCESS_CONTROL_ALLOW_HEADERS,
                    HeaderValue::from_static("authorization,content-type"),
                );
                h.insert(
                    header::ACCESS_CONTROL_ALLOW_METHODS,
                    HeaderValue::from_static("GET,POST,PUT,DELETE,OPTIONS"),
                );
            }
        }
    }
    resp
}

pub(super) fn auth_user(st: &AppState, headers: &HeaderMap) -> Option<String> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .or_else(|| {
            headers
                .get(header::COOKIE)
                .and_then(|v| v.to_str().ok())
                .and_then(|c| {
                    c.split(';')
                        .find_map(|p| p.trim().strip_prefix("ACSADMIN="))
                })
        })?;
    let payload = crypto::verify_token(&st.secret, token)?;
    payload["sub"].as_str().map(|s| s.to_string())
}
pub(super) fn guard(st: &AppState, headers: &HeaderMap) -> Result<String, Response> {
    auth_user(st, headers).ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"login dulu"})),
        )
            .into_response()
    })
}
pub(super) fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({"error": msg.into()}))).into_response()
}

pub(super) async fn login(
    State(st): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(body): Json<Value>,
) -> Response {
    let username = body["username"].as_str().unwrap_or("").to_string();
    let password = body["password"].as_str().unwrap_or("").to_string();
    let key = format!("{}:{}", addr.ip(), username);
    {
        let mut fails = util::lock(&st.login_fails);
        let list = fails.entry(key.clone()).or_default();
        list.retain(|t| now() - t < 300);
        if list.len() >= 5 {
            return err(
                StatusCode::TOO_MANY_REQUESTS,
                "terlalu banyak login gagal, coba lagi 5 menit",
            );
        }
    }
    let hash: Option<String> = {
        let c = st.db.lock();
        c.query_row(
            "SELECT pass_hash FROM users WHERE username=?1",
            params![username],
            |r| r.get(0),
        )
        .ok()
    };
    let ok = hash
        .as_deref()
        .map(|h| crypto::verify_password(&password, h))
        .unwrap_or(false);
    if !ok {
        util::lock(&st.login_fails)
            .entry(key)
            .or_default()
            .push(now());
        st.db
            .audit(&username, "login_gagal", &addr.ip().to_string());
        return err(StatusCode::UNAUTHORIZED, "username/password salah");
    }
    util::lock(&st.login_fails).remove(&key);
    let exp = now() + (st.cfg.auth.session_ttl_hours as i64) * 3600;
    let token = crypto::sign_token(
        &st.secret,
        &json!({"sub": username, "role": "admin", "exp": exp}),
    );
    st.db.audit(&username, "login", &addr.ip().to_string());
    let mut resp = Json(json!({"token": token, "username": username,
        "app_name": st.setting_str("app_name"), "accent_color": st.setting_str("accent_color")}))
    .into_response();
    // Token sesi base64url + hex, jadi selalu valid sebagai nilai cookie.
    if let Ok(value) = format!(
        "ACSADMIN={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
        st.cfg.auth.session_ttl_hours * 3600
    )
    .parse()
    {
        resp.headers_mut().insert(header::SET_COOKIE, value);
    }
    resp
}
pub(super) async fn me(State(st): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    match guard(&st, &headers) {
        Ok(user) => Json(json!({"username": user, "settings": st.settings()})).into_response(),
        Err(r) => r,
    }
}
