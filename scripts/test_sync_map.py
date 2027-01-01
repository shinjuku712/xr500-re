import json, os, struct, subprocess, sys, tempfile, threading
from http.server import BaseHTTPRequestHandler, HTTPServer
sys.path.insert(0, os.path.dirname(__file__))
import sync_map

LAY = struct.pack(">HBBHHHHHHH", 1, 1, 0, 2, 2, 0, 0, 0, 0, 5) + b"\x40abcd"

class Cloud(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        base = f"http://127.0.0.1:{self.server.server_port}"
        if self.path == "/lay":
            body = LAY
        else:
            token = self.headers.get("access_token", "")
            want = sync_map.signature("s", "i", token, self.headers["t"], self.path)
            assert self.headers["sign"] == want
            result = {"access_token": "tk"} if "token" in self.path else [{"map_type": 0, "map_url": base + "/lay"}]
            body = json.dumps({"success": True, "result": result}).encode()
        self.send_response(200); self.end_headers(); self.wfile.write(body)

server = HTTPServer(("127.0.0.1", 0), Cloud)
threading.Thread(target=server.serve_forever, daemon=True).start()
script = os.path.join(os.path.dirname(__file__), "sync_map.py")
with tempfile.TemporaryDirectory() as d:
    run = lambda: subprocess.run([sys.executable, script], env={**os.environ, "XR500_CONFIG": d}, capture_output=True, text=True)
    assert run().returncode == 2
    open(d + "/device.env", "w").write("DEVICE_ID=x\n")
    open(d + "/cloud.env", "w").write(f"TUYA_ACCESS_ID=i\nTUYA_ACCESS_SECRET=s\nTUYA_BASE=http://127.0.0.1:{server.server_port}\n")
    first, second = run(), run()
    assert first.stdout.strip() == "updated", first.stderr
    assert second.stdout.strip() == "unchanged", second.stderr
    assert os.path.islink(d + "/lay.bin") and open(d + "/lay.bin", "rb").read() == LAY
print("ok")
