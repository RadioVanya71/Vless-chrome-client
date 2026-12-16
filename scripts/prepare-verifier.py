"""Fetch Sigstore roots with the freshly built GitHub CLI."""
from pathlib import Path
import json
import os
import subprocess

dest = Path(__file__).resolve().parents[1] / "runtime/verifier"
env = dict(os.environ, GH_NO_UPDATE_NOTIFIER="1", GH_PROMPT_DISABLED="1")
roots = subprocess.check_output([dest / "gh.exe", "attestation", "trusted-root"], env=env, timeout=120)
if not roots.strip() or not all(json.loads(line).get("certificateAuthorities") for line in roots.splitlines() if line.strip()):
    raise ValueError("Missing Sigstore roots")
(dest / "trusted_root.jsonl").write_bytes(roots)
