#!/usr/bin/env python3
"""Assemble the portable Windows x64 archive from built executables."""
import argparse
import hashlib
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
NAME = "VLESS-Chrome-Client-Windows-x64"


def archive(path, directory, prefix):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as output:
        for item in sorted(directory.rglob("*")):
            if item.is_file():
                member = Path(prefix) / item.relative_to(directory)
                compression = zipfile.ZIP_STORED if item.suffix == ".gz" else zipfile.ZIP_DEFLATED
                output.write(item, member, compress_type=compression)
    with zipfile.ZipFile(path) as output:
        invalid = output.testzip()
        if invalid is not None:
            raise ValueError(f"Corrupt archive member: {invalid}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", required=True, type=Path)
    parser.add_argument("--destination", default=ROOT / "dist", type=Path)
    parser.add_argument("--archive-cache", type=Path)
    args = parser.parse_args()
    args.destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".package-", dir=args.destination) as directory:
        staging = Path(directory)
        app = staging / NAME
        app.mkdir()
        for name in ("vless-chrome-client.exe", "vless-native-host.exe"):
            shutil.copy2(args.bin_dir / name, app / name)
        command = [sys.executable, str(ROOT / "scripts/fetch-cores.py"), "--platform", "windows",
                   "--destination", str(app), "--include-source"]
        if args.archive_cache:
            command.extend(["--archive-cache", str(args.archive_cache)])
        subprocess.run(command, check=True)
        for name in ("LICENSE", "README.md", "THIRD_PARTY.md"):
            shutil.copy2(ROOT / name, app / name)
        registration = (ROOT / "scripts/register-browser.ps1").read_text(encoding="utf-8")
        store_id = os.environ.get("CHROME_WEB_STORE_ID")
        if store_id:
            if not re.fullmatch("[a-p]{32}", store_id):
                raise ValueError("Invalid Chrome Web Store ID")
            registration = registration.replace("bmpdgpekoecdllipaagnmnmgipmfpphk", store_id)
        (app / "register-browser.ps1").write_text(registration, encoding="utf-8")
        (app / "docs").mkdir()
        for name in ("ARCHITECTURE.md", "VALIDATION.md", "WINDOWS-CHECKLIST.md"):
            shutil.copy2(ROOT / "docs" / name, app / "docs" / name)
        for name in ("extension", "licenses"):
            shutil.copytree(ROOT / name, app / name)

        checksums = []
        for item in sorted(app.rglob("*")):
            if item.is_file():
                with item.open("rb") as stream:
                    digest = hashlib.file_digest(stream, "sha256").hexdigest()
                checksums.append(f"{digest}  {item.relative_to(app).as_posix()}\n")
        (app / "SHA256SUMS.txt").write_text("".join(checksums), encoding="utf-8")
        portable = f"{NAME}.zip"
        extension = "VLESS-Chrome-Extension.zip"
        archive(staging / portable, app, NAME)
        archive(staging / extension, app / "extension", "extension")
        for name in (portable, extension):
            (staging / name).replace(args.destination / name)
            print(args.destination / name)


if __name__ == "__main__":
    main()
