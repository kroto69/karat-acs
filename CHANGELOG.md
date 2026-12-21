# Changelog

Semua perubahan penting Karat ACS (paket internal `satset-acs`)
dicatat di file ini.

Format mengikuti semangat Keep a Changelog. Versi proyek saat ini
adalah `0.1.0`, publik di kroto69/karat-acs sejak 2026-12-17
(belum ada rilis binary/tag versi).

## [Unreleased]

### Ditambah

- Deteksi leaf vendor + VLAN CT-COM Create/Edit WAN (adopsi ide
  perilaku Rust-ACS Fajri dari pembacaan kode 2026-12-19, clean-room,
  kelas B di docs/PATH-REFERENCES.md): leaf ServiceList/binding/VLAN/
  prioritas dicari dari cache parameter device (CT-COM/ZTE-COM/HW/
  FH/CMCC), fallback registry profil; wizard menampilkan leaf yang
  akan dipakai + sumbernya (cache/profil/model). ZTE F460/F609:
  `X_CT-COM_WANGponLinkConfig`/`X_CT-COM_WANEponLinkConfig`
  Enable+Mode=2+VLANIDMark (+802-1pMark) level WANConnectionDevice
  ditulis di batch Enable mati, Enable WAN tetap terakhir; parameter
  link-config ditambah ke profil ZTE (instalasi lama: Reload
  Profil). Rollback + guard TR069 dipertahankan.

- WiFi 5 SSID + daftar klien LAN di detail ONU (permintaan juragan
  2026-12-19): kartu WiFi menampilkan semua SSID terbaca (WLAN
  instance 1–5; SSID 1+5 tetap core, SSID 2–4 tier standard lewat
  `wifi_ssid_extra`, password/channel/enable/client-count per SSID
  tier detail, tiap SSID bisa edit nama/password). Vendor 1–2 slot
  (TP-Link, CIOT/GM220, CData) dibatasi registry-nya. Kartu Klien
  LAN dari tabel host DHCP server ONU (`Hosts.Host.1..16`:
  hostname/IP/MAC/InterfaceType/aktif, tier detail saja) dengan
  catatan bisa basi. Core tetap 7 path; standard 36→39 (1 RPC),
  detail 82→165 (5 RPC, manual saja). Instalasi lama: Reload Profil
  agar parameter baru masuk DB runtime.


### Diperbaiki

- Detail ONU satset (keluhan juragan 2026-12-21 klik detail lama):
  audit 980 device x 165 parameter menunjukkan endpoint detail
  sendiri 1,8 ms, bottleneck-nya waterfall frontend + kartu ODP
  menarik daftar ODP penuh beserta penghuni semua ODP (212 KB,
  11,5 ms) tiap buka detail. Sekarang detail + custom action
  fetch paralel, kartu ODP memakai `GET /api/odp?lite=1`
  (5,9 KB, 1,1 ms) dan penghuni port on-demand
  `GET /api/odp/{id}/ports` (1,1 KB). UI satu file dilayani
  dengan ETag: reload dashboard revalidasi 304 tanpa kirim
  ulang +-450 KB, revisi UI tetap langsung terlihat.

### Diubah

- Sidebar dan panel hero dashboard: gradient dihilangkan atas
  permintaan juragan 2026-12-20, kini flat solid Sakuga
  (`--side` terang `#1B5FC4` / gelap `#0E1730`; hero `#1B5FC4` /
  gelap `#173E7E`). Topbar memang transparan tanpa gradient;
  latar halaman/login dan meter/gauge tidak diubah.

- Kartu WiFi detail disederhanakan jadi daftar dropdown (permintaan
  juragan 2026-12-19): satu baris ringkas per SSID (nama, badge
  aktif, channel/klien), tertutup default; klik membuka password +
  edit nama/password + Kirim, satu SSID terbuka saja. Animasi klik
  hanya ticks sakuga-vfx.

- Detail ONU dirapikan menyeluruh (permintaan juragan 2026-12-19):
  header panel ringkas (judul + status, chip SN/IP/RX/SSID/Inform,
  aksi sejajar kanan), grid kartu 3+2 sejajar (Perangkat/Optik/WiFi
  lalu WAN/ODP) dengan ikon kartu, label-nilai sejajar rapi, label
  skala gauge tidak tertutup busur, mobile satu kolom. Sakuga flat,
  animasi sakuga-vfx, dwibahasa ID/EN tetap jalan.

