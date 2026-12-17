# Kontribusi SatSet ACS

Terima kasih sudah mau membantu. SatSet ACS adalah core ACS
TR-069/CWMP satu binary berbahasa Rust. Sebelum mengubah kode, baca
[docs/DESIGN.md](docs/DESIGN.md) untuk keputusan yang dikunci,
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) untuk peta modul, dan
[docs/ROADMAP.md](docs/ROADMAP.md) untuk prioritas. Indeks semua
dokumen: [docs/README.md](docs/README.md).

## Setup pengembangan

Kebutuhan utama:

- Rust stable dengan komponen `rustfmt` dan `clippy`.
- Python 3 untuk demo/load test.
- Playwright + Chromium hanya bila menjalankan demo screenshot.

Contoh fish shell:

```fish
cd ~/workspace/satset-acs
cargo build
cargo test
```

Menjalankan server lokal:

```fish
cargo build --release
./target/release/satset-acs --init-config config.toml
./target/release/satset-acs --config config.toml
```

Dashboard default di `http://127.0.0.1:5000`, CWMP di port 7547, dan
NBI di port 7557. Password admin pertama dicetak sekali di log bila
belum diatur lewat config/environment.

Simulator CPE:

```fish
cargo run --example sim_cpe -- --acs http://127.0.0.1:7547/ --vendor zte --listen 7548
# vendor simulator: zte | huawei | gm220 | custom
# --count 10 membuat 10 device; --manufacturer/--model untuk identitas custom
```

Demo multi-vendor dan screenshot:

```fish
python3 demo/run_demo.py
```

Load test default 1.500 F670L + 200 Huawei:

```fish
cargo build --release
python3 demo/load_test.py
```

Load test adalah alat ukur lokal dengan simulator, bukan bukti
perilaku ONU live atau latensi WAN.

## Perintah kualitas

Jalankan sebelum membuka PR:

```fish
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
./target/release/satset-acs --check-profiles profiles
```

Laporkan hasil tes sebagai angka, misalnya `30/30`, bukan hanya
“hijau”. Bila mengubah profil vendor, sertakan jumlah profil yang
lolos `--check-profiles`. Bila mengubah alur CWMP/dashboard, jalankan
smoke simulator dan sebutkan jumlah device yang online/ter-match.

## Konvensi kode

- Ikuti `rustfmt.toml`; jangan memformat ulang file yang tidak terkait.
- Nama fungsi/variabel memakai istilah domain yang jelas. Hindari nama
  satu huruf atau singkatan yang hanya dipahami penulisnya.
- Setiap modul utama punya doc comment `//!` yang menjelaskan
  tanggung jawab dan batasnya.
- Komentar menjelaskan keputusan non-obvious, jebakan CPE, keamanan,
  atau alasan skala. Jangan menulis komentar yang hanya mengulang kode.
- Handler dashboard masuk submodul domain di `src/admin/`; route saja
  yang didaftarkan di `src/admin/mod.rs`.
- Logika CWMP tidak diduplikasi di dashboard/NBI. Permukaan API
  mengantre payload task internal yang sama.
- Vendor/parameter adalah data registry. Hindari cabang khusus vendor
  di handler bila profil/parameter deklaratif bisa menyelesaikannya.
- Tidak ada `unwrap`/`expect` liar di jalur request. Tangani error
  dengan respons yang sesuai, fallback yang aman, atau propagasi error.
  `unwrap` di tes boleh bila kegagalannya memang harus menghentikan tes.
- Tidak ada TODO/FIXME tanpa konteks, pemilik masalah, dan kondisi
  selesai. Lebih baik buat issue dan tautkan.
- Perubahan perilaku, API, format config, skema DB, atau key parameter
  harus disebut eksplisit di PR dan `CHANGELOG.md`.
- Jangan commit database, config berisi secret, firmware, token,
  password, IP pelanggan, serial ONU asli, atau dump tree yang memuat
  kredensial.

## Konvensi commit

Gunakan pesan singkat yang menyebut area dan perubahan, misalnya:

```text
registry: tambah profil BDCOM dan sitasi path X_RTK
cwmp: cegah refresh periodic menimpa refresh lengkap
docs: jelaskan jalur menambah endpoint NBI
```

Satu commit sebaiknya satu perubahan logis. Refactor murni dipisah dari
perubahan perilaku agar mudah direview dan dibatalkan.

## Menambah profil vendor

Profil bawaan hanya ditambah bila ada bukti yang bisa disitasi atau
identitas match + relevansi pasar yang jelas. Jangan menambah profil
kosong demi jumlah.

