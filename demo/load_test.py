#!/usr/bin/env python3
"""Load test SatSet ACS — skenario juragan: 1.500 ZTE F670L + 200 Huawei.

Server dijalankan terpisah oleh script ini dengan taskset -c 0,1 (2 CPU,
meniru VPS juragan 2 core/6 GB). Fase:
  1. Registrasi 1.700 device (sesi pertama = tier standard).
  2. Periodic tier core semua device, laju dipadatkan (dilaporkan apa adanya;
     laju produksi 1.700/300 = 5,67 Inform/detik).
  3. Burst thundering herd 500 Inform serempak.
  4. Ukur byte sesi full (detail 62 path) untuk pembanding pola lama.

Pakai: python3 demo/load_test.py [--binary target/release/satset-acs]
Hasil JSON dicetak + disimpan ke /tmp/satset-loadtest.json
"""
import argparse, json, os, re, socket, subprocess, sys, tempfile, threading, time
import urllib.request
from concurrent.futures import ThreadPoolExecutor

CWMP = 17547; ADMIN = 15000; NBI = 17557
stats_lock = threading.Lock()
REQ = {"n": 0, "bytes_in": 0, "bytes_out": 0, "errors": 0}

def inform_xml(manuf, model, serial, event="2 PERIODIC"):
    return f"""<?xml version="1.0"?><soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<soap-env:Header><cwmp:ID>1</cwmp:ID></soap-env:Header><soap-env:Body><cwmp:Inform>
<DeviceId><Manufacturer>{manuf}</Manufacturer><OUI>001122</OUI><ProductClass>{model}</ProductClass><SerialNumber>{serial}</SerialNumber></DeviceId>
<Event><EventStruct><EventCode>{event}</EventCode></EventStruct></Event>
<ParameterList><ParameterValueStruct><Name>InternetGatewayDevice.ManagementServer.ConnectionRequestURL</Name><Value xsi:type="xsd:string">http://127.0.0.1:9/</Value></ParameterValueStruct>
<ParameterValueStruct><Name>InternetGatewayDevice.DeviceInfo.ModelName</Name><Value xsi:type="xsd:string">{model}</Value></ParameterValueStruct></ParameterList>
</cwmp:Inform></soap-env:Body></soap-env:Envelope>"""

def value_for(path, manuf, model, serial):
    if path.endswith(("RXPower", "RxPower", "OpticalPower")): return "-24.50"
    if path.endswith(("TXPower", "TxPower")): return "2.59"
    if path.endswith("Manufacturer"): return manuf
    if path.endswith(("ModelName", "ProductClass")): return model
    if path.endswith("SerialNumber"): return serial
    if path.endswith(("UpTime", ".Uptime")): return "86400"
    if path.endswith("ConnectionRequestURL"): return "http://127.0.0.1:9/"
    if path.endswith("ExternalIPAddress"): return "100.64.1.23"
    if path.endswith("ConnectionStatus"): return "Connected"
    if path.endswith(".SSID"): return "WiFi-Load"
    if path.endswith((".Enable", ".Active")): return "1"
    return "0"

def respond(xml, manuf, model, serial):
    wrap = lambda b: (f'<?xml version="1.0"?><soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" '
        f'xmlns:cwmp="urn:dslforum-org:cwmp-1-0" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">'
        f'<soap-env:Header><cwmp:ID>1</cwmp:ID></soap-env:Header><soap-env:Body>{b}</soap-env:Body></soap-env:Envelope>')
    if "GetParameterValues" in xml and "Response" not in xml:
        paths = re.findall(r"<string>([^<]+)</string>", xml)
        items = "".join(f'<ParameterValueStruct><Name>{p}</Name><Value xsi:type="xsd:string">{value_for(p, manuf, model, serial)}</Value></ParameterValueStruct>' for p in paths)
        return wrap(f"<cwmp:GetParameterValuesResponse><ParameterList>{items}</ParameterList></cwmp:GetParameterValuesResponse>"), len(paths)
    if "SetParameterValues" in xml and "Response" not in xml:
        return wrap("<cwmp:SetParameterValuesResponse><Status>0</Status></cwmp:SetParameterValuesResponse>"), 0
    return "", 0

