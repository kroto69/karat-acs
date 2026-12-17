# Gap Analysis — Dua Repo vs Satset ACS

Perbandingan dari README/kode yang dibaca 2026-12-15 (klaim, bukan uji live).
Lisensi kedua repo tidak dinyatakan (verifikasi 2026-12-15 malam: README keduanya
tidak menyebut MIT/lisensi, tidak ada LICENSE/field license yang terbukti —
lihat PATH-REFERENCES.md), jadi Satset ACS adalah implementasi orisinal
clean-room, bukan fork/copy; fakta path dipakai sebagai referensi bersitasi.

| Aspek | Yandi/Rust-ACS | alijayanet/TR069-RUST | Satset ACS |
|---|---|---|---|
| Scope | ACS + peta ODP | Suite ISP (billing, portal, peta ODP, Voice AI, Telegram, MPWA, MikroTik) | **Core + peta ODP** (peta masuk 2026-12-16 atas keputusan juragan); billing/portal/chat tetap di luar scope, integrasi via webhook+NBI |
| Dashboard | :15100, JWT/bcrypt | :5000, login opsional default bawaan | :5000, login wajib, password first-run acak, rate-limit, audit |
| NBI GenieACS | :7557, task download tidak terlihat | :7557 lengkap | :7557 lengkap termasuk download |
| Vendor profile | 1 file TOML gabungan | Profil bawaan per vendor | Registry DB + TOML per vendor, CRUD/clone/import/export/reset dari dashboard |
| Kustomisasi parameter | Edit file/kode | Terbatas UI | **Data-driven penuh**: add/delete/override/tombstone parameter, transform, test-path, custom action — tanpa bongkar kode |
| Anti-fault 9005 | Tidak terlihat jelas | Auto-learn diklaim | Belah batch + blacklist per device + alternatif berurutan + learned path |
| Bulk provisioning | Preset/provision | Form tanpa script | Deklaratif: ACS URL, superuser, periodic, NTP, connreq sync; filter + auto-apply |
| Install | Build sendiri, tanpa rilis | Binary jadi Armbian/x86_64, update 1-klik | Build sendiri + install.sh/systemd; binary aarch64 tidak diklaim ada |
| Lisensi | Tidak dinyatakan | Belum terverifikasi | MIT untuk kode ini |
| Import GenieACS | Importer MongoDB | Import 1-klik NBI | Import dari NBI lama (device+parameter) |
| Create WAN / multi-WAN | Klaim UI WAN (urutan CWMP tidak terbukti dari yang terbuka) | Multi-WAN CRUD + Add WAN di kode | Wizard + daftar multi-WAN, operasi berurutan + rollback + perlindungan TR069; belum ONU live |
| Virtual parameter | Klaim VP | Klaim VP | Ekspresi aman parser sendiri + Mode Panduan tanpa rumus |

## Masih terbuka (jujur)

- Verifikasi ONU live per model/firmware (path vendor masih referensi).
- Binary rilis aarch64/x86_64 siap unduh + update 1-klik (sekarang build dari source).
- TLS bawaan (sekarang reverse proxy).
- STUN/UDP Connection Request untuk ONU di belakang NAT ketat.
- Preset scripting bebas seperti GenieACS — sengaja tidak ada (keamanan); deklaratif saja.
