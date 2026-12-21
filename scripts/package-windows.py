#!/usr/bin/env python3
"""Assemble the portable Windows x64 archive from built executables."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile
from windows_version import stamp

ROOT = Path(__file__).resolve().parents[1]
NAME = "VLESS-Chrome-Client-Windows-x64"


def package_licenses(source, destination):
    """Keep the GPL standalone and collect crate notices without hundreds of folders."""
    destination.mkdir()
    gpl = source / "GPL-3.0.txt"
    shutil.copy2(gpl, destination / gpl.name)
    notices = {}
    for path in sorted(source.rglob("*"), key=lambda item: item.as_posix()):
        if path.is_file() and path != gpl:
            data = path.read_bytes()
            notices.setdefault(data, []).append(path.relative_to(source).as_posix())
    if not notices:
        raise ValueError("Missing dependency licenses")

    # Include the dependency notices from the exact versions Cargo resolved.
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        "--filter-platform", "x86_64-pc-windows-msvc",
    ], cwd=ROOT))
    for package in metadata["packages"]:
        if package["name"] not in {"serde", "serde_core", "serde_derive", "serde_json", "zmij",
                                   "url", "form_urlencoded", "percent-encoding"}:
            continue
        folder = Path(package["manifest_path"]).parent
        for path in sorted(folder.glob("LICENSE*")):
            if path.is_file():
                label = f"{folder.name}/{path.name}"
                labels = notices.setdefault(path.read_bytes(), [])
                if label not in labels:
                    labels.append(label)

    with (destination / "RUST-NOTICES.txt").open("wb") as out:
        for data, paths in notices.items():
            out.write(b"=" * 72 + b"\n")
            for path in paths:
                out.write(f"licenses/{path}\n".encode("utf-8"))
            out.write(b"-" * 72 + b"\n")
            out.write(data)
            out.write(b"\n\n")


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
    args = parser.parse_args()
    args.destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".package-", dir=args.destination) as directory:
        staging = Path(directory)
        app = staging / NAME
        app.mkdir()
        for name in ("vless-chrome-client.exe", "vless-native-host.exe"):
            shutil.copy2(args.bin_dir / name, app / name)
        stamp(app / "vless-chrome-client.exe", "Onyx VPN for Windows")
        stamp(app / "vless-native-host.exe", "Onyx VPN native messaging host for Chrome")
        for name in ("xray.exe", "sing-box.exe", "LICENSE-Xray.txt", "LICENSE-sing-box.txt"):
            shutil.copyfile(ROOT / "runtime" / name, app / name)
        shutil.copytree(ROOT / "runtime/core-sources", app / "core-sources")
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
        for name in ("ARCHITECTURE.md", "VALIDATION.md", "WINDOWS-CHECKLIST.md",
                     "HOME.png", "GUIDE.md", "CHROME-STORE.md"):
            shutil.copy2(ROOT / "docs" / name, app / "docs" / name)
        for notes in (ROOT / "docs").glob("RELEASE-v*.md"):
            shutil.copyfile(notes, app / "docs" / notes.name)
        shutil.copytree(ROOT / "extension", app / "extension")
        (app / "verifier").mkdir()
        for name in ("gh.exe", "LICENSE", "trusted_root.jsonl"):
            shutil.copyfile(ROOT / "runtime/verifier" / name, app / "verifier" / name)
        package_licenses(ROOT / "licenses", app / "licenses")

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
