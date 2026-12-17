# Arsitektur SatSet ACS

Dokumen ini peta untuk kontributor baru: alur data, tanggung jawab tiap
file, keputusan desain, dan langkah menambah fitur tanpa menebak-nebak.
Untuk cara menjalankan dan checklist kontribusi, lihat
[../CONTRIBUTING.md](../CONTRIBUTING.md).

## Gambaran besar

SatSet ACS adalah **core ACS TR-069/CWMP + peta ODP satu binary**. Tiga listener
berjalan dalam proses yang sama:

| Listener | Default | Pemakai |
|---|---:|---|
| CWMP | 7547 | ONU/CPE |
| NBI kompatibel GenieACS | 7557 | script/integrasi eksternal |
| Dashboard + API admin | 5000 | operator |

```text
                         ┌──────────────────────────────┐
 ONU/CPE ── Inform/RPC ─▶│ cwmp                         │
                         │  ├─ refresh whitelist tier   │
                         │  ├─ preset/bulk deklaratif   │
                         │  └─ anti-fault 9005          │
                         └──────────────┬───────────────┘
                                        │
 vendor/parameter ─────▶ registry ──────┤
 (profil TOML → DB)      match + tier   │
                                        ▼
                                  SQLite WAL
                             device, parameter, task,
                             fault, docs, settings, audit
                                        ▲
                         ┌──────────────┴───────────────┐
 Dashboard browser ─────▶│ admin API + web/index.html   │
 Script eksternal ──────▶│ nbi kompatibel GenieACS      │
                         └──────────────────────────────┘

 Summon keluar ─────────▶ integrations ── Connection Request ──▶ ONU/CPE
 Webhook/import ────────▶ integrations
```

Database adalah sumber kebenaran runtime. File `profiles/*.toml` hanya
seed awal, reload, import, dan export. Sesudah seed, perubahan vendor,
parameter, settings, preset, bulk, dan custom action dari dashboard/API
langsung berlaku tanpa restart.

## Alur sesi CWMP

1. ONU mengirim `Inform` ke `POST /` atau `POST /cwmp`.
2. `src/cwmp/mod.rs` membatasi sesi konkuren, mem-parse SOAP lewat
   `src/soap.rs`, mengenali device, dan memilih vendor dari snapshot
   registry.
3. `src/cwmp/provisioning.rs` menerapkan preset/bulk deklaratif yang
   cocok dan, bila diaktifkan, sinkronisasi Connection Request.
4. `src/cwmp/refresh.rs` membangun refresh whitelist berdasarkan tier:
   - `core`: tiap Periodic Inform; F670L tepat 7 path.
   - `standard`: device baru, BOOT/BOOTSTRAP, perubahan relevan, manual
     “Muat Ulang Data”, atau berkala.
   - `detail`: hanya “Refresh Lengkap” eksplisit.
5. Task disimpan di tabel `tasks`. Saat CPE mengirim request kosong
   berikutnya, ACS mengirim RPC task teratas.
6. Respons RPC disimpan ke parameter device. Fault ditangani di
   `src/cwmp/mod.rs`; khusus fault 9005, batch `GetParameterValues`
   dibelah, path buruk diblacklist per device, dan path alternatif
   dicoba lalu diingat sebagai learned path.
7. Bila tidak ada task lagi, ACS membalas HTTP 204 dan sesi selesai.

Task adalah payload JSON internal dengan field `kind`. Jenis yang
didispatch saat ini: `get`, `set`, `add`, `delete`, `reboot`,
`factory_reset`, `download`, dan `get_names`. Dashboard, NBI, preset,
bulk, dan custom action semuanya mengantre bentuk task yang sama;
tidak ada jalur RPC terpisah per permukaan API.

## Peta modul

### Titik masuk dan state

| File | Tanggung jawab |
|---|---|
| `src/main.rs` | CLI binary: server, `--init-config`, `--check-config`, `--check-profiles`, `--backup`, `--hash-password`, `--version` |
| `src/lib.rs` | Merakit `AppState`, seed profil/admin pertama, menjalankan tiga listener, task offline/prune |
| `src/state.rs` | `AppState`, sesi CWMP, cache settings, snapshot registry efektif |
| `src/config.rs` | `config.toml`, default, override environment `ACS_*`, contoh config |
| `src/db.rs` | SQLite WAL, skema/migrasi ringan, helper device/task/settings, `collect_rows` |
| `src/limiter.rs` | Pembatas konkuren dinamis CWMP/summon yang batasnya bisa diubah runtime |
| `src/util.rs` | Helper kecil lintas modul, termasuk lock mutex yang memulihkan poison |
| `src/crypto.rs` | Token sesi HMAC, bcrypt, Basic/Digest, MD5 khusus HTTP Digest |

