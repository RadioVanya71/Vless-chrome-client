"""Publish the same tested files for clients up to 0.2.31 with a fixed ZIP prefix."""
from zipfile import ZipFile, ZIP_DEFLATED
import hashlib

CURRENT = "Onyx-VPN-Windows-x64"
LEGACY = "VLESS-Chrome-Client-Windows-x64"


def contents(archive, root):
    files = {}
    for item in archive.infolist():
        if item.is_dir():
            continue
        name = item.filename.removeprefix(root + "/")
        if name == item.filename or name in files or ".." in name.split("/"):
            raise ValueError(item.filename)
        files[name] = hashlib.sha256(archive.read(item)).digest()
    if "vless-chrome-client.exe" not in files:
        raise ValueError("Missing Onyx VPN executable")
    return files


with ZipFile(CURRENT + ".zip") as source:
    expected = contents(source, CURRENT)
    with ZipFile(LEGACY + ".zip", "x", ZIP_DEFLATED) as target:
        for path in expected:
            target.writestr(LEGACY + "/" + path, source.read(CURRENT + "/" + path))
with ZipFile(LEGACY + ".zip") as target:
    if contents(target, LEGACY) != expected:
        raise ValueError("Compatibility archive differs from tested package")
