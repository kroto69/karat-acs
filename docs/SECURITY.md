# Keamanan — Checklist Sebelum Expose ke Publik

- [ ] Password admin pertama sudah disimpan & diganti dari dashboard (Users → Ganti Password).
- [ ] `auth.nbi_api_key` diisi, atau port 7557 dibatasi firewall/VPN. NBI tanpa key =
      siapa pun bisa mengendalikan ONU.
- [ ] Dashboard :5000 tidak dibuka ke internet tanpa reverse proxy HTTPS (Caddy/Nginx)
      + pembatasan IP bila bisa. Binary ini tidak terminasi TLS.
- [ ] `config.toml` permission 600; secret (API key, kredensial CPE/ConnectionRequest)
      hanya di config/env, tidak di-commit ke repo.
- [ ] Pertimbangkan `auth.cpe_username/password` agar hanya ONU sendiri yang bisa Inform,
      dan set kredensial yang sama di ONU.
- [ ] Kredensial ConnectionRequest per device jangan pakai default pabrik yang diketahui publik;
      aktifkan `sync_connection_request` dengan kredensial sendiri bila perlu.
- [ ] Webhook URL hanya ke endpoint yang dipercaya (payload berisi serial/RX device).
- [ ] Backup DB berkala (`--backup`), file backup diperlakukan sebagai secret
      (berisi hash password + parameter ONU termasuk password WiFi/WAN yang pernah di-set).
- [ ] Audit log dicek berkala (menu Audit & Fault).
- [ ] Firmware yang diupload diverifikasi sumbernya; ACS akan mendorongnya ke ONU apa adanya.

Yang sudah ditutup di kode: tidak ada password default publik, login rate-limit,
token sesi HMAC + expiry, bcrypt, security headers, CORS hanya dari config,
batas ukuran body CWMP, parser XML menolak DOCTYPE/ENTITY, prepared statements,
audit semua aksi admin/bulk/import.
