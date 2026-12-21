# Desain Karat ACS

Keputusan desain produk dan teknis, dibedakan antara yang **dikunci
pemilik proyek** dan **pilihan implementasi** yang bisa berubah bila
bukti lapangan berkata lain.

## Dikunci pemilik proyek

- **Nama tampilan Karat ACS**, repo publik kroto69/karat-acs sejak
  2026-12-17; nama paket/binary internal tetap `satset-acs`
  sampai pemilik proyek memutuskan menggantinya.

- **Core + peta ODP.** ACS murni, ditambah peta ODP atas keputusan
  pemilik proyek 2026-12-16 ("Odp maps add juga bro sepertinya perlu");
  billing/portal/Telegram/WA/AI CS tetap di luar scope. Integrasi
  lewat webhook + NBI.
- **All vendor.** Semua vendor ONU Indonesia didukung lewat profil,
  model tak dikenal jatuh ke generic TR-098/TR-181, tidak gagal total.
- **Kustomisasi tanpa bongkar kode.** Add/delete parameter, add vendor,
  periodic/tuning skala, virtual parameter — semua dari dashboard/API/
  file profil, berlaku tanpa restart.
- **Implementasi sendiri.** Bukan edit/copy repo Fajriyandi/AliJayaNet.
  Lisensi MIT kedua repo **tidak terbukti** (README tanpa lisensi,
  tidak ada LICENSE/field license saat diverifikasi 2026-12-15);
  dari mereka hanya fakta path/urutan sebagai referensi bersitasi.
  Kode SatSet ACS sendiri MIT.
- **UI Sakuga** (keputusan pemilik proyek 2026-12-19, menggantikan
  Glacier/Navy/Lemon 2026-12-17): palet langit `#BFE3FF`, peach
  `#FCD7B6`, biru `#2B7DE9`, merah `#FF4D5A`, tinta `#2E3A59`; button
  flat solid tanpa gradient, border tegas + bayangan keras offset,
  list ONU tanpa strip warna, satu kolom perangkat+vendor/model,
  detail ringkas lima kartu + meter optik gauge, menu Pengaturan,
  tema tombol ikon kecil Auto/Terang/Gelap. Animasi hanya
  sakuga-vfx (finktheartist, MIT): CTA, toast sesudah apply, modal,
  refresh, gauge/count-up; pindah menu tanpa animasi; auto-refresh
  tidak memicu FX; reduced-motion dihormati.
- **Kode rapi untuk dikembangkan orang lain**: modul per domain,
  parameter adalah data bukan hardcode, dokumentasi mengikuti kode.
- **Prioritas fleet nyata**: mayoritas ZTE F670L, target 2.000 ONU,
  VPS 2 core / 6 GB. Jalur F670L tidak dikorbankan demi vendor lain.

## Pilihan implementasi (bisa berubah dengan bukti)

### Parameter deklaratif, bukan kode

Vendor dan parameter adalah data di registry SQLite, di-seed dari
`profiles/*.toml`. Path template `{i}`, alternatif berurutan, tier,
transform tertutup, writable, validasi — semua kolom data. Override
per vendor menimpa generic per key; disable warisan = tombstone.
Sesudah seed, database sumber kebenaran runtime; profil baru masuk
lewat Reload Profil.

### Refresh bertingkat

Periodic Inform hanya tier **core** (F670L 7 path, 1 RPC). Tier
**standard** (total 39 path) saat boot/manual/berkala 6 jam.
Tier **detail** (total 165 path sejak WiFi 5 SSID + hosts 16 klien masuk)
hanya Refresh Lengkap eksplisit. Parameter WAN write tier detail
agar tidak membebani refresh rutin. Angka: [CAPACITY.md](CAPACITY.md).

### Anti-fault 9005

Batch Get yang fault dibelah dua; item tunggal diblacklist per device
dan alternatif berikutnya dicoba; path yang jalan diingat (learned).
Satu path buruk tidak menggagalkan refresh selamanya. Pengecualian:
operasi WAN menangani fault-nya sendiri (probe instance tidak ada
bukan path buruk) agar blacklist tidak terpolusi.

### Operasi WAN berurutan

Create WAN adalah operasi terencana di tabel `wan_operations`, bukan
task lepas: AddObject → tangkap InstanceNumber → Set batch dengan
Enable mati → Enable terakhir → verifikasi baca balik. Gagal di
tengah = status `partial` + tawaran hapus WAN setengah jadi
(rollback), tidak ditinggal diam-diam. WAN pembawa TR069 dilindungi
konfirmasi eksplisit. Topologi default per vendor (ZTE koneksi di
WANConnectionDevice.1; Huawei/FiberHome WCD baru) dari referensi
kelas B — bisa berubah sesudah verifikasi live. Detail dan kelas
bukti: [PATH-REFERENCES.md](PATH-REFERENCES.md) bagian WAN write.

### Virtual parameter ekspresi aman

