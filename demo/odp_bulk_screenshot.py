#!/usr/bin/env python3
"""Screenshot v8: assign massal ODP + pencarian peta + OLT.

Data contoh dibuat lewat API + seed DB demo ini saja — bukan seed
produksi. Tile/Leaflet/Nominatim diteruskan lewat Python khusus
harness sandbox (Chromium gagal tunnel proxy ber-auth); di browser
operator jalur langsungnya standar.
"""
import json, os, shutil, sqlite3, subprocess, sys, time, urllib.parse, urllib.request

ROOT = os.path.expanduser("~/workspace/satset-acs")
RUN = os.path.join(ROOT, "demo-run-odp-bulk")
OUT = os.path.expanduser("~/workspace/your_files/satset-acs-demo")
ADMIN, CWMP, NBI = 15003, 17550, 17560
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
        sys.exit("server tidak naik; cek demo-run-odp-bulk/server.log")
    token = call("POST", "/api/login", {"username": "admin", "password": PASS})["token"]

    odps = [
        ("ODP-RMB-01", -6.9745, 110.4123, 16, "Jl. Pemuda, Rembang", "OLT-ZTE-1", "1/2/3"),
        ("ODP-RMB-02", -6.9801, 110.4201, 8, "Jl. Kartini, dekat pasar", "OLT-ZTE-1", "1/2/4"),
        ("ODP-RMB-03", -6.9680, 110.4050, 16, "Depan balai desa", "OLT-Hioso-2", "0/1"),
        ("ODP-RMB-04", -6.9850, 110.3980, 32, "Tiang simpang tiga", "", ""),
    ]
    ids = []
    for name, lat, lng, cap, addr, olt, pon in odps:
        r = call("POST", "/api/odp",
                 {"name": name, "latitude": lat, "longitude": lng, "capacity": cap,
                  "address": addr, "olt": olt, "pon_port": pon}, token)
        ids.append(r["id"])

    # 60 device contoh langsung di DB demo (bukan data produksi).
    db = sqlite3.connect(os.path.join(RUN, "demo.db"))
    for i in range(1, 61):
        dev = f"001122-DEMO{i:04}"
        db.execute(
            "INSERT INTO devices(id,manufacturer,model,serial,vendor_id,online,ssid,rx_dbm,wan_ip,last_inform)"
            " VALUES(?,?,?,?,?,1,?,?,?,?)",
            (dev, "ZTE", "F670L", f"DEMO{i:04}", "zte", f"Pelanggan-{i}",
             -29.4 if i == 3 else -23.5, f"100.64.1.{i}", int(time.time())))
        db.execute(
            "INSERT INTO params(device_id,path,value,vtype,updated_at) VALUES(?,"
            "'InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username',"
            "?, 'xsd:string', 1000)", (dev, f"pelanggan{i}@isp"))
    db.commit(); db.close()
    # 9 terpasang, sisanya belum (bahan assign massal).
    for i in range(1, 10):
        call("POST", f"/api/odp/{ids[i % 3]}/assign",
             {"device_id": f"001122-DEMO{i:04}", "port": i // 3 + 1}, token)

    sys.path.insert(0, os.path.expanduser("~/.local/lib/python3.12/site-packages"))
    from playwright.sync_api import sync_playwright
    shots = []
    def shot(page, name):
        page.screenshot(path=os.path.join(OUT, f"satset-acs-v8-{name}.png"))
        shots.append(name)
    with sync_playwright() as p:
        exe = os.path.expanduser("~/.cache/ms-playwright/chromium-1243/chrome-linux64/chrome")
        b = p.chromium.launch(executable_path=exe, args=["--no-sandbox"])
        ctx_kw = {"ignore_https_errors": True}
        if PROXY:
            u = urllib.parse.urlparse(PROXY)
            ctx_kw["proxy"] = {"server": f"{u.scheme}://{u.hostname}:{u.port}",
                               "username": u.username or "", "password": u.password or "",
                               "bypass": "127.0.0.1,localhost"}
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
                    print("gagal diteruskan:", url[:90], e)
                    cache[url] = (502, "text/plain", b"")
            status, ctype, body = cache[url]
            # Nominatim asli mengirim ACAO:*; harness harus menirunya
            # agar fetch() browser tidak diblokir CORS.
            route.fulfill(status=status, content_type=ctype, body=body,
                          headers={"Access-Control-Allow-Origin": "*"})
        def new_ctx(viewport):
            ctx = b.new_context(viewport=viewport, **ctx_kw)
            for pattern in ("https://unpkg.com/**", "https://server.arcgisonline.com/**",
                            "https://nominatim.openstreetmap.org/**"):
                ctx.route(pattern, fulfill)
            return ctx
        ctx = new_ctx({"width": 1440, "height": 900})
        page = ctx.new_page()
        page.goto(f"http://127.0.0.1:{ADMIN}/#/peta-odp")
        page.wait_for_selector("#li-user")
        page.fill("#li-user", "admin"); page.fill("#li-pass", PASS)
        page.click("#li-btn")
        page.wait_for_selector("#odp-list .odp-item")
        page.wait_for_timeout(5000)
        print("tile Esri termuat:", page.locator("#odp-map img.leaflet-tile-loaded").count())

        # 01: pencarian pelanggan lokal + saran.
        page.fill("#odp-q", "Pelanggan-7")
        page.wait_for_selector("#odp-suggest button")
        page.wait_for_timeout(600)
        print("saran pencarian:", page.locator("#odp-suggest").inner_text().replace("\n", " | ")[:220])
        shot(page, "01-pencarian-pelanggan")
        page.keyboard.press("Enter")
        page.wait_for_timeout(1200)
        hl = page.locator(".port.hl").count()
        print("port tersorot sesudah Enter:", hl)
        shot(page, "02-hasil-pencarian-port")

        # Geocoding nama tempat (Nominatim via harness).
        page.evaluate("window.scrollTo(0,0)")
        page.fill("#odp-q", "Lasem Rembang")
        page.wait_for_timeout(3500)
        sug = page.locator("#odp-suggest").inner_text() if page.locator("#odp-suggest button").count() else ""
        print("saran tempat:", sug.replace("\n", " | ")[:220] or "(tidak ada)")
        shot(page, "03-pencarian-tempat")
        page.keyboard.press("Escape")

        # 04: assign massal CSV pratinjau.
        page.click("button:has-text('Assign Massal')")
        page.wait_for_selector("#ob-text")
        rows = ["serial,odp,port"]
        rows += [f"DEMO{i:04},ODP-RMB-04," for i in range(10, 30)]
        rows += ["DEMO0001,ODP-RMB-04,1", "GAIB001,ODP-RMB-04,", "DEMO0030,ODP-GAIB,"]
        page.fill("#ob-text", "\n".join(rows))
        page.click("#ob-preview")
        page.wait_for_selector("#ob-report table")
        page.wait_for_timeout(500)
        print("pratinjau CSV:", page.locator("#ob-report .chips").inner_text().replace("\n", " "))
        shot(page, "04-assign-massal-csv-pratinjau")
        page.click("#ob-run")
        page.wait_for_timeout(1200)
        print("sesudah jalan:", page.locator("#ob-report .chips").inner_text().replace("\n", " "))
        shot(page, "05-assign-massal-csv-hasil")
        page.click("#ob-cancel")

        # 06: isi port kosong dari kartu ODP.
        page.click("#odp-list .odp-item >> nth=2")
        page.wait_for_timeout(600)
        page.locator("#odp-card").scroll_into_view_if_needed()
        page.click("#odp-card button:has-text('Isi Port Kosong')")
        page.wait_for_selector("#bp-list .pick-row")
        page.click("#bp-fill")
        page.wait_for_timeout(500)
        shot(page, "06-isi-port-kosong")
        page.click("#bp-preview")
        page.wait_for_selector("#bp-report table")
        page.wait_for_timeout(400)
        print("pratinjau isi port:", page.locator("#bp-report .chips").inner_text().replace("\n", " "))
        page.click("#bp-cancel")

        # 07: daftar perangkat centang banyak + kolom ODP/OLT.
        page.goto(f"http://127.0.0.1:{ADMIN}/#/perangkat")
        page.wait_for_selector(".dev-check")
        for i in range(3):
            page.locator(".dev-check").nth(i).check()
        page.wait_for_timeout(400)
        print("selbar:", page.locator("#d-selbar").inner_text().replace("\n", " "))
        shot(page, "07-perangkat-centang-massal")

        # Mobile: pencarian + assign massal.
        mctx = new_ctx({"width": 390, "height": 844})
        mp = mctx.new_page()
        mp.goto(f"http://127.0.0.1:{ADMIN}/#/peta-odp")
        mp.wait_for_timeout(1500)
        if mp.locator("#li-user").count():
            mp.fill("#li-user", "admin"); mp.fill("#li-pass", PASS)
            mp.click("#li-btn")
            mp.wait_for_timeout(1500)
        mp.wait_for_selector("#odp-list .odp-item")
        mp.wait_for_timeout(4000)
        mp.fill("#odp-q", "ODP-RMB-03")
        mp.wait_for_selector("#odp-suggest button")
        mp.wait_for_timeout(500)
        shot(mp, "08-mobile-pencarian")
        mp.keyboard.press("Escape")
        mp.click("button:has-text('Assign Massal')")
        mp.wait_for_selector("#ob-text")
        mp.fill("#ob-text", "serial,odp,port\nDEMO0040,ODP-RMB-04,\nDEMO0041,ODP-RMB-04,\n")
        mp.click("#ob-preview")
        mp.wait_for_selector("#ob-report table")
        mp.wait_for_timeout(400)
        shot(mp, "09-mobile-assign-massal")
        b.close()
    print("screenshot v8:", ", ".join(shots))
finally:
    server.terminate()