class Conn:
    """Satu koneksi HTTP keep-alive; hitung byte persis."""
    def __init__(self):
        self.sock = socket.create_connection(("127.0.0.1", CWMP), timeout=30)
        self.buf = b""; self.cookie = ""
        self.bytes_in = 0; self.bytes_out = 0; self.requests = 0
    def post(self, body):
        data = body.encode()
        head = (f"POST / HTTP/1.1\r\nHost: 127.0.0.1:{CWMP}\r\nContent-Type: text/xml\r\n"
                f"Content-Length: {len(data)}\r\n")
        if self.cookie: head += f"Cookie: ACSSESSION={self.cookie}\r\n"
        head += "\r\n"
        raw = head.encode() + data
        self.sock.sendall(raw); self.bytes_out += len(raw); self.requests += 1
        # baca header
        while b"\r\n\r\n" not in self.buf:
            chunk = self.sock.recv(65536)
            if not chunk: raise IOError("koneksi tertutup")
            self.buf += chunk; self.bytes_in += len(chunk)
        head_b, self.buf = self.buf.split(b"\r\n\r\n", 1)
        status = int(head_b.split(b" ")[1])
        m = re.search(rb"ACSSESSION=([^;\r\n]+)", head_b)
        if m: self.cookie = m.group(1).decode()
        clen = 0
        m = re.search(rb"(?i)content-length:\s*(\d+)", head_b)
        if m: clen = int(m.group(1))
        while len(self.buf) < clen:
            chunk = self.sock.recv(65536)
            if not chunk: break
            self.buf += chunk; self.bytes_in += len(chunk)
        body_b, self.buf = self.buf[:clen], self.buf[clen:]
        return status, body_b.decode(errors="replace")
    def close(self):
        try: self.sock.close()
        except OSError: pass

def session(dev, event="2 PERIODIC"):
    manuf, model, serial = dev
    t0 = time.perf_counter()
    c = Conn(); paths = 0; err = None
    try:
        status, _ = c.post(inform_xml(manuf, model, serial, event))
        if status >= 400: err = f"inform HTTP {status}"
        nxt = ""
        for _ in range(20):
            status, body = c.post(nxt)
            if status == 204 or not body.strip(): break
            if status >= 400: err = f"HTTP {status}"; break
            nxt, n = respond(body, manuf, model, serial); paths += n
            if not nxt: break
    except Exception as e:
        err = str(e)
    finally:
        c.close()
    dt = time.perf_counter() - t0
    with stats_lock:
        REQ["n"] += c.requests; REQ["bytes_in"] += c.bytes_in; REQ["bytes_out"] += c.bytes_out
        if err: REQ["errors"] += 1
    return {"latency": dt, "paths": paths, "bytes": c.bytes_in + c.bytes_out,
            "requests": c.requests, "error": err}

def run_phase(name, devices, concurrency, rate_per_sec=None, event="2 PERIODIC"):
    """Jalankan sesi semua device; rate = target mulai sesi/detik (stagger)."""
    results = []
    t0 = time.perf_counter()
    with ThreadPoolExecutor(max_workers=concurrency) as ex:
        futs = []
        for i, dev in enumerate(devices):
            if rate_per_sec:
                target = t0 + i / rate_per_sec
                delay = target - time.perf_counter()
                if delay > 0: time.sleep(delay)
            futs.append(ex.submit(session, dev, event))
        for f in futs: results.append(f.result())
    wall = time.perf_counter() - t0
    lat = sorted(r["latency"] for r in results)
    pct = lambda p: lat[min(len(lat) - 1, int(len(lat) * p))]
    out = {"phase": name, "sessions": len(results), "wall_secs": round(wall, 2),
           "sessions_per_sec": round(len(results) / wall, 1),
           "requests": sum(r["requests"] for r in results),
           "req_per_sec": round(sum(r["requests"] for r in results) / wall, 1),
           "paths_per_session_avg": round(sum(r["paths"] for r in results) / len(results), 1),
           "bytes_per_session_avg": round(sum(r["bytes"] for r in results) / len(results)),
           "latency_p50_ms": round(pct(0.50) * 1000, 1),
           "latency_p95_ms": round(pct(0.95) * 1000, 1),
           "latency_max_ms": round(lat[-1] * 1000, 1),
           "errors": sum(1 for r in results if r["error"])}
    print(json.dumps(out, ensure_ascii=False)); sys.stdout.flush()
    return out, results

