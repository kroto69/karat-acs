# Deploy

Dua jalur resmi: **Docker** (paling mudah, disarankan) atau binary +
systemd lewat `./install.sh`. Keduanya menjalankan binary yang sama;
database SQLite dan profil vendor sama persis.

## Docker

Syarat: Docker + plugin Compose di mesin server. Build pertama
mengompilasi Rust di dalam container (beberapa menit, sekali saja);
image runtime-nya Debian slim berisi binary + `profiles/`, jalan
sebagai user non-root, dengan healthcheck ke `/healthz` dashboard.

```bash
git clone https://github.com/kroto69/karat-acs.git
cd karat-acs
cp .env.example .env
chmod 600 .env
# edit .env: ACS_ADMIN_PASSWORD (login dashboard, buat yang kuat) dan
# ACS_CPE_USERNAME/ACS_CPE_PASSWORD (Basic Auth ONU -> ACS, samakan
# persis dengan setting TR-069 di ONU). Dua password itu BERBEDA fungsi,
# jangan disamakan.
docker compose up -d --build
docker compose logs -f karat-acs
```

Sesudah container sehat (`docker compose ps` menunjukkan `healthy`):

- Dashboard: `http://<IP-SERVER>:5000`
- ACS URL untuk ONU: `http://<IP-SERVER>:7547/`
- NBI kompatibel GenieACS: `http://<IP-SERVER>:7557`

Data persisten ada di volume bernama `karat-data` (database SQLite)
dan `karat-firmware` (file firmware) — `docker compose down` tidak
menghapusnya; `docker compose down -v` menghapus, hati-hati.

VM RAM kecil / build kena OOM: batasi paralelisme rustc dengan
`CARGO_BUILD_JOBS=1` di `.env` (atau shell) sebelum build — build
lebih lama, RAM jauh lebih hemat:

```bash
echo 'CARGO_BUILD_JOBS=1' >> .env
docker compose build
docker compose up -d
```

Summon gagal `401 ... kredensial ConnectionRequest kosong`? Itu auth
arah sebaliknya dari CPE auth: isi `ACS_CONNECTION_REQUEST_USERNAME` dan
`ACS_CONNECTION_REQUEST_PASSWORD` di `.env` sama dengan
ConnectionRequestUsername/Password yang terpasang di ONU (biasanya warisan
ACS lama), lalu `docker compose up -d`. Biarkan
`ACS_SYNC_CONNECTION_REQUEST=false` kecuali memang mau ACS menulis
kredensial itu ke ONU.

### Banyak perangkat Telat Inform / Offline

Status perangkat tiga tingkat dari Inform terakhir vs interval periodic
tiap ONU: **Aktif** diam ≤ max(2× interval, 600 dtk), **Telat Inform**
≤ max(6× interval, 3600 dtk), selebihnya **Offline**. Fleet yang
tercatat ratusan tapi aktif sedikit biasanya periodic inform ONU-nya
panjang/mati dari bawaan — ONU Inform sekali (boot) lalu diam.

Obatnya menyeragamkan periodic inform. Urutan aman:

1. Uji 10–20 ONU dulu: samakan intervalnya, pantau statusnya Aktif
   dan bertahan.
2. Massal dari dashboard: Pengaturan → Skala & Beban → **Terapkan
   interval ke semua perangkat** (mengirim PeriodicInformEnable +
   interval + jitter sebagai task; ini menulis ke ONU).
3. Otomatis seterusnya lewat `.env` — ACS menyet periodic +
   kredensial ConnectionRequest ke setiap ONU yang Inform:

   ```bash
   # .env — kredensial samakan dengan yang mau dipasang di ONU
   ACS_CONNECTION_REQUEST_USERNAME=<username>
   ACS_CONNECTION_REQUEST_PASSWORD=<password>
   ACS_SYNC_CONNECTION_REQUEST=true
   docker compose up -d
   ```

   Pantau angka Aktif/Telat Inform di dashboard 1–2 jam. Rollback:
   `ACS_SYNC_CONNECTION_REQUEST=false` lalu `docker compose up -d`
   (default memang false; ACS tidak menulis apa pun ke ONU).
   Yang tetap Offline sesudah periodic seragam: periksa ACS URL,
   kredensial CPE, dan jalur jaringannya.

Batas resource di `compose.yaml` (`mem_limit: 256m`, `cpus: 1.0`)
adalah pagar pengaman: beban nyata ACS jauh di bawah itu (RSS ±32 MB
di load test 1.700 ONU simulator), jadi aman berdampingan dengan
layanan lain di VM yang sama. Naikkan bila fleet jauh lebih besar.

### Alternatif: config.toml

Semua setting bisa juga dari file. Buat dari contoh, kunci
permission-nya, lalu aktifkan baris mount di `compose.yaml`:

```bash
cp config.example.toml config.toml
chmod 600 config.toml
# edit: [auth] cpe_username/cpe_password sesuai ONU,
# admin_password untuk dashboard (berbeda), nbi_api_key bila perlu
```

Env `ACS_*` dari `.env` tetap menang atas `config.toml`. Tabel knob
lengkap: [CONFIG.md](CONFIG.md).

### Update

```bash
git pull
docker compose up -d --build
```

Database dan firmware di volume tidak tersentuh. Profil vendor baru
dari repo masuk lewat menu **ACS → Vendor & Parameter → Reload
Profil** (database runtime adalah sumber kebenaran sesudah seed awal).

### Backup

Database satu file SQLite WAL di volume `karat-data`. Backup cukup
copy file-nya saat container berhenti, atau pakai CLI bawaan:

```bash
docker compose exec karat-acs satset-acs --backup /app/data/backup.db
```

## Binary + systemd

```bash
./install.sh   # build dari source + pasang unit systemd
```

Lihat `deploy/satset-acs.service`. Binary aarch64 tidak disediakan
jadi — build di mesin target.
