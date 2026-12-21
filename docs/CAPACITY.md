# Kapasitas & Skala — 2.000 ONU

SatSet ACS dirancang supaya 2.000 ONU (mayoritas ZTE F670L) terasa ringan di
VPS 2 core / 6 GB. Kuncinya: **refresh bertingkat (tier)** — Periodic Inform
tidak lagi menarik semua parameter.

> ⚠️ Path F670L di dokumen ini adalah **referensi riset, belum terverifikasi
> ONU live**. Urutan verifikasi yang disarankan: F670L → F660 → F609 →
> Huawei HG824H/A → GM220 → CData. Path yang fault 9005 otomatis diblacklist
> per device dan alternatifnya dicoba.

## Tier refresh

| Tier | Kapan dipanggil | F670L |
|---|---|---|
| **core** | tiap Periodic Inform | **7 path, 1 RPC** |
| **standard** | device baru, BOOT/BOOTSTRAP, VALUE CHANGE, manual "Muat Ulang Data", atau berkala (default tiap 6 jam/device) | core+standard = **39 path, 1 RPC** (SSID 2–4 ikut standard sejak 2026-12-19) |
| **detail** | hanya tombol "Refresh Lengkap" eksplisit | semua = **165 path, 5 RPC** (chunk 40; naik dari 82 sejak WiFi 5 SSID + hosts 16 klien masuk 2026-12-19, hanya Refresh Lengkap manual) |

Tier per parameter bisa diubah dari dashboard: **ACS → Vendor & Parameter →
Edit Parameter → Tier refresh**, tanpa ubah kode dan tanpa restart. Parameter
custom lama tanpa tier dianggap `standard`.

### Tier core F670L (7 path, tiap Periodic Inform)

| Key | Path |
|---|---|
| `uptime` | `InternetGatewayDevice.DeviceInfo.UpTime` |
| `rx_power` | `InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower` |
| `tx_power` | `InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower` |
| `wan_status` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus` |
| `wan_ip` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress` |
| `wifi_ssid` | `InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID` |
| `wifi_ssid` | `InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID` |

Identitas statis (manufacturer/model/serial/hw/sw) **tidak** dipanggil tiap
sesi — sudah ada di Inform DeviceId dan tersimpan; masuk tier standard.
Alternatif RX ZTE bila path utama fault: `X_CT-COM_GponInterfaceConfig.Stats.RXPower`,
`X_CT-COM_EponInterfaceConfig.Stats.RXPower`, `WANOtherConfig.OpticalPower`.

### Tier standard tambahan F670L (32 path; total standard 39)

