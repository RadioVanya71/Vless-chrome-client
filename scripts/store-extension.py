"""Stage the Web Store upload separately from the unpacked development copy."""
import json
import os
from pathlib import Path
import re
import shutil
import tomllib

ROOT = Path(__file__).resolve().parents[1]
source = ROOT / "extension"
target = ROOT / "dist" / "webstore"
store_id = os.environ.get("CHROME_WEB_STORE_ID", "")
if store_id and not re.fullmatch("[a-p]{32}", store_id):
    raise ValueError("CHROME_WEB_STORE_ID must contain only the 32 letters of the assigned ID")
manifest = json.loads((source / "manifest.json").read_text(encoding="utf-8"))
version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
if manifest["version"] != version:
    raise ValueError("Extension and desktop versions must match")
manifest.pop("key")  # Chrome Web Store assigns and signs its own extension ID.
target.mkdir(parents=True, exist_ok=False)
for item in [manifest["action"]["default_popup"], manifest["background"]["service_worker"],
             "popup.js", "popup.css", *manifest["icons"].values()]:
    if Path(item).name != item:
        raise ValueError("Unexpected extension path")
    shutil.copy2(source / item, target / item)
(target / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n",
                                      encoding="utf-8")
