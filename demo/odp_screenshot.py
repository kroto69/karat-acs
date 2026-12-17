#!/usr/bin/env python3
"""Screenshot Peta ODP (v7) lawan simulator.

Jalankan sesudah `cargo build --release --example sim_cpe`.
Data ODP contoh dibuat lewat API demo ini saja — bukan seed produksi.
Satu device di DB demo ditandai RX kritis dan satu offline agar warna
status peta terlihat; itu manipulasi data demo, bukan data aplikasi.
Tile Esri diambil browser langsung di pemakaian nyata. Di
sandbox ini Chromium gagal tunnel proxy ber-auth, jadi script
meneruskan request Leaflet/tile lewat Python (route fulfillment)
khusus demo — UI peta tetap dirender Leaflet asli.
"""
import json, os, shutil, sqlite3, subprocess, sys, time, urllib.parse, urllib.request

ROOT = os.path.expanduser("~/workspace/satset-acs")
RUN = os.path.join(ROOT, "demo-run-odp")
OUT = os.path.expanduser("~/workspace/your_files/satset-acs-demo")
ADMIN, CWMP, NBI = 15002, 17549, 17559
PASS = "DemoSatset123!"
PROXY = os.environ.get("https_proxy") or os.environ.get("HTTPS_PROXY")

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
sims = []

def call(method, path, body=None, token=None):
    req = urllib.request.Request(
        f"http://127.0.0.1:{ADMIN}{path}", method=method,
        data=json.dumps(body).encode() if body is not None else None,
        headers={"Content-Type": "application/json",
                 **({"Authorization": f"Bearer {token}"} if token else {})})
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.loads(r.read().decode() or "{}")

