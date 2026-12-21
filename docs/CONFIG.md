# Konfigurasi

Satu file `config.toml` (contoh berkomentar: `config.example.toml`, buat dengan
`satset-acs --init-config`) + override environment `ACS_*`. Semua setting operasional dan tuning skala (periodic+jitter, refresh standard,
concurrency CWMP/summon, timeout, ambang RX, modul refresh, retensi, webhook,
preset skala Kecil/Menengah/Besar, kalkulator beban) bisa dari menu
**Pengaturan** dashboard — override DB menang atas config, berlaku **tanpa
restart**. Hanya port/bind/db path yang butuh restart. Tabel knob lengkap +
angka load test 1.500 F670L + 200 Huawei: [CAPACITY.md](CAPACITY.md).

## Environment override

| Env | Mengganti |
|---|---|
| `ACS_BIND`, `ACS_CWMP_PORT`, `ACS_NBI_PORT`, `ACS_ADMIN_PORT` | bind & port |
| `ACS_DB_PATH`, `ACS_PROFILES_DIR`, `ACS_FIRMWARE_DIR` | path |
| `ACS_PUBLIC_BASE_URL` | URL publik untuk Download firmware |
| `ACS_ADMIN_USERNAME`, `ACS_ADMIN_PASSWORD` | admin pertama |
| `ACS_NBI_API_KEY`, `ACS_CPE_USERNAME`, `ACS_CPE_PASSWORD`, `ACS_SESSION_SECRET` | auth |
| `ACS_PERIODIC_INFORM`, `ACS_STANDARD_REFRESH_SECS`, `ACS_MAX_CWMP_SESSIONS`, `ACS_MAX_SUMMONS`, `ACS_DISCOVERY` | perilaku ACS & skala |
| `ACS_WEBHOOK_URL`, `ACS_GENIEACS_URL`, `ACS_APP_NAME` | integrasi/branding |
| `ACS_CONNECTION_REQUEST_USERNAME/PASSWORD`, `ACS_SYNC_CONNECTION_REQUEST`, `ACS_SUMMON_AUTH` | summon ACS -> ONU |

## Catatan penting

- `auth.admin_password` kosong = password acak digenerate saat first-run dan dicetak **sekali**
  ke log. Tidak ada password default yang diketahui publik.
- `auth.nbi_api_key` kosong + bind bukan localhost = warning keras di log. Isi, atau batasi firewall.
- `acs.discovery = false` (default): ACS hanya meminta whitelist registry, tidak pernah
  GetParameterNames. Nyalakan sementara hanya untuk memetakan model baru.
- Dua arah auth jangan tertukar: **CPE auth** (`auth.cpe_username/password`,
  env `ACS_CPE_*`) adalah kredensial ONU -> ACS saat Inform.
  **ConnectionRequest** (`acs.connection_request_username/password`, env
  `ACS_CONNECTION_REQUEST_*`) adalah kredensial ACS -> ONU saat summon.
  Summon memakai kredensial per-device bila ada, selain itu fallback ke
  global ini. Migrasi dari ACS lama: isi global ini sama dengan yang
  terpasang di ONU, summon langsung jalan tanpa menulis apa pun ke ONU.
- `acs.sync_connection_request = true` (env `ACS_SYNC_CONNECTION_REQUEST`):
  ACS menyet periodic inform + kredensial ConnectionRequest ke device
  otomatis (sekali per perubahan config). Ini MENULIS ke ONU — default
  `false`, nyalakan hanya bila memang mau menyeragamkan kredensial.
- `acs.summon_auth` (env `ACS_SUMMON_AUTH`): `auto|none|basic|digest`.
- Status perangkat tiga tingkat (Aktif/Telat Inform/Offline) turunan
  Inform terakhir vs `periodic_interval` aktual per device: Aktif diam
  ≤ max(2× interval, 600 dtk), Telat Inform ≤ max(6× interval,
  3600 dtk), selebihnya Offline (interval kosong dianggap 300 dtk).
  Panduan menyeragamkan periodic ada di DEPLOY.md; status sync yang
  sedang berlaku terbaca di Pengaturan → Skala & Beban.
- `server.public_base_url`: isi bila ACS di belakang NAT/proxy, supaya URL Download firmware
  yang dikirim ke ONU bisa dijangkau ONU.
- Config berisi secret → `chmod 600 config.toml` (server memperingatkan bila longgar).
- Backup: `satset-acs --backup backup.db` atau copy file DB (SQLite WAL, satu file).
