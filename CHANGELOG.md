# Changelog

Semua perubahan penting Karat ACS (paket internal `satset-acs`)
dicatat di file ini.

Format mengikuti semangat Keep a Changelog. Versi proyek saat ini
adalah `0.1.0`, publik di kroto69/karat-acs sejak 2026-12-17
(belum ada rilis binary/tag versi).

## [Unreleased]

### Diperbaiki

- Summon ConnectionRequest: kredensial per-device kosong kini fallback ke
  `acs.connection_request_username/password` global, dan keduanya bisa
  diisi lewat env Docker (`ACS_CONNECTION_REQUEST_USERNAME/PASSWORD`,
  `ACS_SYNC_CONNECTION_REQUEST`, `ACS_SUMMON_AUTH`). Ditemukan live
  2026-12-17: device asli Inform, summon gagal 401 karena kredensial
  kosong dan tidak ada jalur env.

- Dockerfile: binary hasil build bisa berupa stub dummy `main(){}`
  dari layer cache dependensi (COPY mempertahankan mtime lama, cargo
  menganggap crate fresh) sehingga container langsung exit 0 dengan
  log kosong dan restart loop. Sekarang `touch src/main.rs
  src/lib.rs` + fingerprint crate dibuang sebelum build asli.
  Sekalian `ARG CARGO_BUILD_JOBS` opsional (lewat compose dari
  `.env`/shell) untuk membatasi paralelisme rustc di VM RAM kecil
  supaya build tidak kena OOM.

### Diubah

- Palet tampilan diganti ke Glacier Blue `#62A7EA` + Navy `#0C1B48`
  + Lemon `#F2EA1E` (keputusan pemilik proyek 2026-12-17,
  menggantikan ivory/coral): sidebar/hero/bottom-nav navy, aksen
  aktif/chart glacier, CTA utama lemon teks navy, dark mode navy
  dalam. Default `accent_color` jadi `#62A7EA`; config lama yang
  sudah mengatur warna sendiri tetap dihormati.

### Ditambah

- Dukungan Docker: `Dockerfile` multi-stage (build Rust, runtime
  Debian slim non-root, healthcheck `/healthz`, volume data/firmware),
  `compose.yaml` + `.env.example` (secret lewat `.env`, batas resource
  256 MB/1 CPU), `.dockerignore`, dan panduan [docs/DEPLOY.md](docs/DEPLOY.md).
- Assign massal pelanggan ke ODP: impor CSV penugasan (kunci
  serial/username PPPoE/MAC, port boleh kosong, pratinjau + laporan
  per baris, bentrok dilewati tidak ditimpa, maks 2.000 baris, satu
  transaksi dengan validasi ulang saat eksekusi), ekspor daftar belum
  terpasang + template CSV, centang banyak di kartu ODP (port
  otomatis berurutan, urutan bisa digeser) dan di daftar perangkat,
  tombol isi port kosong. Kolom OLT + PON port per ODP (diisi
  operator; TR-069 tidak memberi tahu OLT asal) yang diwarisi device,
  tampil di kartu/detail/daftar + filter dan ringkasan per OLT,
  didukung CSV ODP dan CSV penugasan. Pencarian peta lokal
  (ODP/pelanggan, panah+Enter) + saran nama tempat Nominatim
  ter-debounce.
- Peta ODP: menu Peta ODP dengan titik berwarna status
  (online/offline/RX kritis/kosong), kartu port splitter, assign/lepas
  device dari kartu ODP dan detail device (satu port satu device,
  bentrok ditolak menyebut penghuninya), tambah ODP klik peta/seret
  penanda/tempel koordinat Google Maps, pencarian/filter/urut,
  impor/ekspor CSV dengan laporan baris gagal. Tile Esri jalan +
  layer satelit Esri tanpa API key, Leaflet dimuat lazy hanya saat
  menu dibuka, marker canvas untuk ratusan ODP; browser offline
  daftar/kartu tetap jalan. Perluasan scope dari core-only atas
  keputusan pemilik proyek 2026-12-16; billing/portal/Telegram/WA/AI
  tetap tidak dibangun.
- Wizard Create WAN + daftar multi-WAN di tab WAN detail device
  (prioritas ZTE F670L): probe instance whitelist/discovery subtree,
  buat PPPoE/IPoE DHCP/IPoE Static/Bridge, edit, hapus, operasi
  berurutan AddObject → Set batch Enable terakhir → verifikasi baca
  balik, status per langkah, rollback WAN setengah jadi, perlindungan
  WAN pembawa TR069, audit log. Parameter WAN write masuk registry
  tier detail (core F670L tetap 7 path, standard tetap 36, detail
  naik 65 → 82 path). Simulator CPE stateful WAN + skenario fault.