Parser+evaluator sendiri (`src/expr.rs`), tanpa eval/script bebas:
operator, ternary, fungsi tertutup, rujukan antar-VP dengan deteksi
siklus, batas ukuran/kedalaman. **Mode Panduan** di dashboard membuat
VP dari empat resep tanpa nulis rumus; rumus yang terbentuk selalu
terlihat. Bentuk lama `paths[]` tetap jalan.

### Keamanan

Login dashboard wajib, tidak ada password default publik (first-run
acak dicetak sekali), rate-limit login, audit log, token sesi HMAC,
bcrypt. NBI API key opsional tapi diperingatkan keras bila kosong
dan bind bukan localhost. Parser XML menolak DOCTYPE/ENTITY.
Tidak ada script bebas dari user. TLS di reverse proxy, bukan binary.
Checklist: [SECURITY.md](SECURITY.md).

### Peta ODP: ringan, tile dari browser

Keputusan teknologi: **Leaflet 1.9.4 dari CDN unpkg + tile Esri**
(World Street Map + World Imagery di `server.arcgisonline.com`;
tile langsung `tile.openstreetmap.org` tidak dipakai karena
kebijakan pemakaian OSMF memblokir aplikasi — terbukti 403 saat
diuji 2026-12-16 — dan CARTO basemaps kini watermark
"API KEY REQUIRED"), layer satelit **Esri World
Imagery** (`server.arcgisonline.com`) sebagai pilihan — keduanya tanpa
API key, atribusi tampil di peta (Tiles © Esri; satelit Esri/Maxar). Alasan tidak embed tile/library ke binary: tile satu kota
saja ratusan MB dan cepat basi; library peta ±150 KB tidak layak
membebani semua halaman.

Sistemnya: Leaflet dimuat **lazy hanya saat menu Peta ODP dibuka**;
browser mengambil tile gambar langsung dari penyedia per area+zoom
yang sedang dilihat dan meng-cache-nya — geser/zoom hanya mengambil
tile baru seperlunya. Tile **tidak lewat dan tidak disimpan server**.
Server hanya mengirim satu JSON daftar ODP + agregat + penghuni port
per buka halaman. Titik ODP digambar di atas tile dari data server
sendiri; marker ratusan ODP memakai satu canvas (`circleMarker`),
hanya ODP terpilih jadi penanda DOM yang bisa diseret — tanpa library
clustering berat.

Privasi: request tile hanya berisi koordinat area peta (z/x/y) yang
sedang dilihat operator. Nama ODP, device, serial, dan data pelanggan
tidak pernah dikirim ke penyedia tile — semua digambar lokal di
browser. Konsekuensi yang diterima: peta butuh internet **di browser
operator** (server/VPS boleh offline dari tile). Bila tile/library
gagal dimuat, halaman menampilkan pesan jujur dan daftar + kartu port
+ tambah/edit + impor CSV tetap berfungsi penuh.

Data ODP adalah data operasional lokal di SQLite (`odp` +
`devices.odp_id/odp_port`, indeks unik parsial satu port satu device).
Tidak ada seed ODP produksi; data contoh hanya di script demo.

### Satu binary, SQLite, UI embedded

Rust + Axum + Tokio, SQLite WAL satu file, dashboard vanilla JS satu
file di-embed. Tanpa Node/MongoDB. Trade-off: UI satu file besar
(±2.300 baris) dijaga dengan fungsi per halaman, bukan framework.

Assign massal dan OLT asal: penugasan ratusan pelanggan berjalan
sebagai batch terencana — pratinjau mensimulasikan okupansi port
baris demi baris, eksekusi merencanakan ulang di dalam satu transaksi
SQLite sehingga bentrok yang muncul sesudah pratinjau dilaporkan,
tidak menimpa penghuni. Batas 2.000 baris per batch. OLT/PON port
adalah data operator per ODP, bukan deteksi: TR-069/CWMP tidak
membawa identitas OLT/PON port asal ONU, jadi ACS tidak mengklaim
tahu otomatis; device mewarisi dari ODP-nya. Pencarian ODP/pelanggan
murni lokal (endpoint kecil, LIKE + batas hasil — cukup untuk
ratusan ODP/2.000 device, tanpa mesin pencari); satu-satunya teks
yang keluar adalah query nama tempat ke Nominatim saat user mencari
tempat, di-debounce 650 ms dan minimal 3 huruf sesuai kebijakan
pakainya, tanpa data pelanggan.

## Prinsip UX

- Bahasa Indonesia awam; istilah teknis dijelaskan saat pertama muncul.
- Navigasi jelas: hash URL mempertahankan filter/back, breadcrumb,
  empty state beraksi, modal konfirmasi untuk aksi berbahaya dengan
  fokus awal di Batal, validasi inline, toast error.
- Mobile: bottom navigation melayang, daftar jadi kartu, target
  sentuh ±40px. Belum teruji perangkat asli (lihat ROADMAP).
- Data dummy tidak pernah tampil sebagai data aplikasi.