### CWMP dan registry

| File | Tanggung jawab |
|---|---|
| `src/soap.rs` | Parser/builder SOAP minimal; menolak DOCTYPE/ENTITY untuk mencegah entity expansion |
| `src/cwmp/mod.rs` | Route CWMP, Inform, dispatch task, respons RPC, fault/anti-fault 9005 |
| `src/cwmp/refresh.rs` | Refresh whitelist core/standard/detail, blacklist/learned path, simpan parameter |
| `src/cwmp/provisioning.rs` | Preset, bulk rule, custom action enqueue, sinkronisasi Connection Request |
| `src/expr.rs` | Bahasa ekspresi aman virtual parameter (parser+evaluator, tanpa eval) |
| `src/wan.rs` | Operasi WAN multi-instance berurutan: probe, create/edit/hapus, rollback, perlindungan TR069; state di tabel `wan_operations` |
| `src/registry.rs` | Vendor/parameter, match OUI/manufacturer/model, pewarisan/tombstone, transform, seed/import/export profil |
| `profiles/*.toml` | 26 profil bawaan: 2 generic + 24 vendor/alias |
| `docs/PATH-REFERENCES.md` | Sumber path vendor dan kelas bukti A/B/C |

### Dashboard, NBI, integrasi

| File | Tanggung jawab |
|---|---|
| `src/admin/mod.rs` | Deklarasi route dashboard/API dan penyajian `web/index.html` |
| `src/admin/auth.rs` | Login, guard, header keamanan/CORS, helper error |
| `src/admin/dashboard.rs` | Statistik, settings runtime, preset skala, apply periodic massal |
| `src/admin/devices.rs` | Daftar/detail device, task, summon, refresh, set parameter, download, test path, blacklist |
| `src/admin/wan.rs` | API daftar/probe/create/edit/hapus/rollback WAN (`/api/devices/{id}/wan*`) |
| `src/admin/odp.rs` | API peta ODP: CRUD titik, assign port, agregat status, impor/ekspor CSV (`/api/odp*`) |
| `src/admin/registry_api.rs` | CRUD/clone/reset vendor dan parameter, import/export/reload profil |
| `src/admin/automation.rs` | Dokumen deklaratif, bulk run, custom action |
| `src/admin/system.rs` | File firmware, user, audit, fault, import GenieACS |
| `web/index.html` | Seluruh UI dashboard vanilla JS/CSS, di-embed ke binary |
| `src/nbi/mod.rs` | Route NBI, auth API key, bentuk device GenieACS, query Mongo-style |
| `src/nbi/devices.rs` | Endpoint device/task NBI dan penerjemahan task GenieACS ke payload internal |
| `src/nbi/resources.rs` | Task/fault, preset/provision/virtual parameter, file, tag |
| `src/integrations.rs` | Summon Connection Request, webhook, import GenieACS, penanda offline |

### Tes dan demo

| File | Tanggung jawab |
|---|---|
| `tests/integration.rs` | Tes integrasi server + CPE simulasi HTTP |
| `examples/sim_cpe.rs` | Simulator CPE ZTE/Huawei/GM220/custom, stateful WAN (Add/DeleteObject, fault tengah jalan) |
| `demo/wan_screenshot.py` | Screenshot wizard Create WAN + daftar multi-WAN lawan simulator F670L |
| `demo/odp_screenshot.py` | Screenshot Peta ODP lawan simulator (data ODP contoh hanya di demo) |
| `demo/run_demo.py` | Demo simulator multi-vendor dan screenshot dashboard |
| `demo/load_test.py` | Load test 1.500 F670L + 200 Huawei secara default |

## Keputusan desain

### Core + peta ODP

Billing, portal pelanggan, Telegram, WhatsApp, AI CS, dan suite
MikroTik sengaja tidak dibangun. Peta ODP masuk scope 2026-12-16 atas
keputusan pemilik proyek: data ODP/port lokal di SQLite, Leaflet
dimuat lazy hanya di menu peta, tile Esri diambil
browser langsung (tidak lewat server, tanpa data pelanggan ke
penyedia tile). Detail: [DESIGN.md](DESIGN.md). Integrasi keluar memakai NBI
dan webhook generik. Profil MikroTik RouterOS hanya memperlakukan
router sebagai CPE TR-069; itu bukan suite manajemen MikroTik.