- Dokumentasi: `docs/README.md` (indeks), `docs/ROADMAP.md`,
  `docs/DESIGN.md`; angka tier/tes/binary disegarkan.
- Mode Panduan virtual parameter di dashboard: empat resep tanpa nulis
  rumus (status bertingkat, gabung teks, hitung dua parameter, nilai
  cadangan) dengan dropdown parameter dari registry, pratinjau rumus yang
  terbentuk, validasi inline, dan pindah mode Panduan↔Rumus tanpa
  kehilangan isian. Ekspresi lama yang cocok pola resep terbuka terisi di
  Mode Panduan; yang tidak cocok tetap di Mode Rumus.
- Virtual parameter ekspresi aman: `{"name": "...", "expression": "..."}`
  dihitung dari key parameter registry (mis. `rx_power`, `wifi_ssid`) dengan
  parser sendiri (`src/expr.rs`, tanpa eval/script bebas), fungsi tertutup,
  ternary, rujukan antar-VP dengan deteksi siklus, validasi saat simpan, dan
  tombol Uji Ekspresi di dashboard. Bentuk lama `paths[]` tetap jalan;
  bila keduanya ada, `expression` menang.

- Perluasan profil vendor dari 12 menjadi 26 profil bawaan
  (2 generic + 24 vendor/alias): MikroTik RouterOS, Zyxel TR-181,
  Realtek XPON, HSGQ, Netlink, BDCOM, Raisecom, Global, Skyworth,
  Calix, SmartRG/Adtran legacy, DZS/Zhone, Comtrend, dan Teltonika.
- Netlink dipisah dari profil Hioso; ID lama `hioso-netlink`
  dipertahankan untuk kompatibilitas database.
- Dokumentasi kontributor: `docs/ARCHITECTURE.md`, `CONTRIBUTING.md`,
  workflow CI, dan `rustfmt.toml`.
- Unit test match vendor hasil perluasan, termasuk memastikan tier core
  ZTE F670L tetap 7 path dan RX/TX MikroTik tetap tombstone.

### Diubah

- Struktur kode dirapikan tanpa mengubah API/UI: handler admin, CWMP,
  dan NBI dipecah per domain; state, limiter, dan helper mutex menjadi
  modul sendiri.
- Error handling jalur request diperkeras: mutex poisoned dipulihkan,
  query daftar yang gagal tidak panic, header/cookie dan XML tidak
  seimbang ditangani sebagai error.
- Dokumentasi kapasitas dibetulkan agar rincian tier standard/detail
  konsisten dengan total 36 path standard F670L (detail kini 82).

### Catatan

- Profil Raisecom dan Skyworth adalah match/label di atas generic;
  path spesifiknya belum terbukti.
- BDCOM mempunyai path `X_RTK_*` kelas B, sedangkan optiknya tetap
  kandidat Realtek kelas C.
- Semua path vendor tetap perlu verifikasi ONU live per model/firmware.

## [0.1.0] - 2026-12-15

### Ditambah

- Core ACS TR-069/CWMP satu binary Rust dengan SQLite WAL.
- Listener CWMP 7547, NBI kompatibel GenieACS 7557, dan dashboard
  admin 5000.
- Inform, Get/SetParameterValues, Add/DeleteObject, Reboot,
  FactoryReset, Download firmware, dan GetParameterNames opsional.
- Auto-refresh whitelist bertingkat core/standard/detail, anti-fault
  9005, blacklist per device, path alternatif, dan learned path.
- Registry vendor/parameter data-driven: CRUD, clone, override,
  tombstone, import/export, reload profil, test path, dan custom
  action deklaratif tanpa restart.
- Preset, provision, virtual parameter, dan bulk provisioning
  deklaratif JSON.
- Summon Connection Request No-Auth, Basic, dan Digest MD5.
- Dashboard responsif ivory/coral, dark mode, hash URL, modal
  konfirmasi, validasi inline, dan bottom navigation mobile.
- Pengaturan skala runtime: periodic interval/jitter, refresh
  standard, concurrency CWMP/summon, timeout, ambang RX, preset
  Kecil/Menengah/Besar, dan kalkulator beban.
- Import GenieACS, webhook generik, audit log, login wajib tanpa
  password default publik, dan rate-limit login.
- Simulator CPE, demo multi-vendor, dan load test simulator.
- Dokumentasi konfigurasi, kustomisasi, profil, keamanan, kapasitas,
  dan referensi path vendor berkelas bukti A/B/C.

### Batas versi awal

- Belum terverifikasi terhadap ONU live.
- Tidak ada billing, portal pelanggan, Telegram, WhatsApp, AI CS,
  atau suite MikroTik. (Peta ODP menyusul di Unreleased di atas.)
- TLS tidak diterminasi di binary; gunakan reverse proxy bila dashboard
  atau NBI diekspos ke jaringan tidak tepercaya.