- Daftar Perangkat: filter redaman ("Semua redaman") dihapus atas
  permintaan juragan 2026-12-19. Filter status (termasuk RX kritis),
  vendor, OLT, dan pencarian tetap ada.

- Daftar Perangkat (termasuk kartu mobile dan Perangkat Butuh
  Perhatian di dashboard): label vendor dihilangkan, sel Perangkat
  cukup SN + type/model (mis. F670L, HG8245H). Detail tetap lengkap.
  Koreksi juragan 2026-12-19.

- Redesign Sakuga v6 diterapkan ke produksi (desain juragan): palet
  langit/peach/biru/merah/tinta, button flat solid tanpa gradient,
  border tegas + bayangan keras, meter optik gauge, menu Pengaturan,
  tema tombol ikon kecil Auto/Terang/Gelap (migrasi kunci lama).
  Animasi hanya sakuga-vfx (finktheartist, MIT): CTA sakuga-button,
  toast sesudah apply, modal, refresh, gauge/count-up. Pindah menu
  tanpa animasi, auto-refresh tidak memicu FX, reduced-motion dihormati.

- Daftar Perangkat: kolom Perangkat dan Vendor/Model disatukan satu
  kolom (serial + vendor/model di bawahnya). Detail perangkat
  diringkas to the point: tab Ringkasan hanya kartu penting
  (perangkat, optik RX/TX, WiFi SSID/password bisa diedit, WAN
  PPPoE/IP/VLAN, klien LAN, ODP/port) + aksi; daftar parameter
  lengkap pindah ke tab Parameter (tertutup default), bersama
  Push Firmware/Test Path/custom action. Koreksi juragan 2026-12-19.

### Ditambah

- Bahasa UI **Indonesia / English**: pemilih kecil ID/EN di header
  (dekat tombol tema) dan layar login, tersimpan di localStorage
  (`kacs-lang`); default mengikuti bahasa browser (id → Indonesia,
  selain itu English). Kamus di dalam `web/index.html` tanpa library
  eksternal; teks DOM + atribut placeholder/title/aria-label, toast,
  modal, dan pesan error umum diterjemahkan, tanggal/angka mengikuti
  locale bahasa. Istilah teknis (TR-069, Inform, PPPoE, RX/TX, ODP)
  tetap. Permintaan juragan 2026-12-19.
- Status perangkat tiga tingkat **Aktif / Telat Inform / Offline**,
  turunan Inform terakhir vs interval periodic aktual per device
  (Aktif diam ≤ max(2× interval, 600 dtk); Telat Inform ≤
  max(6× interval, 3600 dtk); selebihnya Offline). Tampil sebagai badge
  di daftar/detail/ODP, filter daftar, dan tiga angka ringkasan
  dashboard; kolom `online` lama dan webhook tidak berubah. Panduan
  sinkron periodic di Pengaturan → Skala & Beban (status sync terbaca,
  alur uji sebagian → massal, peringatan menulis ke ONU). Latar: live
  2026-12-19, 980 ONU tercatat hanya 229 online — periodic inform ONU
  panjang/mati. Pencarian daftar kini benar-benar mencakup username
  PPPoE (sebelumnya placeholder-nya kurang satu kolom).
- Kolom **Username PPPoE** di daftar Perangkat (dan kartu mobile), dari
  parameter `wan_username` tersimpan; ikut pencarian daftar. Kolom
  denormalisasi `pppoe_username` + backfill dari parameter lama.

### Diperbaiki

- Digest ConnectionRequest diaudit RFC 2617/7616 (summon live masih
  `digest -> HTTP 401`): parser challenge kini menghormati quoted-string
  (koma di qop/realm/opaque tidak lagi memecah), `algorithm` MD5-sess/
  SHA-256 didukung (sebelumnya diabaikan), qop `auth` dipilih dari daftar
  dan `auth-int` dihitung dengan entity hash, uri menyertakan query
  string ConnectionRequestURL, `stale=true` diulang sekali, dan 401 kini
  memberi diagnostik realm/algorithm/qop/sumber kredensial tanpa password.
  Vektor contoh RFC 2617 jadi unit test.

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
