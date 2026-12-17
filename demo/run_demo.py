#!/usr/bin/env python3
"""Demo SatSet ACS: jalankan server + simulator multi-vendor, screenshot dashboard."""
import json, os, shutil, subprocess, sys, time, urllib.request

ROOT = os.path.expanduser("~/workspace/satset-acs")
RUN = os.path.join(ROOT, "demo-run")
OUT = os.path.expanduser("~/workspace/your_files/satset-acs-demo")
ADMIN, CWMP, NBI = 15000, 17547, 17557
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
[branding]
app_name = "Satset ACS"
accent_color = "#E63946"
"""
open(os.path.join(RUN, "config.toml"), "w").write(cfg)

env = dict(os.environ, ACS_ADMIN_PASSWORD=PASS)
server = subprocess.Popen(
    [os.path.join(ROOT, "target/release/satset-acs"), "--config", os.path.join(RUN, "config.toml")],
    cwd=ROOT, env=env, stdout=open(os.path.join(RUN, "server.log"), "w"),
    stderr=subprocess.STDOUT)

def get(url):
    with urllib.request.urlopen(url, timeout=5) as r:
        return r.read().decode()

try:
    for _ in range(50):
        try:
            if "ok" in get(f"http://127.0.0.1:{ADMIN}/healthz").lower():
                break
        except Exception:
            time.sleep(0.2)
    else:
        sys.exit("server tidak naik; cek demo-run/server.log")
    print("server OK")

    sim = os.path.join(ROOT, "target/debug/examples/sim_cpe")
    jobs = [("zte", 4, 17548), ("huawei", 2, 17549), ("gm220", 2, 17550), ("custom", 1, 17551)]
    procs = []
    for vendor, count, port in jobs:
        procs.append(subprocess.Popen(
            [sim, "--acs", f"http://127.0.0.1:{CWMP}/", "--vendor", vendor,
             "--count", str(count), "--listen", str(port), "--seconds", "25"],
            stdout=open(os.path.join(RUN, f"sim-{vendor}.log"), "w"), stderr=subprocess.STDOUT))
    time.sleep(6)
    devices = json.loads(get(f"http://127.0.0.1:{NBI}/devices"))
    print(f"NBI /devices: {len(devices)} device")
    for d in devices:
        print(" -", d.get("_id"), "|", d.get("_deviceId", {}).get("_ProductClass", ""))

    sys.path.insert(0, os.path.expanduser("~/.local/lib/python3.12/site-packages"))
    from playwright.sync_api import sync_playwright
    shots, flow = [], []
    def shot(page, name):
        page.screenshot(path=os.path.join(OUT, f"satset-acs-v3-{name}.png")); shots.append(name)
    with sync_playwright() as p:
        exe = os.path.expanduser("~/.cache/ms-playwright/chromium-1243/chrome-linux64/chrome")
        b = p.chromium.launch(executable_path=exe, args=["--no-sandbox"])
        page = b.new_page(viewport={"width": 1440, "height": 900})
        page.goto(f"http://127.0.0.1:{ADMIN}/")
        page.wait_for_selector("#li-user")
        shot(page, "01-login")
        page.fill("#li-user", "admin"); page.fill("#li-pass", PASS)
        page.click("#li-btn")
        page.wait_for_selector("#main-nav button")
        page.wait_for_timeout(1200)
        shot(page, "02-dashboard")
        # alur: klik tile kritis -> daftar terfilter (0 hasil, empty state + chip)
        page.click(".tile.butter")
        page.wait_for_timeout(900)
        flow.append("tile kritis -> " + page.url.split("#")[-1])
        shot(page, "03-filter-kosong")
        page.click("button:has-text('Reset filter')")
        page.wait_for_timeout(900)
        flow.append("reset filter -> " + page.locator("#d-chips").inner_text().replace("\n", " ")[:60])
        shot(page, "04-perangkat")
        # filter vendor zte lalu detail, back harus mempertahankan filter
        page.select_option("#d-vendor", "zte")
        page.wait_for_timeout(800)
        page.locator("#d-list tbody tr").first.click()
        page.wait_for_timeout(1200)
        flow.append("detail hash -> " + page.url.split("#")[-1])
        shot(page, "05-detail")
        # modal factory reset: buka saja, batal
        page.click("button:has-text('Factory Reset')")
        page.wait_for_selector(".modal")
        shot(page, "06-modal-factory-reset")
        page.click("#m-cancel")
        page.wait_for_timeout(300)
        flow.append("modal factory reset dibatalkan, modal tertutup: " + str(page.locator(".modal").count() == 0))
        # refresh di detail: tetap di detail (hash)
        page.reload()
        page.wait_for_timeout(1500)
        flow.append("sesudah reload tetap di: " + page.locator("#crumb").inner_text())
        # back browser -> daftar dengan filter vendor utuh
        page.go_back()
        page.wait_for_timeout(1000)
        flow.append("back -> vendor filter=" + page.input_value("#d-vendor") +
                    " chips=" + page.locator("#d-chips").inner_text().replace("\n", " ")[:70])
        # ACS > vendor & parameter > parameter zte > form validasi kosong
        page.click("#main-nav button:has-text('ACS')")
        page.wait_for_timeout(900)
        shot(page, "07-vendor-parameter")
        zrow = page.query_selector("tr:has(td.mono:text-is('zte'))")
        btn = zrow.query_selector("button:has-text('Parameter')") if zrow else None
        if btn:
            btn.click(); page.wait_for_timeout(1100)
            shot(page, "08-parameter-zte")
            page.click("button:has-text('Tambah Parameter')")
            page.wait_for_timeout(500)
            page.click("button:has-text('Simpan Parameter')")
            page.wait_for_timeout(500)
            flow.append("validasi form parameter kosong: " +
                        page.locator("#pf-key-err").inner_text() + " | " +
                        page.locator("#pf-path-err").inner_text())
            shot(page, "09-form-validasi")
            # modal hapus parameter: batal
            page.locator("button:has-text('Hapus')").first.click()
            page.wait_for_selector(".modal")
            page.click("#m-cancel")
            page.wait_for_timeout(300)
            flow.append("modal hapus dibatalkan: " + str(page.locator(".modal").count() == 0))
        page.click("#main-nav button:has-text('Pengaturan')")
        page.wait_for_timeout(1100)
        shot(page, "10-pengaturan")
        page.click("#main-nav button:has-text('Impor')")
        page.wait_for_timeout(900)
        shot(page, "11-impor")
        # mobile: dashboard + perangkat (bottom nav + kartu)
        page.set_viewport_size({"width": 390, "height": 844})
        page.click("#bottom-nav button:has-text('Dashboard')")
        page.wait_for_timeout(1000)
        shot(page, "12-mobile-dashboard")
        page.click("#bottom-nav button:has-text('Perangkat')")
        page.wait_for_timeout(1100)
        shot(page, "13-mobile-perangkat")
        # dark mode desktop
        page.set_viewport_size({"width": 1440, "height": 900})
        page.click("#theme-btn")
        page.click("#main-nav button:has-text('Dashboard')")
        page.wait_for_timeout(1000)
        shot(page, "14-dashboard-dark")
        page.click("#theme-btn")
        b.close()
    print("screenshot v3:", ", ".join(shots))
    print("ALUR:")
    for f in flow:
        print(" -", f)
    for pr in procs:
        pr.terminate()
finally:
    server.terminate()
    try:
        server.wait(timeout=5)
    except Exception:
        server.kill()
print("demo selesai, server dimatikan")
