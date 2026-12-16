"""Pin GitHub CLI and its official Sigstore trust roots into this Windows build."""
from hashlib import sha256
from pathlib import Path
import io
import json
import os
import subprocess
import urllib.request
import zipfile

dest = Path(__file__).resolve().parents[1] / "runtime/verifier"
dest.mkdir(parents=True, exist_ok=True)
url = "https://github.com/cli/cli/releases/download/v2.107.0/gh_2.107.0_windows_amd64.zip"
with urllib.request.urlopen(url, timeout=90) as response:
    data = response.read()
if sha256(data).hexdigest() != "c3614688f33174151507c695fecdcf6cb66455106a6c6bcd765d6b1ef71c2135":
    raise ValueError("Invalid GitHub CLI archive digest")
with zipfile.ZipFile(io.BytesIO(data)) as archive:
    source, = [item for item in archive.namelist() if Path(item).name == "gh.exe"]
    (dest / "gh.exe").write_bytes(archive.read(source))
    licenses = [item for item in archive.namelist() if Path(item).name == "LICENSE"]
    if licenses:
        license_data = archive.read(licenses[0])
    else:
        with urllib.request.urlopen("https://raw.githubusercontent.com/cli/cli/v2.107.0/LICENSE", timeout=30) as response:
            license_data = response.read()
        if sha256(license_data).hexdigest() != "6da4adc42392c8485e40b4251c7e332fc3352df1947c9ffade71dd60b14a7a4f":
            raise ValueError("Invalid GitHub CLI license digest")
    (dest / "LICENSE").write_bytes(license_data)
env = dict(os.environ, GH_NO_UPDATE_NOTIFIER="1", GH_PROMPT_DISABLED="1")
roots = subprocess.check_output([dest / "gh.exe", "attestation", "trusted-root"], env=env, timeout=120)
if not roots.strip() or not all(json.loads(line).get("certificateAuthorities") for line in roots.splitlines() if line.strip()):
    raise ValueError("Missing Sigstore roots")
(dest / "trusted_root.jsonl").write_bytes(roots)