### Whitelist dan tier, bukan discovery default

ACS tidak menarik seluruh tree parameter tiap sesi. Registry menentukan
path yang diminta, dan tier menjaga Periodic Inform tetap ramping.
`GetParameterNames` hanya berjalan bila discovery diaktifkan operator.
Ini keputusan skala sekaligus keamanan operasional: path password,
hosts, dan detail lain tidak ditarik berkala tanpa kebutuhan.

### Registry data-driven

Vendor dan parameter adalah data, bukan cabang `if vendor == ...` yang
tersebar di handler. Vendor mewarisi profil induk; parameter dengan key
sama menimpa warisan; `enabled=false` adalah tombstone untuk mematikan
parameter warisan pada vendor tertentu. Vendor tak dikenal jatuh ke
generic TR-098/TR-181 sesuai data model.

Match vendor memakai skor OUI, manufacturer, dan model; priority hanya
tie-breaker. Karena match tidak membatasi data model secara eksplisit,
pola model profil baru harus cukup spesifik agar tidak membajak vendor
lain.

### SQLite satu file

SQLite WAL dipilih agar instalasi cukup satu binary + satu file
database. Semua akses melewati satu koneksi yang dilindungi mutex.
Untuk target ribuan ONU, pola ini sederhana dan transaksi refresh
mudah dijaga. Query daftar yang gagal tidak boleh panic di jalur
request; gunakan helper yang sudah ada dan kembalikan error/daftar
kosong sesuai kontrak endpoint.

### Deklaratif, tanpa script bebas

Preset, provision, virtual parameter, bulk, dan custom action adalah
JSON deklaratif. Tidak ada engine JavaScript bebas seperti GenieACS.
Batas ini disengaja: konfigurasi operator tidak menjadi jalur eksekusi
kode arbitrer di server ACS.

### Anti-fault dan atomisitas

`SetParameterValues` bersifat atomik di banyak CPE: satu path salah
dapat menggagalkan seluruh batch. Karena itu profil memilih satu path
utama per fungsi, terutama password WiFi, dan tidak menulis
`PeriodicInformTime` yang terbukti memicu fault 9007 pada F670L.
Untuk `GetParameterValues`, fault 9005 ditangani dengan membelah batch,
blacklist per device, dan mencoba alternatif berurutan.

### Backpressure

Sesi CWMP dan summon keluar dibatasi `DynamicLimiter`. Batas dibaca
dari settings runtime, sehingga preset skala dari dashboard langsung
berlaku. Tujuannya mencegah thundering herd sesudah listrik/router
pulih menghajar server dan jaringan sekaligus.

## Menambah vendor

Untuk vendor operasional satu instalasi, gunakan dashboard
**ACS → Vendor & Parameter**; tidak perlu mengubah kode. Untuk profil
bawaan baru di repo:

1. Cari bukti Inform dan path. Catat manufacturer/OUI/model, path
   optik/WAN/WLAN/hosts/admin, satuan, dan kelas bukti A/B/C di
   `docs/PATH-REFERENCES.md`.
2. Buat `profiles/<vendor>.toml`. Pilih `extends` yang tepat:
   biasanya `generic-tr098`, `generic-tr181`, atau keluarga chipset
   yang sudah terbukti seperti `realtek-xpon`.
3. Isi match sesempit mungkin. Jangan membuat profil kosong hanya demi
   jumlah vendor; profil match/label hanya layak bila identitas dan
   relevansi pasarnya jelas, dan notes harus menyebut path belum
   terbukti.
4. Tambahkan hanya delta parameter khas vendor. Key sama dengan generic
   berarti override; `enabled=false` berarti tombstone.
5. Jaga tier core ramping. Parameter baru default `standard`; detail
   untuk password/hosts/diagnostik; core hanya bila benar-benar perlu
   tiap Periodic Inform.
6. Perbarui `docs/PROFILES.md`, `docs/PATH-REFERENCES.md`, dan jumlah
   vendor di `README.md` bila berubah.
7. Tambahkan kasus match ke unit test registry bila pola match berisiko
   bertabrakan dengan vendor lain.
8. Jalankan `--check-profiles`, `cargo test`, dan smoke simulator.

Instalasi lama tidak otomatis menerima profil bawaan baru karena
database menjadi sumber kebenaran sesudah seed. Operator perlu Reload
Profil atau import profil dari dashboard.

## Menambah parameter

Parameter operasional dapat ditambah dari dashboard tanpa kode.
Untuk parameter bawaan:

