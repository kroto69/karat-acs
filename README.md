# Karat ACS

> Nama tampilan proyek: **Karat ACS** (repo publik
> [kroto69/karat-acs](https://github.com/kroto69/karat-acs) sejak 2026-12-17).
> Nama paket/binary internal tetap `satset-acs` untuk sekarang.

ACS TR-069/CWMP **core + peta ODP, all vendor, kustomisasi tanpa bongkar kode** — satu binary Rust,
SQLite WAL satu file, tanpa Node/MongoDB. Pengganti GenieACS yang satset untuk ISP & RT/RW Net.

Implementasi orisinal (clean-room dari spesifikasi TR-069/CWMP), terinspirasi daftar fitur dua proyek
`Yandi/Rust-ACS` dan `alijayanet/TR069-RUST` — **bukan** copy source keduanya (lisensi Rust-ACS tidak
dinyatakan, lisensi AliJayaNet belum terverifikasi). Kode di sini lisensi MIT.

Keputusan scope juragan: **core ACS + peta ODP** (peta ODP ditambah 2026-12-16 atas
permintaan pemilik proyek). Billing, portal pelanggan, Telegram, WhatsApp, AI CS tetap
di luar scope — integrasi masa depan lewat webhook generik + NBI.

## Yang bisa

- **CWMP :7547** — Inform, Get/SetParameterValues, Add/DeleteObject, Reboot, FactoryReset,
  Download firmware, GetParameterNames hanya bila discovery dinyalakan (default OFF).
- **Auto-refresh satset** — saat Inform, whitelist parameter vendor ditarik **1 batch per sesi**
  (chunk 40). Anti-fault 9005: batch fault dibelah, path buruk di-blacklist per device,
  path alternatif dicoba berurutan dan yang jalan diingat. Batch berikutnya bersih.
- **All vendor, data-driven** — registry vendor + parameter di database, di-seed dari **26 profil**
  `profiles/*.toml` (generic TR-098/TR-181, ZTE, Huawei, FiberHome, Nokia, CIOT/GM220, CData, VSOL,
  TP-Link, Tenda, Hioso, MikroTik RouterOS, Zyxel, Realtek XPON, HSGQ, Netlink, BDCOM, Raisecom,
  Global, Skyworth, Calix, SmartRG/Adtran legacy, DZS/Zhone, Comtrend, Teltonika).
  Tambah/edit/hapus/clone vendor, tambah/hapus parameter, override & tombstone
  parameter warisan, import/export TOML/JSON, test-path ke device — semua dari dashboard, langsung
  berlaku tanpa restart. Lihat [docs/CUSTOMIZE.md](docs/CUSTOMIZE.md).
- **NBI :7557 kompatibel GenieACS** — `/devices` (query Mongo-style + projection),
  task termasuk **download**, presets/provisions/virtual_parameters/files/tags/faults/tasks.
- **Summon** Connection Request No-Auth / Basic / Digest MD5.
- **Dashboard :5000** — login wajib, **tidak ada password default publik** (first-run generate acak,
  dicetak sekali ke log), rate-limit login, audit log, detail device per grup dengan edit inline
  (SSID/password WiFi, WAN user/pass, …), bulk provisioning tanpa script, custom action template,
  settings/branding tanpa restart.
- **Tampilan** — elegant modern minimalist: latar terang glacier-tinted, sidebar/hero navy `#0C1B48`,
  aksen Glacier Blue `#62A7EA`, CTA Lemon `#F2EA1E` (hemat, teks navy), kartu sangat
  membulat, tile statistik keluarga biru, chip kategori vendor, hero ringkasan jaringan, bottom navigation
  navy melayang di mobile + drawer, dark mode navy dalam. Navigasi hash URL (refresh/back tidak
  membuang user), breadcrumb, modal konfirmasi, empty state beraksi, validasi form inline,
  pintasan keyboard (`/` cari, `g` lalu `d/p/o/a/s`).
- **Wizard Create WAN + daftar multi-WAN** di tab WAN detail device: probe instance
  (whitelist, atau discovery subtree bila diaktifkan), buat PPPoE/IPoE DHCP/IPoE
  Static/Bridge dengan VLAN, service list, binding LAN/WiFi, NAT; eksekusi
  berurutan AddObject → Set (Enable terakhir) → verifikasi baca balik, gagal di
  tengah bisa rollback, WAN pembawa TR069 dilindungi. Prioritas ZTE F670L;
  kelas bukti per langkah di [docs/PATH-REFERENCES.md](docs/PATH-REFERENCES.md).
- **Peta ODP** — titik ODP di peta (tile Esri jalan/satelit, tanpa
  API key; Leaflet dimuat hanya saat menu dibuka), warna status per ODP
  (online/offline/RX kritis/kosong), kartu port splitter 1:8/1:16/1:32 dengan
  penghuni tiap port, assign/lepas device dari kartu ODP maupun detail device,
  tambah ODP klik peta/seret penanda/tempel koordinat Google Maps, impor/ekspor
  CSV spreadsheet lapangan, kolom OLT + PON port per ODP (diisi operator —
  TR-069 tidak memberi tahu OLT asal; pelanggan mewarisinya), assign massal
  ratusan pelanggan (CSV penugasan dengan pratinjau + laporan per baris,
  centang banyak, isi port kosong), pencarian ODP/pelanggan lokal +
  saran nama tempat Nominatim. Tile diambil browser langsung dari penyedia —
  server hanya mengirim JSON ODP, tidak ada data pelanggan ke pihak ketiga.
  Browser offline: daftar + kartu tetap jalan.
- **Virtual parameter ekspresi aman + Mode Panduan** tanpa nulis rumus
  (empat resep: status bertingkat, gabung teks, hitung, nilai cadangan).
- **Import GenieACS** 1-klik dari NBI lama. **Webhook** generik (inform/online/offline/fault/rx_kritis).
- **Simulator CPE** buat tes tanpa ONU asli.

## Jalan 5 menit

```fish
# di folder proyek ini
cargo build --release
./target/release/satset-acs --init-config config.toml
./target/release/satset-acs --config config.toml
# buka http://127.0.0.1:5000 — password admin pertama tercetak di log terminal
```

Arahkan ONU ke ACS URL `http://<IP-SERVER>:7547/`. Tes tanpa ONU:

```fish
cargo run --example sim_cpe -- --acs http://127.0.0.1:7547/ --vendor zte --listen 7548
# vendor lain: huawei | gm220 | custom ; --count 10 untuk 10 device
```

Install permanen Debian/Ubuntu/Armbian: `./install.sh` (build dari source + systemd).
Binary aarch64 **tidak** disediakan jadi — build di mesin target (STB Armbian bisa, beberapa menit).

### Docker (paling mudah)

```bash
git clone https://github.com/kroto69/karat-acs.git
cd karat-acs
cp .env.example .env && chmod 600 .env   # isi password dashboard + CPE
docker compose up -d --build
# dashboard http://<IP-SERVER>:5000 — ACS URL ONU http://<IP-SERVER>:7547/
```

Image multi-stage (build Rust → Debian slim, user non-root, healthcheck
`/healthz`), data di volume `karat-data`/`karat-firmware`, batas resource
256 MB/1 CPU sebagai pagar pengaman. Detail, alternatif `config.toml`,
update, dan backup: [docs/DEPLOY.md](docs/DEPLOY.md).

## Port

| Port | Layanan |
|---|---|
| 7547 | CWMP — ACS URL untuk ONU |
| 7557 | NBI kompatibel GenieACS |
| 5000 | Dashboard admin |

Semua bisa diganti di `config.toml` / env `ACS_*`. Lihat [docs/CONFIG.md](docs/CONFIG.md).

## CLI

```
satset-acs [--config config.toml]
satset-acs --init-config [file]
satset-acs --check-config [file]
satset-acs --check-profiles [dir]
satset-acs --backup <file>
satset-acs --hash-password <pass>
```

## Batas jujur

- **Belum terverifikasi lawan ONU live.** Path vendor dari referensi GitHub/docs yang sudah
  ditest pihak lain dengan kelas bukti A/B/C per path ([docs/PATH-REFERENCES.md](docs/PATH-REFERENCES.md));
  GM220/Global/F609 mapping publiknya nol. Verifikasi per model
  pakai Test Path / tree dump — urutan saran: F670L → F660 → F609 → HG824H → GM220 → CData.
- Preset/provision/virtual-parameter **deklaratif JSON** (VP mendukung ekspresi aman `rx_power < -27 ? "kritis" : "baik"`, parser sendiri tanpa eval), bukan engine script JS seperti GenieACS
  (sengaja, demi keamanan).
- Tidak ada suite ISP lain (billing/portal/chat) — keputusan scope, bukan kekurangan yang disembunyikan. Peta ODP butuh internet di browser untuk tile; tanpa internet daftar/kartu ODP tetap berfungsi.
- TLS tidak terminasi di binary ini; taruh reverse proxy (Caddy/Nginx) di depan dashboard/NBI bila
  diekspos ke publik. Baca [docs/SECURITY.md](docs/SECURITY.md) sebelum expose.

## Skala 2.000 ONU

Refresh bertingkat: Periodic Inform hanya tier **core** (F670L 7 path),
standard (39 path) saat boot/manual/6 jam sekali, detail (165 path, termasuk parameter WAN write, WiFi 5 SSID, hosts 16 klien) hanya
Refresh Lengkap. Default periodic 300 detik. Semua tuning skala dari menu
Pengaturan (preset Kecil/Menengah/Besar + kalkulator beban) tanpa restart.
Angka load test 1.500 F670L + 200 Huawei dan rekomendasi spek:
[docs/CAPACITY.md](docs/CAPACITY.md).


## Untuk pengembang

Peta semua dokumen: [docs/README.md](docs/README.md). Keputusan desain:
[docs/DESIGN.md](docs/DESIGN.md), arah proyek: [docs/ROADMAP.md](docs/ROADMAP.md).
Mulai dari [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) untuk peta modul,
alur ONU → CWMP → registry tier → SQLite → dashboard/NBI, dan langkah
menambah vendor/parameter/RPC/endpoint/halaman. Setup dev, konvensi kode,
syarat sitasi profil vendor, dan checklist PR ada di
[CONTRIBUTING.md](CONTRIBUTING.md). Perubahan penting dicatat di
[CHANGELOG.md](CHANGELOG.md).

Struktur repo ringkas:

```text
src/          kode Rust (cwmp, admin, nbi, registry, wan, expr, db, state, soap)
web/          dashboard satu file yang di-embed ke binary
profiles/     26 profil vendor bawaan (seed registry)
examples/     simulator CPE
demo/         demo screenshot + load test simulator
tests/        tes integrasi
docs/         indeks, desain, roadmap, arsitektur, konfigurasi, kustomisasi, profil, kapasitas, keamanan
deploy/       contoh systemd unit
```
