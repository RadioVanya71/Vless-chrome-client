"""Exercise the actual packaged native host with a transient Windows profile."""
import base64
import hashlib
import json
import os
from pathlib import Path
import struct
import shutil
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1] / "dist/portable/VLESS-Chrome-Client-Windows-x64"
manifest = json.loads((root / "extension/manifest.json").read_text(encoding="utf-8"))
key_hash = hashlib.sha256(base64.b64decode(manifest["key"])).hexdigest()[:32]
local_id = "".join(chr(97 + int(c, 16)) for c in key_hash)
expected = os.environ.get("CHROME_WEB_STORE_ID") or local_id
origin = f"chrome-extension://{expected}/"
assert origin in (root / "register-browser.ps1").read_text(encoding="utf-8")
payload = json.dumps({"command": "sync", "applied_port": None}).encode()
message = struct.pack("<I", len(payload)) + payload
with tempfile.TemporaryDirectory() as folder:
    def send(caller):
        return subprocess.run([root / "vless-native-host.exe", caller], input=message * 2,
                              env=dict(os.environ, LOCALAPPDATA=folder), timeout=12, capture_output=True)
    assert send("chrome-extension://invalid/").returncode != 0
    result = send(origin)
    assert result.returncode == 0
    data = result.stdout
    for _ in range(2):
        length, = struct.unpack_from("<I", data)
        reply = json.loads(data[4:4+length])
        assert reply["use_proxy"] is False and reply["error"]
        data = data[4+length:]
    assert not data

    # Start an isolated host without its companion. Only a safe diagnosis may escape.
    host = Path(folder) / "vless-native-host.exe"
    shutil.copyfile(root / host.name, host)
    query = b'{"command":"dashboard"}'
    result = subprocess.run([host, origin], input=struct.pack("<I", len(query)) + query,
                            env=dict(os.environ, LOCALAPPDATA=folder), timeout=20,
                            capture_output=True, check=True)
    error = json.loads(result.stdout[4:])["error"]
    assert "vless-chrome-client.exe" in error and "файл не найден" in error
    assert folder not in error
