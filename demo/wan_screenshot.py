#!/usr/bin/env python3
"""Screenshot wizard Create WAN + daftar multi-WAN (v6) lawan simulator F670L.

Jalankan sesudah `cargo build --release --example sim_cpe`.
Alur: server + sim ZTE -> login -> detail -> tab WAN -> Muat Daftar WAN ->
wizard Buat WAN (isi PPPoE VLAN 100) -> konfirmasi -> hasil operasi.
"""
import json, os, shutil, subprocess, sys, time, urllib.request

ROOT = os.path.expanduser("~/workspace/satset-acs")
RUN = os.path.join(ROOT, "demo-run-wan")
OUT = os.path.expanduser("~/workspace/your_files/satset-acs-demo")
ADMIN, CWMP, NBI, SIMPORT = 15001, 17548, 17558, 17549
PASS = "DemoSatset123!"

os.environ["no_proxy"] = "127.0.0.1,localhost"
for k in ("http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"):
    os.environ.pop(k, None)

shutil.rmtree(RUN, ignore_errors=True)
os.makedirs(os.path.join(RUN, "firmware"), exist_ok=True)
os.makedirs(OUT, exist_ok=True)
cfg = f"""[server]
bind = "127.0.0.1"
cwmp_port = {CWMP}
nbi_port = {NBI}
admin_port = {ADMIN}
db_path = "{RUN}/demo.db"
profiles_dir = "{ROOT}/profiles"
firmware_dir = "{RUN}/firmware"
[auth]
admin_username = "admin"
"""
open(os.path.join(RUN, "config.toml"), "w").write(cfg)
env = dict(os.environ, ACS_ADMIN_PASSWORD=PASS)
server = subprocess.Popen(
    [os.path.join(ROOT, "target/release/satset-acs"), "--config", os.path.join(RUN, "config.toml")],
    cwd=ROOT, env=env, stdout=open(os.path.join(RUN, "server.log"), "w"),
    stderr=subprocess.STDOUT)
sim = None
try:
    for _ in range(50):
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{ADMIN}/healthz", timeout=5) as r:
                if "ok" in r.read().decode().lower():
                    break
        except Exception:
            time.sleep(0.2)
    else:
        sys.exit("server tidak naik; cek demo-run-wan/server.log")
    sim = subprocess.Popen(
        [os.path.join(ROOT, "target/release/examples/sim_cpe"),
         "--acs", f"http://127.0.0.1:{CWMP}/", "--vendor", "zte",
         "--listen", str(SIMPORT), "--seconds", "120"],
        stdout=open(os.path.join(RUN, "sim.log"), "w"), stderr=subprocess.STDOUT)
    time.sleep(4)

    sys.path.insert(0, os.path.expanduser("~/.local/lib/python3.12/site-packages"))
    from playwright.sync_api import sync_playwright
    shots = []
    def shot(page, name):
        page.screenshot(path=os.path.join(OUT, f"satset-acs-v6-{name}.png"))
        shots.append(name)
    with sync_playwright() as p:
        exe = os.path.expanduser("~/.cache/ms-playwright/chromium-1243/chrome-linux64/chrome")
        b = p.chromium.launch(executable_path=exe, args=["--no-sandbox"])
        page = b.new_page(viewport={"width": 1440, "height": 900})
        page.goto(f"http://127.0.0.1:{ADMIN}/")
        page.wait_for_selector("#li-user")
        page.fill("#li-user", "admin"); page.fill("#li-pass", PASS)
        page.click("#li-btn")
        page.wait_for_selector("#main-nav button")
        page.wait_for_timeout(1000)
        page.click("#main-nav button:has-text('Perangkat')")
        page.wait_for_timeout(1000)
        page.locator("#d-list tbody tr").first.click()
        page.wait_for_timeout(1000)
        page.click("#dev-tabs button:has-text('WAN')")
        page.wait_for_timeout(800)
        page.click("button:has-text('Muat Daftar WAN')")
        page.wait_for_timeout(4000)
        shot(page, "01-daftar-wan")
        page.click("button:has-text('Buat WAN Baru')")
        page.wait_for_selector("#wz-kind")
        page.fill("#wz-vlan", "100")
        page.fill("#wz-username", "pelanggan-baru@isp")
        page.fill("#wz-password", "rahasia123")
        page.check("input[name=wz-bind][value=LAN1]")
        page.check("input[name=wz-bind][value=SSID1]")
        page.wait_for_timeout(400)
        shot(page, "02-wizard-create-wan")
        page.click("#wz-ok")
        page.wait_for_selector("#m-ok")
        page.wait_for_timeout(300)
        shot(page, "03-konfirmasi-create-wan")
        page.click("#m-ok")
        page.wait_for_timeout(4500)
        shot(page, "04-hasil-operasi-wan")
        # mobile: daftar WAN + wizard
        mp = b.new_page(viewport={"width": 390, "height": 844})
        mp.goto(page.url)
        mp.wait_for_timeout(1200)
        if mp.locator("#li-user").count():
            mp.fill("#li-user", "admin"); mp.fill("#li-pass", PASS)
            mp.click("#li-btn")
            mp.wait_for_timeout(1500)
        mp.click("#dev-tabs button:has-text('WAN')")
        mp.wait_for_timeout(800)
        shot(mp, "05-mobile-daftar-wan")
        mp.click("button:has-text('Buat WAN Baru')")
        mp.wait_for_selector("#wz-kind")
        mp.wait_for_timeout(400)
        shot(mp, "06-mobile-wizard")
        b.close()
    print("screenshot v6:", ", ".join(shots))
finally:
    if sim:
        sim.terminate()
    server.terminate()
