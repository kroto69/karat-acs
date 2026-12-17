# Indeks Dokumentasi SatSet ACS

Peta semua dokumen SatSet ACS: untuk siapa, dan urutan bacanya.

## Untuk operator / teknisi lapangan

1. [../README.md](../README.md) — gambaran produk, cara jalan 5 menit, port, batas jujur.
2. [CUSTOMIZE.md](CUSTOMIZE.md) — tambah vendor/parameter, wizard Create WAN,
   virtual parameter + Mode Panduan, bulk, custom action; semua tanpa bongkar kode.
3. [PROFILES.md](PROFILES.md) — 26 profil vendor bawaan dan cara reload profil.
4. [CONFIG.md](CONFIG.md) — `config.toml`, env `ACS_*`, CLI.
5. [DEPLOY.md](DEPLOY.md) — Docker Compose (paling mudah) atau binary + systemd.
6. [SECURITY.md](SECURITY.md) — checklist sebelum expose ke publik. **Wajib**
   dibaca sebelum dashboard/NBI dibuka ke internet.
7. [CAPACITY.md](CAPACITY.md) — skala 2.000 ONU, tier refresh, angka load test.

## Untuk pengembang

1. [DESIGN.md](DESIGN.md) — keputusan desain yang dikunci vs pilihan implementasi.
2. [ARCHITECTURE.md](ARCHITECTURE.md) — peta modul, alur data, cara menambah fitur.
3. [PATH-REFERENCES.md](PATH-REFERENCES.md) — sumber path vendor + kelas bukti A/B/C,
   termasuk bagian WAN write. Baca sebelum mengubah profil.
4. [ROADMAP.md](ROADMAP.md) — status, prioritas berikutnya, yang sengaja tidak dibangun.
5. [GAP-ANALYSIS.md](GAP-ANALYSIS.md) — perbandingan dengan Rust-ACS Fajriyandi
   dan TR069-RUST AliJayaNet.
6. [../CONTRIBUTING.md](../CONTRIBUTING.md) — setup dev, konvensi, checklist PR.
7. [../CHANGELOG.md](../CHANGELOG.md) — perubahan penting per versi.

## Status bukti (2026-12-17)

Versi `0.1.0`, publik di kroto69/karat-acs sejak 2026-12-17.
Teruji simulator + load test (1.500 F670L + 200 Huawei),
**belum terverifikasi ONU live**. Angka terakhir: tes 32/32
(20 unit + 12 integrasi), profil 26/26, binary release
7.249.816 byte (6,91 MiB) x86_64.
