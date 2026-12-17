# Kustomisasi Tanpa Bongkar Kode

Semua yang di bawah ini bisa dari dashboard (menu **Vendor & Parameter**, **Preset & Bulk**,
**Custom Action**, **Settings**) atau API admin, dan **langsung berlaku tanpa restart**.
Sumber kebenaran: database. File `profiles/*.toml` adalah seed awal + jalur import/export/reload.

## Konsep

- **Vendor** = profil match + pewarisan. Field: `id`, `name`, `data_model` (tr098/tr181),
  `extends` (vendor induk, biasanya `generic-tr098`/`generic-tr181`), `priority`,
  `match_oui`, `match_manufacturer`, `match_model` (pola glob, `*` boleh, mis. `F6*`),
  `enabled`, `notes`.
- **Parameter** = satu logical key (mis. `rx_power`) milik vendor tertentu, atau global
  (`vendor_id` kosong, berlaku semua). Field: `key`, `label`, `group`
  (summary/optical/wan/wlan/lan/hosts/user/custom), `path_template` (placeholder `{i}` untuk
  instance), `alternatives` (path cadangan berurutan), `instances` (mis. `[1,5]` untuk WLAN),
  `datatype`, `writable`, `transform` (none/dbm/hundredths_dbm/uw01/div10/div100/div1000/bool/int/float),
  `unit`, `validation` (`min_length`/`max_length`), `sort`, `enabled`.
- **Pewarisan + override**: parameter efektif vendor = global → rantai extends → vendor.
  Key sama = yang paling spesifik menang. **Disable** parameter warisan di vendor = tombstone:
  tidak diminta ke device vendor itu, generic-nya tidak ikut terhapus.
- Device yang vendor-nya belum dikenal jatuh ke generic sesuai data model — tidak gagal total.

## Add vendor baru (dashboard)

1. Menu **Vendor & Parameter** → **+ Tambah Vendor**.
2. Isi ID (mis. `skyworth`), nama, extends `generic-tr098`, match manufacturer `Skyworth*`,
   match model bila perlu, prioritas 50. Simpan.
3. Klik **Parameter** di baris vendor → daftar efektif sudah berisi warisan generic.
4. Tambah parameter khas vendor (mis. path optiknya) lewat **+ Tambah Parameter**.
5. Device berikutnya yang Inform dengan manufacturer/model itu langsung ter-match.

Clone vendor yang mirip: tombol **Clone** (parameter ikut tersalin).
Reset vendor bawaan ke file TOML: tombol **Reset**. Hapus vendor: tombol **Hapus**
(generic tidak bisa dihapus, itu fallback).

## Add / delete / override parameter

Di halaman vendor → **+ Tambah Parameter**:

- **Tambah baru**: key baru, mis. `board_temp`, path `InternetGatewayDevice.X_VENDOR.Temp`,
  grup `summary`, transform `float`, unit `°C`. Refresh berikutnya parameter ini ikut ditarik.
- **Override warisan**: pakai key yang sama dengan generic (mis. `rx_power`) tapi path khas vendor
  + alternatifnya. Punya vendor menang.
- **Delete dari vendor**: tombol Hapus pada parameter milik vendor. Kalau itu override,
  parameter generic muncul lagi.
- **Tombstone**: buat parameter key sama dengan `enabled = tidak` (path boleh kosong).
  Parameter itu berhenti diminta untuk vendor ini saja.
- **Parameter global**: vendor dikosongkan — berlaku ke semua vendor, bisa di-override per vendor.

Transform optik: `dbm` (nilai sudah dBm), `hundredths_dbm` (mis. -2508 → -25.08),
`uw01` (satuan 0.1 µW SFF-8472 → dBm). Nilai RX/TX di luar -50..+10 dBm dibuang sebagai sentinel.

## Test path (buktikan path vendor baru)

Detail Device → isi **Test Path** → **Test Path**. ACS antre GetParameterValues satu path itu +
summon. Hasilnya di tab **Tasks** (done/fault) dan **All Params**. Path yang fault 9005 masuk
**Blacklist** device itu (tab Blacklist, bisa dibersihkan). Path yang terbukti jalan tinggal
dijadikan `path_template`/alternatif utama lewat form parameter — satu kali simpan, berlaku semua
device vendor itu.

## Import / export / reload profil