| Key | Path |
|---|---|
| `manufacturer` | `InternetGatewayDevice.DeviceInfo.Manufacturer` |
| `model` | `InternetGatewayDevice.DeviceInfo.ModelName` |
| `product_class` | `InternetGatewayDevice.DeviceInfo.ProductClass` |
| `serial` | `InternetGatewayDevice.DeviceInfo.SerialNumber` |
| `hw_version` | `InternetGatewayDevice.DeviceInfo.HardwareVersion` |
| `sw_version` | `InternetGatewayDevice.DeviceInfo.SoftwareVersion` |
| `pon_temp` | `InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature` |
| `bias_current` | `InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.BiasCurrent` |
| `wan_username` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username` |
| `wan_uptime` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Uptime` |
| `wan_error` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.LastConnectionError` |
| `wan_vlan` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_ZTE-COM_VlanID` |
| `wanip_status` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANIPConnection.1.ConnectionStatus` |
| `wanip_ip` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANIPConnection.1.ExternalIPAddress` |
| `wanip_dns` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANIPConnection.1.DNSServers` |
| `wanip_mac` | `InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANIPConnection.1.MACAddress` |
| `wifi_enable` | `InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.Enable` |
| `wifi_enable` | `InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.Enable` |
| `lan_ip` | `InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.IPInterface.1.IPInterfaceIPAddress` |
| `lan_mask` | `InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.IPInterface.1.IPInterfaceSubnetMask` |
| `dhcp_enable` | `InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.DHCPServerEnable` |
| `dhcp_start` | `InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.MinAddress` |
| `dhcp_end` | `InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.MaxAddress` |
| `acs_url` | `InternetGatewayDevice.ManagementServer.URL` |
| `periodic_enable` | `InternetGatewayDevice.ManagementServer.PeriodicInformEnable` |
| `periodic_interval` | `InternetGatewayDevice.ManagementServer.PeriodicInformInterval` |
| `conn_req_url` | `InternetGatewayDevice.ManagementServer.ConnectionRequestURL` |
| `conn_req_user` | `InternetGatewayDevice.ManagementServer.ConnectionRequestUsername` |
| `ntp_server` | `InternetGatewayDevice.Time.NTPServer1` |

### Tier detail tambahan F670L (29 path; total full 65)

Hosts/client 16 path (`Hosts.Host.1-4` × HostName/IPAddress/MACAddress/Active),
`wan_password`, `wifi_password` instance 1+5, `wifi_channel` 1+5,
`wifi_bssid` 1+5, `wifi_beacon` 1+5, `conn_req_pass`, `admin_password`
(`InternetGatewayDevice.X_ZTE-COM_UserInterface.X_ZTE-COM_WebUserInfo.AdminPassword`),
`pon_voltage`, dan `pon_status`. Password dan hosts tidak lagi ditarik
tiap sesi.

## Hitungan beban 2.000 ONU

Satu sesi Periodic core = 3 request CWMP (Inform → kosong/RPC Get → respons/204).
Rumus yang sama ditampilkan hidup di **Pengaturan → Skala & Beban**.

| Interval | Inform/detik | Request CWMP/detik | Path/detik (core 7) |
|---|---|---|---|
| 60 dtk (lama) | 33,3 | 100 | 233 |
| **300 dtk (default)** | **6,7** | **20** | **47** |
| 600 dtk | 3,3 | 10 | 23 |

Pola lama (full 62 path tiap 60 dtk, 4 request/sesi) vs pola baru, diukur
byte sesinya pada load test di bawah (1.700 device):

| Pola | Request/detik | Byte/sesi terukur | Byte/detik |
|---|---|---|---|
| Lama: full 62 path / 60 dtk | 113,3 | 19.574 | 554.597 (±4,4 Mbps) |
| Baru: core 7 path / 300 dtk | 17,0 | 4.957 | 28.090 (±0,22 Mbps) |

Hemat **±6,7× request** dan **±20× bandwidth CWMP**, belum termasuk beban
CPU ONU yang jauh lebih kecil karena 7 path vs 62 path.

## Semua knob skala dari menu Pengaturan (tanpa restart, tanpa ubah kode)

| Knob | Menu | Default preset Menengah | Restart? |
|---|---|---|---|
| Periodic Inform interval | Pengaturan | 300 dtk | tidak |
| Jitter interval | Pengaturan → Skala & Beban | ±20% | tidak |
| Refresh standard berkala | Pengaturan → Skala & Beban | 6 jam | tidak |
| Tier per parameter | ACS → Vendor & Parameter | core/standard/detail bawaan profil | tidak |
| Modul auto-refresh, auto-refresh on/off, discovery on/off | Pengaturan | semua modul, on, discovery off | tidak |
| Sesi CWMP konkuren maks | Pengaturan → Skala & Beban | 64 | tidak |
| Summon/bulk konkuren maks | Pengaturan → Skala & Beban | 16 | tidak |
| Timeout antre CWMP / timeout sesi | Pengaturan → Skala & Beban | 30 / 120 dtk | tidak |
| Ambang RX Optimal/Baik/Kritis | Pengaturan | -20/-25/-27 dBm | tidak |
| Retensi task/fault | Pengaturan | 100/device, 1.000 fault | tidak |
| Port/bind/db path | `config.toml` saja | 7547/7557/5000 | **ya** |

Preset satu klik di Pengaturan (ringkasan + konfirmasi sebelum diterapkan,
sesudahnya tetap bisa diubah manual):

- **Kecil (<200 ONU)**: periodic 120 dtk, jitter 10%, standard 1 jam, CWMP 32, summon 8.
- **Menengah (±2.000 ONU, mayoritas F670L)**: periodic 300 dtk, jitter 20%,
  standard 6 jam, CWMP 64, summon 16. Concurrency 64/16 dipilih untuk kelas
  2 core: load test burst 500 selesai ±1,4 dtk dengan puncak ±1,16 core,
  jadi 64 sesi bersamaan sudah jauh di atas kebutuhan rata-rata
  (6,7 Inform/detik) tanpa membuat antrean SQLite menumpuk.
- **Besar (5.000+ ONU)**: periodic 600 dtk, jitter 25%, standard 12 jam, CWMP 128, summon 32.

Tombol **"Terapkan interval ke semua perangkat"** mengirim
PeriodicInformInterval + jitter per device ke semua device (modal konfirmasi
menyebut jumlah device, summon dibatasi semaphore, progres dari antrean task).
Menyimpan pengaturan **tidak** otomatis mengirim ke device. Setiap perubahan
settings tercatat di audit log (key, nilai lama → baru).

Validasi: interval minimal 30 dtk (peringatan keras bila <60 dtk pada >500
device), concurrency 1–1024, jitter 0–50%.

## Thundering herd (listrik padam → ONU menyala serempak)

1. **Jitter ±20%** per device (deterministik dari device_id) menyebar Inform.
2. **Semaphore CWMP** (default 64): request berlebih antre maks 30 dtk,
   lalu 503 + `Retry-After` — server tidak tumbang, ONU mencoba lagi.
3. **Semaphore summon** (default 16): bulk/apply-periodic tidak menghajar
   jaringan sekaligus.
4. Registry profil efektif di-cache di memori; Inform tidak query registry.
5. Hasil refresh ditulis 1 transaksi batch; nilai yang tidak berubah tidak
   ditulis ulang; payload/result task selesai dipangkas.
6. Dashboard memakai agregat SQL; daftar device pagination server-side
   (`limit`/`offset`); NBI mendukung `?limit=&offset=`.

## Load test terukur (simulator, bukan ONU asli)

Script berulang: `demo/load_test.py`. Server dibatasi `taskset -c 0,1`
(**2 CPU**, meniru VPS juragan) di sandbox 4 CPU/8 GB; simulator lokal
(tanpa latensi WAN, tanpa perilaku ONU asli). Laju periodic dipadatkan ke
85 sesi/detik = **15× laju produksi** 1.700/300 ≈ 5,67 Inform/detik.

### Skenario 1.500 F670L + 200 Huawei (1.700 device)

| Fase | Laju aktual | Path/sesi | Latensi p50/p95 | CPU server | RSS |
|---|---|---|---|---|---|
| Registrasi (standard) | 100 sesi/dtk, 300 req/dtk | 34,9 | 2,8 / 3,9 ms | 0,26 core rata-rata, puncak 0,40 | puncak ±29 MB |
| Periodic core (15× produksi) | 85 sesi/dtk, 255 req/dtk | 7,0 | 1,9 / 2,8 ms | **0,15 core rata-rata**, puncak 0,32 | ±29 MB |
| Burst 500 Inform serempak | 360 sesi/dtk, 1.079 req/dtk | 7,0 | 305 / 1.089 ms | 0,43 core rata-rata, puncak 1,16 | ±35 MB |

- Terdaftar **1.700/1.700**, vendor benar **1.500 zte + 200 huawei**, error **0**, fault **0**.
- RSS idle 8,2 MB → sesudah 1.700 device 32,0 MB = **0,52% dari 6 GB**.
- DB + WAL sesudah fase di atas ±26,6 MB (sesudah vacuum; server masih hidup).
- Ekstrapolasi jujur ke produksi: pada 5,67 Inform/detik (1/15 laju uji),
  CPU periodic ≈ **0,01 core**. Angka ini ekstrapolasi linear dari ukur di
  atas, bukan ukur langsung pada laju produksi.

### Skenario 2.000 F670L

Registrasi 100 sesi/dtk (35,0 path/sesi, p95 5,0 ms, 0,26 core),
periodic core 85 sesi/dtk (7,0 path, p95 3,0 ms, 0,15 core),
burst 500 p95 1.122 ms puncak 1,08 core. Terdaftar **2.000/2.000**,
error 0, fault 0, RSS sesudah 28,6 MB, DB+WAL ±31,4 MB.

## Rekomendasi spek & berbagi host 2 core / 6 GB

- **Minimum nyaman untuk 1.700–2.000 ONU**: 2 core / 2 GB RAM / disk 10 GB
  (DB puluhan MB; sisanya log/backup). ACS sendiri hanya memakai
  ±0,01 core rata-rata produksi, ±35 MB RSS saat burst.
- **Berbagi host dengan NMS (mikrogeni/zzte) + landing/speedtest**: nyaman.
  ACS menyisakan praktis seluruh 2 core dan >5,9 GB RAM untuk NMS. Angka
  NMS tidak diukur di sini — penilaian ini hanya dari sisi ACS terukur.
- **Kapan pisah host**: bila CPU gabungan NMS+ACS berkelanjutan >70% dari
  2 core, atau speedtest/NMS mulai mengganggu latensi Inform (p95 sesi
  naik jauh di atas ±1 detik saat burst), atau armada tumbuh >5.000 ONU
  dengan interval <300 dtk. Naikkan dulu interval ke 600 dtk (preset Besar)
  sebelum pisah host.
- Config produksi yang disarankan = preset **Menengah**, lalu klik
  "Terapkan interval ke semua perangkat" sekali. Backup DB berkala
  (`--backup`), reverse proxy TLS bila dashboard/NBI diekspos.

## Batas jujur

- Simulator lokal: tidak ada latensi WAN, NAT, atau CPU ONU asli. Latensi
  sesi nyata akan didominasi jaringan + ONU, bukan server.
- Path F670L/Huawei belum verifikasi live (lihat catatan di atas).
- Semaphore CWMP membatasi request HTTP yang diproses bersamaan, bukan
  sesi logis multi-request secara persis — cukup sebagai backpressure.
- Disk write (wchar) selama seluruh load test 1.700 device terukur ±589 MB,
  didominasi fase registrasi 100 sesi/detik; laju produksi jauh lebih kecil.