class Sampler(threading.Thread):
    def __init__(self, pid):
        super().__init__(daemon=True); self.pid = pid; self.samples = []; self.stop_flag = False
    def read(self):
        with open(f"/proc/{self.pid}/stat") as f: parts = f.read().rsplit(") ", 1)[1].split()
        cpu_ticks = int(parts[11]) + int(parts[12])  # utime+stime
        rss_kb = 0
        with open(f"/proc/{self.pid}/status") as f:
            for line in f:
                if line.startswith("VmRSS:"): rss_kb = int(line.split()[1])
        write_bytes = 0
        try:
            with open(f"/proc/{self.pid}/io") as f:
                for line in f:
                    if line.startswith("wchar:"): write_bytes = int(line.split()[1])
        except OSError: pass
        return cpu_ticks, rss_kb, write_bytes
    def run(self):
        hz = os.sysconf("SC_CLK_TCK")
        prev = None
        while not self.stop_flag:
            try:
                ticks, rss, wb = self.read()
                now = time.time()
                if prev:
                    cores = (ticks - prev[0]) / hz / (now - prev[3])
                    self.samples.append({"t": now, "cores": cores, "rss_kb": rss, "write_bytes": wb})
                prev = (ticks, rss, wb, now)
            except (OSError, ValueError, IndexError):
                pass
            time.sleep(0.25)
    def summary(self, t_start, t_end):
        s = [x for x in self.samples if t_start <= x["t"] <= t_end]
        if not s: return {}
        return {"cpu_cores_avg": round(sum(x["cores"] for x in s) / len(s), 3),
                "cpu_cores_peak": round(max(x["cores"] for x in s), 3),
                "rss_mb_peak": round(max(x["rss_kb"] for x in s) / 1024, 1)}

