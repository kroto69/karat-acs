# Roadmap Karat ACS

Status sekarang, prioritas berikutnya berurutan, dan yang sengaja tidak
dibangun. Tanpa janji tanggal — urutan digerakkan bukti, bukan kalender.

## Status sekarang (2026-12-17)

- Versi `0.1.0`, **publik di [kroto69/karat-acs](https://github.com/kroto69/karat-acs)**
  sejak 2026-12-17. Nama tampilan Karat ACS; nama paket/binary
  internal tetap `satset-acs` sampai ada keputusan menggantinya.
- Core ACS TR-069/CWMP satu binary Rust + SQLite WAL: CWMP :7547,
  NBI kompatibel GenieACS :7557, dashboard :5000.
- 26 profil vendor (2 generic + 24 vendor/alias), registry parameter
  data-driven, kustomisasi penuh dari dashboard tanpa bongkar kode.
- Refresh bertingkat core/standard/detail; core F670L 7 path per
  Periodic Inform. Load test simulator 1.500 F670L + 200 Huawei:
  error 0, RSS ±32 MB, ekstrapolasi CPU produksi ±0,01 core
  (lihat [CAPACITY.md](CAPACITY.md)).
- Virtual parameter ekspresi aman + Mode Panduan tanpa nulis rumus.
- Wizard Create WAN + daftar multi-WAN + edit/hapus + rollback
  (prioritas ZTE F670L; lihat [CUSTOMIZE.md](CUSTOMIZE.md) dan
  kelas bukti di [PATH-REFERENCES.md](PATH-REFERENCES.md)).
- Peta ODP (keputusan pemilik proyek 2026-12-16): titik ODP berwarna
  status, kartu port, assign device, impor/ekspor CSV; tile
  Esri jalan/satelit diambil browser langsung, Leaflet
  dimuat lazy hanya di menu peta (lihat [DESIGN.md](DESIGN.md)).
  Assign massal ratusan pelanggan (CSV penugasan berpratinjau,
  centang banyak, isi port kosong), kolom OLT + PON port per ODP
  yang diwarisi pelanggan, pencarian ODP/pelanggan lokal + saran
  nama tempat Nominatim.
- Tes 32/32 (20 unit + 12 integrasi), profil 26/26, fmt/clippy bersih.
- **Belum terverifikasi ONU live satu pun.** Semua path vendor adalah
  referensi bersitasi kelas A/B/C. UI mobile baru teruji viewport
  Playwright, belum Xiaomi 14 asli.

## Prioritas berikutnya (berurutan)

1. **Verifikasi live ZTE F670L asli** — model mayoritas fleet.
   Test Path optik/SSID/WAN, refresh tier, lalu Create WAN PPPoE
   satu unit non-pelanggan. Hasilnya memperbarui kelas bukti path
   F670L dari referensi menjadi terverifikasi.
2. **Verifikasi model berikutnya**: F660 → F609 → Huawei HG824H/A →
   GM220 → CData, memakai tree dump GenieACS per model bila ada.
   GM220/Global/F609 mapping publiknya nol — paling butuh dump asli.
3. **Create WAN live vendor lain** sesudah F670L terbukti:
   Huawei (service list `TR069` wajib), FiberHome (quirk AddObject
   "sukses tapi tidak tercipta" harus dibuktikan/dibantah di unit asli).
4. **Push publik** sesudah keputusan pemilik proyek (publik/privat/
   tahan tes ONU) dan scan secret bersih diulang pada isi final.
5. **Binary rilis** x86_64 + aarch64 (STB Armbian) siap unduh,
   checksum, dan catatan rilis. Sekarang build dari source.
6. **Panduan TLS/reverse proxy** (Caddy/Nginx) + contoh firewall,
   karena binary sengaja tidak terminasi TLS.
7. **STUN/UDP Connection Request** untuk ONU di belakang NAT ketat,
   bila kebutuhan lapangan terbukti.
8. **Uji Xiaomi 14 asli** untuk dashboard mobile.
9. **Integrasi OLT/NMS otomatis** (SNMP/Telnet) untuk mengisi OLT/PON
   port dan redaman dari sisi OLT — pekerjaan terpisah; sekarang OLT
   diisi operator per ODP karena TR-069 tidak membawanya.

## Sengaja tidak dibangun (keputusan scope)

Core + peta ODP adalah keputusan pemilik proyek, bukan kekurangan.
Peta ODP masuk scope 2026-12-16; sisanya tetap tidak dibangun:

- Billing, portal pelanggan.
- Telegram/WhatsApp/AI CS, integrasi MikroTik suite.
- Engine script bebas (JavaScript per device seperti GenieACS) —
  deklaratif + ekspresi aman saja, demi keamanan.
- TR-369/USP — ONU ISP Indonesia yang ditargetkan hanya TR-069.

Integrasi masa depan lewat webhook generik + NBI, bukan suite di dalam.

## Kriteria naik versi

- `0.1.x`: perbaikan dari verifikasi live, tanpa ubah kontrak API/NBI.
- `0.2.0`: minimal F670L + satu vendor lain terverifikasi live
  termasuk Create WAN, dan binary rilis tersedia.
- `1.0.0`: model mayoritas fleet terverifikasi live, push publik,
  dokumentasi instalasi/upgrade teruji dari nol di mesin bersih,
  dan tidak ada klaim fitur tanpa bukti di README.
