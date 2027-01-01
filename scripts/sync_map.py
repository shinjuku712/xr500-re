#!/usr/bin/env python3
"""Fetch the current lay.bin from the Tuya cloud and point ~/.config/xr500/lay.bin at it.

Needs ~/.config/xr500/cloud.env (mode 600) with TUYA_ACCESS_ID and TUYA_ACCESS_SECRET,
and DEVICE_ID from device.env. Prints "updated" or "unchanged". Exit 2 = not configured.
Never prints keys, tokens or signed URLs.
"""
import hashlib, hmac, json, os, struct, sys, time, urllib.request

def load_env(path):
    out = {}
    try:
        with open(path) as f:
            for line in f:
                line = line.strip().removeprefix("export ")
                if "=" in line and not line.startswith("#"):
                    key, value = line.split("=", 1)
                    out[key.strip()] = value.strip().strip("\"'")
    except FileNotFoundError:
        pass
    return out

def signature(secret, client_id, token, t, path):
    body_hash = hashlib.sha256(b"").hexdigest()
    to_sign = client_id + token + t + "\n".join(["GET", body_hash, "", path])
    return hmac.new(secret.encode(), to_sign.encode(), hashlib.sha256).hexdigest().upper()

def api(cfg, path, token=""):
    t = str(int(time.time() * 1000))
    headers = {"client_id": cfg["TUYA_ACCESS_ID"], "t": t, "sign_method": "HMAC-SHA256",
               "sign": signature(cfg["TUYA_ACCESS_SECRET"], cfg["TUYA_ACCESS_ID"], token, t, path)}
    if token:
        headers["access_token"] = token
    request = urllib.request.Request(cfg["TUYA_BASE"] + path, headers=headers)
    with urllib.request.urlopen(request, timeout=15) as response:
        data = json.load(response)
    if not data.get("success"):
        raise RuntimeError(f"Tuya recusou: código {data.get('code')} {data.get('msg')}")
    return data["result"]

def check_lay(raw):
    if len(raw) < 18:
        raise RuntimeError("Mapa baixado está incompleto.")
    _, _, _, width, height, *_, clen = struct.unpack(">HBBHHHHHHH", raw[:18])
    if not width or not height or len(raw) < 18 + clen:
        raise RuntimeError("Mapa baixado está incompleto.")

def install(folder, raw):
    link = os.path.join(folder, "lay.bin")
    try:
        with open(link, "rb") as f:
            if f.read() == raw:
                return "unchanged"
    except FileNotFoundError:
        pass
    name = time.strftime("tuya-%Y%m%d-%H%M%S-lay.bin")
    with os.fdopen(os.open(os.path.join(folder, name), os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "wb") as f:
        f.write(raw)
    temp = link + ".new"
    if os.path.lexists(temp):
        os.remove(temp)
    os.symlink(name, temp)
    os.replace(temp, link)
    # Keep the ten newest downloads.
    old = sorted(n for n in os.listdir(folder) if n.startswith("tuya-") and n.endswith("-lay.bin"))
    for stale in old[:-10]:
        os.remove(os.path.join(folder, stale))
    return "updated"

def main(folder):
    cfg = {"TUYA_BASE": "https://openapi.tuyaus.com", **load_env(os.path.join(folder, "device.env")),
           **load_env(os.path.join(folder, "cloud.env"))}
    if not all(cfg.get(k) for k in ("TUYA_ACCESS_ID", "TUYA_ACCESS_SECRET", "DEVICE_ID")):
        print("not configured")
        return 2
    token = api(cfg, "/v1.0/token?grant_type=1")["access_token"]
    files = api(cfg, f"/v1.0/users/sweepers/file/{cfg['DEVICE_ID']}/realtime-map", token)
    url = next(f["map_url"] for f in files if f["map_type"] == 0)
    with urllib.request.urlopen(url, timeout=15) as response:
        raw = response.read(2_000_000)
    check_lay(raw)
    print(install(folder, raw))
    return 0

if __name__ == "__main__":
    try:
        sys.exit(main(os.path.expanduser(os.environ.get("XR500_CONFIG", "~/.config/xr500"))))
    except Exception as error:  # never include URLs or headers in the message
        print(error if isinstance(error, RuntimeError) else type(error).__name__, file=sys.stderr)
        sys.exit(1)
