#!/usr/bin/env bash
# Install Satset ACS di Debian/Ubuntu (termasuk Armbian aarch64): build dari source.
set -euo pipefail
PREFIX="${PREFIX:-/opt/satset-acs}"
echo "==> Install ke $PREFIX"
if ! command -v cargo >/dev/null 2>&1; then
  echo "==> Rust belum ada, install via rustup…"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
  export PATH="$HOME/.cargo/bin:$PATH"
fi
echo "==> Build release (bisa beberapa menit di STB)…"
cargo build --release
sudo mkdir -p "$PREFIX/profiles" "$PREFIX/firmware"
sudo cp target/release/satset-acs "$PREFIX/"
sudo cp -r profiles/. "$PREFIX/profiles/"
if [ ! -f "$PREFIX/config.toml" ]; then
  sudo cp config.example.toml "$PREFIX/config.toml"
  sudo chmod 600 "$PREFIX/config.toml"
fi
id -u acs >/dev/null 2>&1 || sudo useradd --system --home "$PREFIX" --shell /usr/sbin/nologin acs
sudo chown -R acs:acs "$PREFIX"
sudo cp deploy/satset-acs.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now satset-acs
if command -v ufw >/dev/null 2>&1; then
  sudo ufw allow 7547/tcp; sudo ufw allow 7557/tcp; sudo ufw allow 5000/tcp
fi
echo "==> Selesai. Dashboard http://<IP-SERVER>:5000"
echo "    Password admin pertama ada di log: sudo journalctl -u satset-acs | grep -A2 'Admin pertama'"
