//! Binary CLI SatSet ACS: menjalankan server dan perintah operasional kecil
//! (`--init-config`, `--check-profiles`, `--backup`, `--hash-password`).

use satset_acs::config::Config;
use satset_acs::registry;
use std::path::PathBuf;

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn usage() {
    println!(
        "Satset ACS {} — ACS TR-069 core, all vendor, kustomisasi tanpa bongkar kode",
        env!("CARGO_PKG_VERSION")
    );
    println!();
    println!("Pakai:");
    println!("  satset-acs [--config config.toml]     jalankan server (CWMP :7547, NBI :7557, admin :5000)");
    println!("  satset-acs --init-config [file]       tulis config.example.toml ke file (default config.toml)");
    println!("  satset-acs --check-config [file]      validasi config lalu keluar");
    println!("  satset-acs --check-profiles [dir]     validasi profiles/*.toml lalu keluar");
    println!("  satset-acs --backup <file>            backup database SQLite ke file");
    println!("  satset-acs --hash-password <pass>     cetak hash bcrypt");
    println!("  satset-acs --version");
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_path = PathBuf::from("config.toml");
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--version" | "-V" => {
                println!("satset-acs {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => {
                usage();
                return;
            }
            "--config" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    config_path = PathBuf::from(p);
                }
            }
            "--init-config" => {
                let dest = args
                    .get(i + 1)
                    .cloned()
                    .unwrap_or_else(|| "config.toml".into());
                if std::path::Path::new(&dest).exists() {
                    eprintln!("{dest} sudah ada, tidak ditimpa.");
                    std::process::exit(1);
                }
                if let Err(error) = std::fs::write(&dest, Config::example_toml()) {
                    fail(format!("tulis config {dest}: {error}"));
                }
                println!(
                    "Config ditulis ke {dest}. Edit seperlunya, lalu: satset-acs --config {dest}"
                );
                return;
            }
            "--check-config" => {
                let p = args
                    .get(i + 1)
                    .map(PathBuf::from)
                    .unwrap_or(config_path.clone());
                match Config::load(Some(&p)) {
                    Ok(c) => {
                        println!(
                            "Config {} OK: CWMP :{}, NBI :{}, admin :{}, db {}",
                            p.display(),
                            c.server.cwmp_port,
                            c.server.nbi_port,
                            c.server.admin_port,
                            c.server.db_path
                        );
                        return;
                    }
                    Err(e) => {
                        eprintln!("Config TIDAK valid: {e}");
                        std::process::exit(1);
                    }
                }
            }
            "--check-profiles" => {
                let dir = args
                    .get(i + 1)
                    .cloned()
                    .unwrap_or_else(|| "profiles".into());
                let tmp =
                    std::env::temp_dir().join(format!("satset-check-{}.db", std::process::id()));
                let Some(tmp_path) = tmp.to_str() else {
                    fail("path database sementara tidak valid");
                };
                let db = match satset_acs::db::Db::open(tmp_path) {
                    Ok(db) => db,
                    Err(error) => fail(format!("buka database sementara: {error}")),
                };
                let mut bad = 0;
                match registry::seed_profiles(&db, &dir, true) {
                    Ok(report) => {
                        for line in &report {
                            println!("{line}");
                            if line.contains("GAGAL") {
                                bad += 1;
                            }
                        }
                        let vendors = registry::list_vendors(&db);
                        for v in &vendors {
                            let eff = registry::effective_parameters(&db, &v.id);
                            println!(
                                "vendor {:16} extends={:16} parameter efektif={}",
                                v.id,
                                v.extends,
                                eff.len()
                            );
                        }
                        let _ = std::fs::remove_file(&tmp);
                        if bad > 0 {
                            eprintln!("{bad} profil gagal");
                            std::process::exit(1);
                        }
                        println!("Semua profil OK ({} vendor).", vendors.len());
                        return;
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
            }
            "--backup" => {
                let dest = match args.get(i + 1) {
                    Some(d) => d.clone(),
                    None => {
                        eprintln!("--backup butuh nama file tujuan");
                        std::process::exit(1);
                    }
                };
                let cfg = Config::load(Some(&config_path)).unwrap_or_default();
                let db = match satset_acs::db::Db::open(&cfg.server.db_path) {
                    Ok(db) => db,
                    Err(error) => fail(format!("buka database {}: {error}", cfg.server.db_path)),
                };
                let c = db.lock();
                match c.execute("VACUUM INTO ?1", rusqlite::params![dest]) {
                    Ok(_) => {
                        println!("Backup {} -> {dest} selesai.", cfg.server.db_path);
                        return;
                    }
                    Err(e) => {
                        eprintln!("backup gagal: {e}");
                        std::process::exit(1);
                    }
                }
            }
            "--hash-password" => {
                let pw = match args.get(i + 1) {
                    Some(p) => p.clone(),
                    None => {
                        eprintln!("--hash-password butuh password");
                        std::process::exit(1);
                    }
                };
                match satset_acs::crypto::hash_password(&pw) {
                    Ok(hash) => println!("{hash}"),
                    Err(error) => fail(format!("hash password: {error}")),
                }
                return;
            }
            other => {
                eprintln!("argumen tidak dikenal: {other}");
                usage();
                std::process::exit(1);
            }
        }
        i += 1;
    }

    let cfg = match Config::load(Some(&config_path)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[satset-acs] {e}");
            std::process::exit(1);
        }
    };
    let running = match satset_acs::start(cfg).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[satset-acs] gagal start: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "[satset-acs] jalan. Dashboard: http://{}:{} — Ctrl+C untuk berhenti.",
        running.state.cfg.server.bind,
        running.admin_addr.port()
    );
    tokio::signal::ctrl_c().await.ok();
    println!("[satset-acs] berhenti (graceful).");
    running.shutdown();
}