def api(path, token=None, method="GET", body=None):
    req = urllib.request.Request(f"http://127.0.0.1:{ADMIN}{path}", method=method,
        data=json.dumps(body).encode() if body is not None else None,
        headers={"Content-Type": "application/json", **({"Authorization": f"Bearer {token}"} if token else {})})
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.loads(r.read() or b"{}")

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", default="target/release/satset-acs")
    ap.add_argument("--zte", type=int, default=1500)
    ap.add_argument("--huawei", type=int, default=200)
    args = ap.parse_args()
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    binary = args.binary if os.path.isabs(args.binary) else os.path.join(root, args.binary)
    tmp = tempfile.mkdtemp(prefix="satset-load-")
    env = {**os.environ, "ACS_BIND": "127.0.0.1", "ACS_CWMP_PORT": str(CWMP),
           "ACS_ADMIN_PORT": str(ADMIN), "ACS_NBI_PORT": str(NBI),
           "ACS_DB_PATH": os.path.join(tmp, "load.db"),
           "ACS_PROFILES_DIR": os.path.join(root, "profiles"),
           "ACS_FIRMWARE_DIR": os.path.join(tmp, "firmware"),
           "ACS_ADMIN_PASSWORD": "load-test-123"}
    # Batasi server ke 2 CPU: meniru VPS juragan 2 core.
    proc = subprocess.Popen(["taskset", "-c", "0,1", binary, "--config", os.path.join(tmp, "none.toml")],
                            env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(100):
            try:
                api("/api/stats"); break
            except Exception: time.sleep(0.2)
        token = api("/api/login", method="POST",
                    body={"username": "admin", "password": "load-test-123"})["token"]
        sampler = Sampler(proc.pid); sampler.start()
        time.sleep(1.0)
        _, rss_idle, _ = sampler.read()
        devices = ([("ZTE", "F670L", f"ZTEGC{i:06d}") for i in range(args.zte)] +
                   [("Huawei", "HG8245H", f"HWTC{i:06d}") for i in range(args.huawei)])
        total = len(devices)
        report = {"devices": total, "zte": args.zte, "huawei": args.huawei,
                  "server_cpu_limit": "taskset 2 CPU", "rss_idle_mb": round(rss_idle / 1024, 1),
                  "production_inform_per_sec": round(total / 300, 2)}
        # Fase 1: registrasi (standard), stagger 100 sesi/detik
        t0 = time.time()
        report["register"], _ = run_phase("registrasi-standard", devices, 64, rate_per_sec=100)
        report["register"].update(sampler.summary(t0, time.time()))
        # Fase 2: periodic core, 85 sesi/detik = 15x laju produksi 5,67/detik
        t0 = time.time()
        report["periodic_core"], core_res = run_phase("periodic-core-15x", devices, 64, rate_per_sec=85)
        report["periodic_core"].update(sampler.summary(t0, time.time()))
        # Fase 3: burst 500 serempak
        t0 = time.time()
        report["burst500"], _ = run_phase("burst-500", devices[:500], 500)
        report["burst500"].update(sampler.summary(t0, time.time()))
        # Fase 4: byte sesi full/detail (pembanding pola lama) pada 10 device ZTE
        devs = api("/api/devices?limit=10&vendor=zte", token)["items"]
        for d in devs:
            api(f"/api/devices/{d['_id']}/refresh?mode=detail", token, method="POST", body={})
        detail_devs = [("ZTE", "F670L", d["serial"]) for d in devs]
        _, detail_res = run_phase("detail-full-10", detail_devs, 10)
        stats = api("/api/stats", token)
        report["registered_total"] = stats["total"]
        report["by_vendor"] = stats["by_vendor"]
        report["faults"] = stats["faults"]
        _, rss_end, write_bytes = sampler.read()
        report["rss_after_mb"] = round(rss_end / 1024, 1)
        report["rss_pct_of_6gb"] = round(rss_end / 1024 / 6144 * 100, 2)
        report["disk_write_mb_total"] = round(write_bytes / 1048576, 1)
        import sqlite3
        try:
            con = sqlite3.connect(os.path.join(tmp, "load.db"), timeout=10)
            con.execute("PRAGMA wal_checkpoint(TRUNCATE)"); con.execute("VACUUM"); con.close()
        except Exception: pass
        db_size = sum(os.path.getsize(os.path.join(tmp, f)) for f in os.listdir(tmp)
                      if f.startswith("load.db"))
        report["db_mb"] = round(db_size / 1048576, 2)
        core_bytes = report["periodic_core"]["bytes_per_session_avg"]
        full_bytes = round(sum(r["bytes"] for r in detail_res) / len(detail_res))
        report["compare_old_vs_new"] = {
            "old_full_62path_60s": {"req_per_sec": round(total / 60 * 4, 1),
                "bytes_per_session": full_bytes, "byte_per_sec": round(full_bytes * total / 60)},
            "new_core_7path_300s": {"req_per_sec": round(total / 300 * 3, 1),
                "bytes_per_session": core_bytes, "byte_per_sec": round(core_bytes * total / 300)},
        }
        sampler.stop_flag = True
        print(json.dumps(report, indent=1, ensure_ascii=False))
        with open("/tmp/satset-loadtest.json", "w") as f: json.dump(report, f, indent=1)
    finally:
        proc.terminate()
        try: proc.wait(timeout=5)
        except subprocess.TimeoutExpired: proc.kill()

if __name__ == "__main__":
    main()