try:
    for _ in range(50):
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{ADMIN}/healthz", timeout=5) as r:
                if "ok" in r.read().decode().lower():
                    break
        except Exception:
            time.sleep(0.2)
    else:
        sys.exit("server tidak naik; cek demo-run-odp/server.log")
    for vendor, count, port in [("zte", 4, 17560), ("huawei", 2, 17561)]:
        sims.append(subprocess.Popen(
            [os.path.join(ROOT, "target/release/examples/sim_cpe"),
             "--acs", f"http://127.0.0.1:{CWMP}/", "--vendor", vendor,
             "--count", str(count), "--listen", str(port), "--seconds", "180"],
            stdout=open(os.path.join(RUN, f"sim-{vendor}.log"), "w"),
            stderr=subprocess.STDOUT))
    time.sleep(6)
    token = call("POST", "/api/login", {"username": "admin", "password": PASS})["token"]
    devices = call("GET", "/api/devices?limit=20", token=token)["items"]
    print(f"device simulator: {len(devices)}")
    # ODP contoh sekitar Rembang (kota juragan), koordinat ilustrasi demo.
    odps = [
        ("ODP-RMB-01", -6.9745, 110.4123, 16, "Jl. Pemuda, Rembang"),
        ("ODP-RMB-02", -6.9801, 110.4201, 8, "Jl. Kartini, dekat pasar"),
        ("ODP-RMB-03", -6.9680, 110.4050, 16, "Depan balai desa"),
        ("ODP-RMB-04", -6.9850, 110.3980, 32, "Tiang simpang tiga"),
    ]
    ids = []
    for name, lat, lng, cap, addr in odps:
        r = call("POST", "/api/odp",
                 {"name": name, "latitude": lat, "longitude": lng,
                  "capacity": cap, "address": addr}, token)
        ids.append(r["id"])
    for i, dev in enumerate(devices[:6]):
        call("POST", f"/api/odp/{ids[i % 3]}/assign",
             {"device_id": dev["_id"], "port": i // 3 + 1}, token)
    # Warna status: satu RX kritis di ODP-01, satu offline di ODP-02.
    db = sqlite3.connect(os.path.join(RUN, "demo.db"))
    db.execute("UPDATE devices SET rx_dbm=-29.4 WHERE id=?", (devices[0]["_id"],))
    db.execute("UPDATE devices SET online=0 WHERE id=?", (devices[1]["_id"],))
    db.commit(); db.close()

    sys.path.insert(0, os.path.expanduser("~/.local/lib/python3.12/site-packages"))
    from playwright.sync_api import sync_playwright
    shots = []
    def shot(page, name):
        page.screenshot(path=os.path.join(OUT, f"satset-acs-v7-{name}.png"))
        shots.append(name)
    with sync_playwright() as p:
        exe = os.path.expanduser("~/.cache/ms-playwright/chromium-1243/chrome-linux64/chrome")
        b = p.chromium.launch(executable_path=exe, args=["--no-sandbox"])
        # Sandbox egress lewat proxy ber-auth + CA intercept: khusus demo ini.
        ctx_kw = {"ignore_https_errors": True}
        if PROXY:
            u = urllib.parse.urlparse(PROXY)
            ctx_kw["proxy"] = {"server": f"{u.scheme}://{u.hostname}:{u.port}",
                               "username": u.username or "", "password": u.password or "",
                               "bypass": "127.0.0.1,localhost"}
        ctx = b.new_context(viewport={"width": 1440, "height": 900}, **ctx_kw)
        # Chromium sandbox gagal tunnel proxy ber-auth (curl/Python bisa):
        # teruskan Leaflet + tile lewat Python, khusus harness demo ini.
        opener = urllib.request.build_opener(
            urllib.request.ProxyHandler({"https": PROXY, "http": PROXY}) if PROXY else {})
        cache = {}
        def fulfill(route):
            url = route.request.url
            if url not in cache:
                try:
                    req = urllib.request.Request(url, headers={"User-Agent": "SatSetACS-demo/0.1"})
                    with opener.open(req, timeout=20) as r:
                        cache[url] = (r.status, r.headers.get_content_type(), r.read())
                except Exception as e:
                    print("tile/library gagal diteruskan:", url[:90], e)
                    cache[url] = (502, "text/plain", b"")
            status, ctype, body = cache[url]
            route.fulfill(status=status, content_type=ctype, body=body)
        for pattern in ("https://unpkg.com/**", "https://server.arcgisonline.com/**"):
            ctx.route(pattern, fulfill)
        page = ctx.new_page()
        page.goto(f"http://127.0.0.1:{ADMIN}/#/peta-odp")
        page.wait_for_selector("#li-user")
        page.fill("#li-user", "admin"); page.fill("#li-pass", PASS)
        page.click("#li-btn")
        page.wait_for_selector("#odp-list .odp-item")
        page.wait_for_timeout(6000)  # beri tile kesempatan termuat
        tiles = page.locator("#odp-map img.leaflet-tile-loaded").count()
        print(f"tile Esri termuat: {tiles}")
        shot(page, "01-peta-odp")
        page.locator("#odp-card").scroll_into_view_if_needed()
        page.wait_for_timeout(500)
        shot(page, "02-kartu-port-odp")
        page.evaluate("window.scrollTo(0,0)")
        page.click("button:has-text('Impor CSV')")
        page.wait_for_selector("#oi-text")
        page.fill("#oi-text",
                  "nama,latitude,longitude,kapasitas,alamat,catatan\n"
                  "ODP-RMB-05,-6.9900,110.4300,1:16,\"Jl. Gajah Mada, Rembang\",baru\n"
                  "ODP-RUSAK,bukan-angka,110.4,16,,\n")
        page.click("#oi-ok")
        page.wait_for_timeout(1200)
        shot(page, "03-impor-csv-odp")
        page.click("#oi-cancel")
        page.click("#odp-list .odp-item >> nth=0")
        page.wait_for_timeout(600)
        page.locator("#odp-card button:has-text('Edit')").click()
        page.wait_for_selector("#of-name")
        page.wait_for_timeout(400)
        shot(page, "04-form-odp")
        page.click("#of-cancel")
        # mobile
        mctx = b.new_context(viewport={"width": 390, "height": 844}, **ctx_kw)
        for pattern in ("https://unpkg.com/**", "https://server.arcgisonline.com/**"):
            mctx.route(pattern, fulfill)
        mp = mctx.new_page()
        mp.goto(f"http://127.0.0.1:{ADMIN}/#/peta-odp")
        mp.wait_for_timeout(1500)
        if mp.locator("#li-user").count():
            mp.fill("#li-user", "admin"); mp.fill("#li-pass", PASS)
            mp.click("#li-btn")
            mp.wait_for_timeout(1500)
        mp.wait_for_selector("#odp-list .odp-item")
        mp.wait_for_timeout(5000)
        shot(mp, "05-mobile-peta-odp")
        mp.locator("#odp-card").scroll_into_view_if_needed()
        mp.wait_for_timeout(500)
        shot(mp, "06-mobile-kartu-odp")
        b.close()
    print("screenshot v7:", ", ".join(shots))
finally:
    for s in sims:
        s.terminate()
    server.terminate()
