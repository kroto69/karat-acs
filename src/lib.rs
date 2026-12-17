//! SatSet ACS: core ACS TR-069/CWMP satu binary.
//!
//! Titik masuk library ini hanya merakit state dan tiga listener:
//! CWMP untuk ONU, NBI kompatibel GenieACS, dan dashboard admin.
//! Logika domain tinggal di modul masing-masing; lihat `docs/ARCHITECTURE.md`
//! untuk peta file dan alur request.

pub mod admin;
pub mod config;
pub mod crypto;
pub mod cwmp;
pub mod db;
pub mod expr;
pub mod integrations;
pub mod limiter;
pub mod nbi;
pub mod registry;
pub mod soap;
pub mod state;
pub mod util;
pub mod wan;

pub use limiter::{DynamicLimiter, LimitPermit};
pub use state::{AppState, RegistrySnapshot, Session};

use config::Config;
use db::Db;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

pub fn init_state(cfg: Config) -> Result<Arc<AppState>, String> {
    let db = Arc::new(Db::open(&cfg.server.db_path)?);
    std::fs::create_dir_all(&cfg.server.firmware_dir).ok();
    // Seed profil bawaan (vendor yang sudah ada tidak ditimpa)
    match registry::seed_profiles(&db, &cfg.server.profiles_dir, false) {
        Ok(r) => {
            for line in r {
                eprintln!("[satset-acs] profil: {line}");
            }
        }
        Err(e) => eprintln!("[satset-acs] PERINGATAN seed profil: {e}"),
    }
    // Admin pertama: TIDAK ada password default publik
    {
        let c = db.lock();
        let count: i64 = c
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap_or(0);
        if count == 0 {
            let (pw, generated) = if cfg.auth.admin_password.is_empty() {
                (crypto::random_password(), true)
            } else {
                (cfg.auth.admin_password.clone(), false)
            };
            let hash = crypto::hash_password(&pw)?;
            c.execute(
                "INSERT INTO users(username,pass_hash,role,created_at) VALUES(?1,?2,'admin',?3)",
                rusqlite::params![cfg.auth.admin_username, hash, db::now()],
            )
            .map_err(|e| e.to_string())?;
            if generated {
                eprintln!(
                    "[satset-acs] ============================================================"
                );
                eprintln!(
                    "[satset-acs] Admin pertama dibuat. Username: {}",
                    cfg.auth.admin_username
                );
                eprintln!("[satset-acs] Password acak (dicetak SEKALI ini saja): {pw}");
                eprintln!("[satset-acs] Simpan sekarang, lalu ganti dari dashboard bila perlu.");
                eprintln!(
                    "[satset-acs] ============================================================"
                );
            } else {
                eprintln!(
                    "[satset-acs] Admin pertama dibuat dari config/env: {}",
                    cfg.auth.admin_username
                );
            }
        }
    }
    let secret = if !cfg.auth.session_secret.is_empty() {
        cfg.auth.session_secret.clone()
    } else if let Some(s) = db.setting("session_secret") {
        s
    } else {
        let s = crypto::random_token(32);
        db.set_setting("session_secret", &s);
        s
    };
    if cfg.auth.nbi_api_key.is_empty()
        && cfg.server.bind != "127.0.0.1"
        && cfg.server.bind != "localhost"
    {
        eprintln!("[satset-acs] PERINGATAN KERAS: NBI :{} tanpa API key dan bind {} — siapa pun yang bisa menjangkau port ini bisa mengendalikan ONU. Isi auth.nbi_api_key atau batasi firewall.",
            cfg.server.nbi_port, cfg.server.bind);
    }
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(AppState {
        cfg,
        db,
        http,
        sessions: Mutex::new(HashMap::new()),
        inflight_ip: Mutex::new(HashMap::new()),
        login_fails: Mutex::new(HashMap::new()),
        secret,
        cwmp_limiter: DynamicLimiter::new(),
        summon_limiter: DynamicLimiter::new(),
        registry_cache: Mutex::new(None),
        settings_cache: Mutex::new(None),
    }))
}

pub struct Running {
    pub cwmp_addr: SocketAddr,
    pub nbi_addr: SocketAddr,
    pub admin_addr: SocketAddr,
    pub state: Arc<AppState>,
    handles: Vec<tokio::task::JoinHandle<()>>,
}
impl Running {
    pub fn shutdown(self) {
        for h in self.handles {
            h.abort();
        }
    }
}

pub async fn start(cfg: Config) -> Result<Running, String> {
    let state = init_state(cfg)?;
    let bind = state.cfg.server.bind.clone();
    let mk = |port: u16| format!("{bind}:{port}");
    let cwmp_listener = tokio::net::TcpListener::bind(mk(state.cfg.server.cwmp_port))
        .await
        .map_err(|e| format!("bind CWMP {}: {e}", mk(state.cfg.server.cwmp_port)))?;
    let nbi_listener = tokio::net::TcpListener::bind(mk(state.cfg.server.nbi_port))
        .await
        .map_err(|e| format!("bind NBI {}: {e}", mk(state.cfg.server.nbi_port)))?;
    let admin_listener = tokio::net::TcpListener::bind(mk(state.cfg.server.admin_port))
        .await
        .map_err(|e| format!("bind admin {}: {e}", mk(state.cfg.server.admin_port)))?;
    let cwmp_addr = cwmp_listener
        .local_addr()
        .map_err(|e| format!("alamat listener CWMP: {e}"))?;
    let nbi_addr = nbi_listener
        .local_addr()
        .map_err(|e| format!("alamat listener NBI: {e}"))?;
    let admin_addr = admin_listener
        .local_addr()
        .map_err(|e| format!("alamat listener admin: {e}"))?;
    eprintln!("[satset-acs] CWMP  http://{cwmp_addr}/  (ACS URL untuk ONU)");
    eprintln!("[satset-acs] NBI   http://{nbi_addr}/devices");
    eprintln!("[satset-acs] Admin http://{admin_addr}/");
    let mut handles = Vec::new();
    {
        let app = cwmp::router(state.clone());
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(
                cwmp_listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        }));
    }
    {
        let app = nbi::router(state.clone());
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(
                nbi_listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        }));
    }
    {
        let app = admin::router(state.clone());
        handles.push(tokio::spawn(async move {
            let _ = axum::serve(
                admin_listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        }));
    }
    // Pemantau offline + pruning berkala
    {
        let st = state.clone();
        handles.push(tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
            loop {
                tick.tick().await;
                integrations::check_offline(&st).await;
                st.db.prune(
                    st.setting_i64("task_retention_per_device", 500) as u32,
                    st.setting_i64("fault_retention", 1000) as u32,
                );
            }
        }));
    }
    Ok(Running {
        cwmp_addr,
        nbi_addr,
        admin_addr,
        state,
        handles,
    })
}