1. Tentukan apakah parameter milik generic, keluarga chipset, atau satu
   vendor. Jangan menaruh path khas vendor di generic.
2. Gunakan key stabil berbentuk snake_case. Key yang sama adalah
   mekanisme override, jadi jangan mengganti key lama tanpa migrasi dan
   catatan changelog.
3. Isi `path_template`, `alternatives`, `instances`, datatype,
   writable, transform, unit, group, sort, dan tier.
4. Untuk optik, buktikan satuan sebelum memilih transform. Transform
   `dbm_auto` adalah heuristik untuk satuan vendor yang tidak seragam,
   bukan pengganti verifikasi live.
5. Bila parameter writable, pikirkan atomisitas batch dan validasi.
   Password kosong yang terbaca dari CPE tidak otomatis berarti
   password sebenarnya kosong.
6. Dokumentasikan sumber dan kelas bukti, lalu uji match/refresh.

## Menambah RPC CWMP

1. Tambahkan builder/parser XML di `src/soap.rs` bila bentuk RPC belum
   ada. Pertahankan penolakan DOCTYPE/ENTITY dan batas body.
2. Tentukan payload task internal baru atau pakai `kind` yang sudah ada.
3. Tambahkan dispatch di `src/cwmp/mod.rs` dan penanganan respons/fault
   di jalur `on_rpc_response`/anti-fault yang sesuai.
4. Tambahkan penerjemahan dari permukaan pemanggil yang relevan:
   dashboard di `src/admin/devices.rs` atau `automation.rs`, NBI di
   `src/nbi/devices.rs`, provisioning di `src/cwmp/provisioning.rs`.
5. Tambahkan tes integrasi dengan CPE simulasi: sukses, fault, dan
   device offline/antre bila relevan.
6. Dokumentasikan batas vendor/firmware. RPC standar tidak menjamin
   semua CPE mengimplementasikannya dengan perilaku sama.

## Menambah endpoint dashboard atau NBI

Endpoint dashboard:

1. Letakkan handler di submodul `src/admin/` sesuai domain.
2. Daftarkan route di `src/admin/mod.rs`.
3. Gunakan guard auth yang ada, validasi input, audit untuk mutasi
   penting, dan invalidate cache settings/registry bila handler
   mengubah data yang di-cache.
4. Tambahkan pemanggilan UI di `web/index.html` bila endpoint memang
   untuk operator.
5. Tambahkan tes integrasi untuk auth, sukses, dan input tidak valid.

Endpoint NBI:

1. Letakkan handler di `src/nbi/devices.rs` atau `resources.rs`.
2. Daftarkan route di `src/nbi/mod.rs`; auth API key berjalan sebagai
   middleware.
3. Terjemahkan bentuk GenieACS ke model/task internal, jangan membuat
   logika CWMP kedua.
4. Catat perbedaan kompatibilitas secara jujur di README/dokumen bila
   perilaku GenieACS tidak ditiru persis.

## Menambah halaman dashboard

UI saat ini satu file `web/index.html` agar binary tetap sederhana.
Halaman baru mengikuti pola yang ada:

1. Tambahkan route hash pada tabel `ROUTES` dan pemetaan navigasi/
   breadcrumb.
2. Buat fungsi `view...` yang merender ke elemen halaman dan memakai
   helper `api`, toast, modal, empty state, dan skeleton yang sudah ada.
3. Escape semua data device/vendor sebelum masuk HTML.
4. Jaga navigasi mobile, target sentuh, fokus keyboard, dark mode, dan
   back/refresh hash URL.
5. Jangan menampilkan data dummy sebagai data aplikasi.
6. Uji desktop dan viewport mobile; screenshot demo diperbarui hanya
   bila perubahan visual memang disengaja.

## Jalur membaca kode untuk orang baru

1. `README.md` untuk scope dan cara menjalankan.
2. Dokumen ini untuk peta modul.
3. `src/lib.rs` lalu `src/state.rs` untuk melihat state bersama.
4. `src/cwmp/mod.rs` → `src/cwmp/refresh.rs` →
   `src/cwmp/provisioning.rs` untuk alur ONU.
5. `src/registry.rs` dan satu profil kecil, misalnya
   `profiles/raisecom.toml`, lalu profil kaya seperti
   `profiles/zte.toml`.
6. `src/admin/mod.rs` untuk route dashboard, kemudian submodul domain
   yang ingin diubah.
7. `src/nbi/mod.rs` bila bekerja pada kompatibilitas GenieACS.
8. `tests/integration.rs` untuk melihat kontrak perilaku yang dijaga.
