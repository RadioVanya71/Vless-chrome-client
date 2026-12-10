#!/usr/bin/env python3
"""Fetch pinned official executables and extract only the files used by the client."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import tarfile
import tempfile
import urllib.request
import zipfile

XRAY = "v26.11.9"
SING_BOX = "v1.14.8"
SING_NAME = "sing-box-1.14.8"
ASSETS = {
    "windows": (
        ("XTLS/Xray-core", XRAY, "Xray-windows-64.zip",
         "1262522266337b824f07beb8e1375786b437683b3890105469088f8e17e0a69d",
         {"xray.exe": "xray.exe", "LICENSE": "LICENSE-Xray.txt"}),
        ("SagerNet/sing-box", SING_BOX, f"{SING_NAME}-windows-amd64.zip",
         "2d92eebbfe43cba7830eabac506309a97bf7ba6b2e8ba54543dc49baf3fb84f6",
         {f"{SING_NAME}-windows-amd64/sing-box.exe": "sing-box.exe",
          f"{SING_NAME}-windows-amd64/LICENSE": "LICENSE-sing-box.txt"}),
    ),
    "linux": (
        ("XTLS/Xray-core", XRAY, "Xray-linux-64.zip",
         "b651f7e1d9966ee2c1b1ee1bf8b52c72771824d3065dce96bbc8bcc19ed95f82",
         {"xray": "xray", "LICENSE": "LICENSE-Xray.txt"}),
        ("SagerNet/sing-box", SING_BOX, f"{SING_NAME}-linux-amd64.tar.gz",
         "6e8f1df4be5a483351e55a2e6ab24e21b7a2c804d2d787a7899c7a969ee9f9b7",
         {f"{SING_NAME}-linux-amd64/sing-box": "sing-box",
          f"{SING_NAME}-linux-amd64/LICENSE": "LICENSE-sing-box.txt"}),
    ),
}

SOURCES = (
    ("SagerNet/sing-box", SING_BOX, f"sing-box-{SING_BOX}-source.tar.gz",
     "253d963ad2a3faca734a0fdb83eaa4fcb56b904617f2da40a52a1b05123a03b2"),
    ("XTLS/Xray-core", XRAY, f"Xray-core-{XRAY}-source.tar.gz",
     "d5a47bed1b85e1cdfe3cb2f88a02e2db7144f0f8bee541d20b84fafa8fdf6c8d"),
)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verified(url, name, sha256, cache, temp):
    path = temp / name
    cached = cache / name if cache else None
    if cached and cached.is_file():
        shutil.copyfile(cached, path)
    else:
        request = urllib.request.Request(url, headers={"User-Agent": "VlessChromeClient/0.2"})
        with urllib.request.urlopen(request, timeout=90) as response, path.open("wb") as file:
            shutil.copyfileobj(response, file)
    if digest(path) != sha256:
        raise ValueError(f"{name}: SHA-256 mismatch")
    print(f"{name}: SHA-256 OK")
    return path


def unpack(archive, files, destination, temporary):
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive) as zip_file:
            for entry, name in files.items():
                with zip_file.open(entry) as source, (temporary / name).open("wb") as out:
                    shutil.copyfileobj(source, out)
    else:
        with tarfile.open(archive, "r:gz") as tar:
            for entry, name in files.items():
                member = tar.getmember(entry)
                if not member.isfile():
                    raise ValueError(f"{entry}: expected a regular file")
                with tar.extractfile(member) as source, (temporary / name).open("wb") as out:
                    shutil.copyfileobj(source, out)
    for name in files.values():
        target = destination / name
        os.replace(temporary / name, target)
        if name in {"xray", "sing-box"}:
            target.chmod(0o755)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--platform", choices=ASSETS, required=True)
    parser.add_argument("--destination", type=Path, required=True)
    parser.add_argument("--archive-cache", type=Path)
    parser.add_argument("--include-source", action="store_true")
    args = parser.parse_args()
    args.destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".cores-", dir=args.destination) as directory:
        temp = Path(directory)
        for repository, tag, name, checksum, files in ASSETS[args.platform]:
            url = f"https://github.com/{repository}/releases/download/{tag}/{name}"
            archive = verified(url, name, checksum, args.archive_cache, temp)
            unpack(archive, files, args.destination, temp)
        if args.include_source:
            sources = args.destination / "core-sources"
            sources.mkdir(exist_ok=True)
            for repository, tag, name, checksum in SOURCES:
                url = f"https://codeload.github.com/{repository}/tar.gz/refs/tags/{tag}"
                archive = verified(url, name, checksum, args.archive_cache, temp)
                os.replace(archive, sources / name)


if __name__ == "__main__":
    main()