Checklist profil:

1. Cari preset/provision/virtual parameter GenieACS, kode ACS, manual,
   forum operator, atau tree dump yang sudah disanitasi.
2. Catat manufacturer/OUI/model Inform, path optik/WAN/WLAN/hosts/admin,
   instance, datatype, satuan, dan perilaku fault.
3. Nilai kelas bukti di `docs/PATH-REFERENCES.md`:
   - **A**: lab/produksi dengan model dan firmware disebut.
   - **B**: preset/provision/kode produksi/docs tanpa firmware jelas.
   - **C**: tebakan generik/ekstrapolasi keluarga firmware.
4. Tulis profil sendiri di `profiles/<vendor>.toml`. Path string adalah
   fakta antarmuka, tetapi jangan menyalin file preset/profil pihak
   lain verbatim bila lisensinya tidak jelas.
5. Pilih `extends` yang tepat dan match sesempit mungkin. Uji tabrakan
   dengan vendor/model yang mirip.
6. Tambahkan hanya delta khas vendor. Gunakan override key sama dan
   tombstone `enabled=false` sesuai kebutuhan.
7. Jaga tier core ramping. F670L harus tetap 7 path pada Periodic
   Inform kecuali ada keputusan desain baru yang terdokumentasi.
8. Perbarui `docs/PATH-REFERENCES.md`, `docs/PROFILES.md`, dan
   `README.md` bila jumlah vendor berubah.
9. Tambahkan unit test match bila pola baru berisiko membajak vendor
   lain.
10. Jalankan `--check-profiles`, tes, dan smoke simulator.

Profil match/label harus jujur di `notes`: sebutkan path spesifik belum
terbukti dan jangan mengklaim mapping vendor sudah terverifikasi.
Kelas A/B berarti sudah ditest pihak lain, bukan terverifikasi pada
firmware semua operator.

## Mengubah parameter atau RPC

- Key parameter adalah kontrak data. Mengganti key lama memerlukan
  migrasi/kompatibilitas dan catatan changelog.
- Parameter writable harus mempertimbangkan atomisitas
  `SetParameterValues`, validasi, dan risiko password kosong.
- Path optik harus menyebut satuan dan alasan transform.
- RPC baru perlu builder/parser SOAP, dispatch task, penanganan
  respons/fault, permukaan API yang relevan, dan tes integrasi.
- Discovery `GetParameterNames` tetap default OFF. Jangan mengubahnya
  menjadi perilaku default tanpa diskusi skala dan keamanan.

## Mengubah UI

- UI adalah `web/index.html` vanilla JS/CSS yang di-embed ke binary.
- Escape data dari device/vendor sebelum masuk HTML.
- Jaga hash URL/back, breadcrumb, empty state, modal konfirmasi,
  validasi inline, dark mode, keyboard, dan bottom navigation mobile.
- Data dummy tidak boleh tampil sebagai data aplikasi.
- Uji viewport desktop dan mobile. Bila visual berubah, sertakan
  screenshot sebelum/sesudah dengan data simulator yang jelas.

## Checklist PR

- [ ] Scope perubahan jelas; refactor dan perubahan perilaku dipisah.
- [ ] `cargo fmt --all -- --check` lolos.
- [ ] `cargo clippy --all-targets -- -D warnings` lolos.
- [ ] `cargo test` lolos, hasil disebut X/Y.
- [ ] `cargo build --release` lolos bila perubahan menyentuh binary.
- [ ] `--check-profiles profiles` lolos bila profil berubah.
- [ ] Smoke simulator dijalankan bila match/CWMP/dashboard berubah.
- [ ] Dokumentasi diperbarui: README/ARCHITECTURE/CONFIG/CUSTOMIZE/
      PROFILES/PATH-REFERENCES/CAPACITY sesuai area.
- [ ] `CHANGELOG.md` diperbarui untuk perubahan yang terlihat pemakai.
- [ ] Tidak ada secret, data pelanggan, atau file hasil build ikut commit.
- [ ] Batas verifikasi disebut jujur: simulator, referensi pihak lain,
      atau ONU live model/firmware tertentu.

## Lisensi

Kontribusi ke proyek ini dilisensikan di bawah lisensi MIT yang sama
dengan proyek, lihat [LICENSE](LICENSE). Pastikan kode, profil, dan
dokumentasi yang Anda kirim memang berhak Anda lisensikan. Untuk
referensi eksternal, sitasi sumber dan jangan menyalin materi berhak
cipta melebihi yang diizinkan lisensinya.