- **Export**: tombol Export di baris vendor → file `<vendor>.toml`.
- **Import**: tempel TOML/JSON di kotak Import (menu Vendor) → Import. Error validasi dilaporkan.
- **Reload**: edit file `profiles/*.toml` manual → tombol **Reload dari profiles/*.toml**
  (menimpa vendor bawaan dari file; vendor custom di DB tidak disentuh kecuali ID-nya sama).
- CLI: `satset-acs --check-profiles profiles` untuk validasi sebelum reload.

Contoh file profil minimal:

```toml
[vendor]
id = "skyworth"
name = "Skyworth"
data_model = "tr098"
extends = "generic-tr098"
priority = 50
match_manufacturer = ["Skyworth*"]
match_model = ["GN25*"]
notes = "Path optik belum terverifikasi live."

[[parameters]]
key = "rx_power"
label = "RX Power"
group = "optical"
path_template = "InternetGatewayDevice.X_SKYWORTH.Optical.RxPower"
alternatives = ["InternetGatewayDevice.WANDevice.1.WANOtherConfig.OpticalPower"]
datatype = "xsd:float"
transform = "dbm"
unit = "dBm"
sort = 80
```

## Custom action (tombol sendiri di detail device)

Menu **Custom Action** → Tambah. JSON deklaratif, variabel `{{input:nama}}` ditanyakan saat klik:

```json
{"name":"Ganti SSID Cepat","rpc":"set",
 "parameterValues":[["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID","{{input:ssid}}","xsd:string"]]}
```

`rpc`: `set`, `get`, `add`, `delete`, `reboot`, `download`. Tombolnya muncul di Detail Device.

## Preset, bulk, virtual parameter

Menu **Preset & Bulk**, semua JSON deklaratif (tanpa script bebas):

- **Preset**: `precondition` (manufacturer/model/vendor_id/tag) + `actions`
  (`set`/`get`/`reboot`/`add`/`delete`), diterapkan sekali per device saat Inform
  (diulang hanya bila isi preset berubah).
- **Bulk rule**: `kind` = `acs_url`/`periodic`/`ntp`/`superuser`/`connreq_sync`,
  `filter.scope` = all/online/vendor, `auto_apply` untuk jalan saat Inform,
  atau tombol **Jalankan** manual. Path diambil dari registry vendor masing-masing device.
- **Virtual parameter**: dua bentuk, muncul di NBI sebagai
  `VirtualParameters.<name>._value`:
  - `name` + `paths[]` — nilai path pertama yang ada (bentuk lama, tetap jalan).
  - `name` + `expression` — dihitung dari parameter registry device
    (key-nya: `rx_power`, `tx_power`, `wifi_ssid`, `wan_ip`, `uptime`, dst;
    nilai instance pertama, sudah kena transform). Bila keduanya ada,
    `expression` yang dipakai. Ekspresi hanya menghitung dari nilai yang
    sudah tersimpan — tidak ada fetch CWMP tambahan.

### Virtual parameter ekspresi

Bahasa ekspresi kecil dan aman (parser sendiri di `src/expr.rs`, tanpa
`eval`/script bebas — beda dengan script JavaScript GenieACS yang dievaluasi
per device per sesi):

```json
{"name":"status_rx","expression":"rx_power < -27 ? \"kritis\" : rx_power < -25 ? \"cukup\" : \"baik\""}
{"name":"margin","expression":"round(abs(rx_power - tx_power), 1)"}
{"name":"label","expression":"concat(wifi_ssid, \" @ \", coalesce(wan_ip, \"offline\"))"}
```

- Nilai: angka, string `"..."`, `true`/`false`, `null`, variabel = key parameter.
- Operator: `+ - * / %`, kurung, `== != < <= > >=`, `&& || !`,
  ternary `kondisi ? a : b` (boleh bersarang). `+` dengan string = gabung teks.
- Fungsi tertutup: `concat(...)`, `upper`, `lower`, `trim`, `len`,
  `round(x[,n])`, `abs`, `min(...)`, `max(...)`, `coalesce(a,b,...)`,
  `contains(s,sub)`, `starts_with`, `ends_with`.
- Variabel yang belum terbaca = `null`; pembagian/modulo nol dan tipe salah
  = `null` (tidak menjatuhkan request). Pakai `coalesce` untuk nilai cadangan.
- Boleh merujuk virtual parameter lain dengan namanya; siklus rujukan dan
  rantai lebih dari 8 tingkat ditolak saat simpan. Bila nama VP sama dengan
  key parameter, key parameter yang menang.
- Batas: maks 500 karakter, kedalaman 32, 200 node. Ekspresi invalid tidak
  bisa disimpan; pesan error menyebut posisi karakter.
- Di dashboard: menu **Preset & Bulk** → kartu **Virtual Parameter** →
  **+ Tambah**, ada template, bantuan sintaks, dan tombol **Uji Ekspresi**
  terhadap device terpilih sebelum disimpan.

### Mode Panduan (tanpa nulis rumus)

Form virtual parameter punya dua mode: **Mode Panduan** (default untuk
tambah baru) dan **Mode Rumus** (JSON/ekspresi seperti di atas). Di Mode
Panduan user hanya memilih resep dan mengisi kolom; sistem menyusun
ekspresinya dan menampilkannya sebagai pratinjau "Rumus yang terbentuk":

1. **Status bertingkat** — pilih parameter, baris kondisi
   [di bawah/di atas/sama dengan/dll] [nilai] → [label hasil] yang bisa
   ditambah/dihapus, plus label "selain itu". Menjadi ternary bersarang,
   mis. status RX kritis/cukup/baik.
2. **Gabung teks** — 2–4 parameter + pemisah bebas → `concat(...)`,
   mis. SSID @ IP.
3. **Hitung dua parameter** — parameter A ditambah/dikurangi/dikali/dibagi
   parameter B, opsi pembulatan 0/1/2 desimal → `round(...)`.
4. **Nilai cadangan** — parameter bila kosong memakai teks/angka
   pengganti → `coalesce(...)`.

Dropdown parameter diambil dari registry nyata (label manusiawi + key),
jadi parameter custom ikut muncul. Nilai batas bukan angka atau label
kosong ditandai inline dan Simpan/Uji tidak jalan sebelum valid. Label dan
pemisah di-escape otomatis (tanda kutip/backslash aman).

Pindah mode tidak menghilangkan isian: Panduan → Rumus membawa ekspresi
yang terbentuk untuk diedit lanjut. Rumus → Panduan hanya bila ekspresi
cocok persis salah satu pola resep di atas (status satu parameter,
`concat` parameter berpemisah sama, hitung dua parameter, `coalesce`
satu cadangan); bila tidak cocok, form tetap di Mode Rumus dengan
pemberitahuan — isian tidak ditimpa diam-diam. Edit virtual parameter
lama yang cocok pola resep terbuka di Mode Panduan terisi benar; yang
tidak cocok (mis. `round(abs(rx_power),1)` atau bentuk `paths[]`)
terbuka di Mode Rumus.

## Settings & branding

Menu **Settings**: nama aplikasi, warna aksen, periodic inform, ambang RX kritis,
modul auto-refresh, discovery on/off, retensi, webhook, URL import GenieACS.
Tersimpan sebagai override DB di atas `config.toml`, berlaku tanpa restart.
Port/bind tetap urusan `config.toml` + restart.

## Wizard Create WAN dan daftar multi-WAN

Di **Detail Device → tab WAN**:

- **Muat Daftar WAN** membaca instance WAN yang ada. Discovery mati
  (default): probe whitelist `WANConnectionDevice.1–4`, koneksi PPP/IP
  1–2, satu batch per koneksi — hanya saat tombol diklik, bukan tiap
  Inform. Discovery aktif di Pengaturan: `GetParameterNames` terbatas
  subtree WAN lalu field tiap WAN dibaca.
- **Buat WAN Baru**: jenis PPPoE / IPoE DHCP / IPoE Static / Bridge,
  nama (kosong dibuatkan pola `{n}_INTERNET_R_VID_{vlan}`), VLAN,
  prioritas 802.1p opsional, username/password, IP static/mask/
  gateway/DNS, NAT, service list (INTERNET/TR069/IPTV/VOIP/OTHER),
  binding LAN1–4/SSID1/SSID5. Tempat default mengikuti vendor:
  ZTE tambah koneksi di `WANConnectionDevice.1`, Huawei/FiberHome
  `WANConnectionDevice` baru — bisa diganti di form.
- Eksekusi satu operasi berurutan: AddObject → InstanceNumber →
  Set batch (Enable mati) → Enable terakhir → verifikasi baca balik
  status/IP. Status per langkah tampil di tab WAN. Gagal di tengah:
  operasi `partial` dan tombol **Hapus WAN setengah jadi** (rollback).
- **Edit/Hapus** per WAN. WAN yang membawa TR069 tidak bisa dihapus
  atau dicabut service TR069-nya tanpa konfirmasi eksplisit, karena
  itu jalur ACS sendiri.
- Parameter WAN write adalah parameter registry biasa (key
  `wan_enable`, `wan_name`, `wan_connection_type`, `wan_nat_enable`,
  `wan_mtu`, `wan_vlan`, `wan_service_list`, `wan_binding`,
  `wan_vlan_priority`, `wanip_*`) tier detail, bisa diedit dari
  ACS → Vendor & Parameter. Instalasi lama perlu **Reload Profil**
  agar parameter baru masuk database. Leaf vendor: ZTE
  `X_ZTE-COM_VlanID/ServiceList/LanInterface`, Huawei `X_HW_VLAN`,
  `X_HW_SERVICELIST`, binding `X_HW_LANBIND.*Enable`, FiberHome
  `X_FH_*`. Kelas bukti dan batasnya:
  [PATH-REFERENCES.md](PATH-REFERENCES.md) bagian WAN write.

## Peta ODP

Menu **Peta ODP** mengelola titik ODP dan port splitter-nya tanpa
mengubah kode:

- Tambah ODP: klik **+ Tambah ODP** lalu klik titik di peta, atau isi
  manual — koordinat bisa ditempel dari Google Maps (`-6.9745, 110.4123`).
  Penanda ODP terpilih bisa diseret untuk memindah titik.
- Kapasitas port splitter 1:8/1:16/1:32 atau jumlah lain (1–128).
  Kapasitas tidak bisa menyusut melewati port tertinggi yang terisi.
- Pasang device dari kartu ODP (port kosong → **+ Pasang device**) atau
  dari kartu **ODP / Port** di ringkasan detail device. Satu port satu
  device; port terisi ditandai dan bentrok ditolak dengan nama
  penghuninya. Device bisa dipindah antar-ODP/port dan dilepas.
- Warna titik: hijau semua online, amber ada offline, merah ada RX
  kritis (ambang dari Pengaturan), abu kosong.
- **Impor CSV** dari spreadsheet lapangan:
  `nama,latitude,longitude,kapasitas,alamat,catatan` (kapasitas boleh
  `1:16`; kolom `koordinat` gabungan juga diterima). Nama yang sudah
  ada diperbarui; baris rusak dilaporkan per nomor baris.
  **Ekspor CSV** menghasilkan format yang sama untuk diedit lalu
  diimpor ulang.
- Tile peta (Esri jalan/satelit) diambil browser
  langsung dan butuh internet di browser; tanpa internet daftar dan
  kartu ODP tetap berfungsi. Sistem dan privasinya:
  [DESIGN.md](DESIGN.md) bagian Peta ODP.
- **OLT asal**: tiap ODP punya kolom **OLT** + **PON port OLT**
  (mis. `OLT-ZTE-1`, `1/2/3`). TR-069/CWMP tidak memberi tahu OLT/PON
  port asal ONU, jadi ACS tidak bisa mendeteksinya otomatis dari
  Inform — operator mengisinya sekali per ODP (form ODP, saran dari
  nilai yang sudah dipakai, atau kolom `olt,pon_port` di CSV ODP /
  CSV penugasan) dan semua pelanggan di bawahnya ikut tahu. Tampil di
  kartu ODP, detail device, kolom + filter OLT di daftar perangkat,
  filter + ringkasan per OLT di menu Peta ODP, dan konteks hasil
  pencarian. Deteksi otomatis dari NMS/OLT (SNMP/Telnet) adalah
  pekerjaan terpisah di [ROADMAP.md](ROADMAP.md), bukan klaim sekarang.
- **Assign massal** (ratusan pelanggan, tiga jalur — semuanya
  pratinjau dulu, laporan per baris, bentrok dilewati tidak ditimpa,
  maksimal 2.000 baris/device per batch, satu transaksi):
  1. **CSV penugasan** (tombol *Assign Massal*): unduh *daftar belum
     terpasang* (serial, SSID, username PPPoE, MAC, status), isi kolom
     `odp` + `port` di spreadsheet (port kosong = port kosong
     pertama), impor balik. Kunci device: `serial`, atau
     `username_pppoe`, atau `mac` (MAC WAN ONU). Template kosong juga
     bisa diunduh. Pratinjau menunjukkan berapa siap, bentrok, device/
     ODP tidak ditemukan, melebihi kapasitas; eksekusi hanya baris
     valid dan laporan hasilnya bisa diunduh sebagai CSV.
  2. **Centang banyak**: di kartu ODP (*Isi Port Kosong / Assign
     Massal*) pilih device belum terpasang dengan pencarian/filter —
     port otomatis berurutan, urutan bisa digeser; atau di daftar
     perangkat centang banyak device → *Tugaskan ke ODP*.
  3. **Isi port kosong**: tombol memilih device belum terpasang
     sejumlah port kosong dari urutan daftar yang sedang dilihat —
     tanpa tebakan lokasi pelanggan.
- **Pencarian di peta**: kotak cari menemukan ODP (nama/alamat/OLT)
  dan pelanggan ter-assign (serial/SSID/username PPPoE) dari data
  server sendiri — murni lokal, tanpa internet. Klik hasil ODP:
  peta terbang ke titiknya; klik pelanggan: terbang ke ODP-nya dan
  port-nya disorot. Panah + Enter memilih saran, Esc menutup. Saran
  **nama tempat** untuk menaruh ODP baru diambil dari Nominatim
  (OpenStreetMap, tanpa API key, di-debounce): hanya teks tempat
  yang diketik yang dikirim ke sana, tanpa data pelanggan.
