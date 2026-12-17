"""Exercise the embedded installer with the actual Windows package in an isolated profile."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
import zipfile

root = Path(__file__).resolve().parents[1]
folder = "VLESS-Chrome-Client-Windows-x64"
package = root / "dist" / (folder + ".zip")
version = json.loads((root / "extension/manifest.json").read_text(encoding="utf-8"))["version"]
script = (root / "src/updates/install.ps1").read_text(encoding="utf-8")
shell = Path(os.environ["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
app_name = "vless-chrome-client.exe"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def launch(work, archive, mode):
    base = work / "Клиент [test] 1"
    profile = work / "data"
    cache = profile / "VlessChromeClient/updates"
    cache.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, LOCALAPPDATA=str(profile), VLESS_INSTALL_DIR=str(base),
               VLESS_UPDATE_DIR=str(cache), VLESS_UPDATE_VERSION=version,
               VLESS_UPDATE_ZIP=str(archive), VLESS_UPDATE_SHA=digest(archive))
    env.pop("PSModulePath", None)
    if mode == "tampered":
        env["VLESS_UPDATE_SHA"] = "0" * 64
    marker = base / "user-file.txt"
    marker.write_text("unchanged")
    current = base / "README.md"
    current.write_text("original")
    client = base / app_name
    # Keep a process alive until the handshake. No connection to user servers is made.
    parent = subprocess.Popen([sys.executable, "-c", "import sys; sys.stdin.read()"],
                              stdin=subprocess.PIPE)
    env["VLESS_UPDATE_PID"] = str(parent.pid)
    helper = subprocess.Popen([shell, "-NoLogo", "-NoProfile", "-NonInteractive", "-Command", script],
                              env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        ready = helper.stdout.readline().strip()
        assert current.read_text() == "original"
        if mode in ("tampered", "unsafe", "corrupt"):
            assert ready != b"READY" and helper.wait(timeout=30) != 0, mode
        else:
            assert ready == b"READY", (mode, ready)
            if mode != "cancel":
                helper.stdin.write(b"INSTALL\n")
                helper.stdin.flush()
                time.sleep(0.35)
                assert current.read_text() == "original"
            helper.stdin.close()
            parent.stdin.close()
            parent.wait(timeout=5)
            code = helper.wait(timeout=95)
            if mode == "success":
                assert code == 0 and digest(current) == digest(root / "README.md"), code
            elif mode == "rollback":
                assert code != 0
            if mode != "cancel":
                # Only stop a process from this isolated portable folder.
                probe = """
                $exe = Join-Path $env:VLESS_INSTALL_DIR 'vless-chrome-client.exe'
                for ($i=0; $i -lt 100; $i++) {
                    $p = Get-Process -Name 'vless-chrome-client' -ErrorAction SilentlyContinue |
                      Where-Object { $_.Path -eq $exe -and $_.MainWindowHandle -ne 0 }
                    if ($p) { Stop-Process -InputObject $p -Force; $p.WaitForExit(); exit 0 }
                    Start-Sleep -Milliseconds 200
                }
                exit 1
                """
                subprocess.run([shell, "-NoProfile", "-NonInteractive", "-Command", probe],
                               env=env, check=True, timeout=30)
        if mode != "success":
            assert current.read_text() == "original"
        assert client.read_bytes()[:2] == b"MZ" and marker.read_text() == "unchanged"
        assert not list(base.glob(".vless-update-*"))
        print("Portable update passed:", mode, flush=True)
    finally:
        if parent.poll() is None:
            parent.stdin.close()
            parent.wait(timeout=5)
        if helper.poll() is None:
            helper.kill()
            helper.wait()


with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    base = work / "Клиент [test] 1"
    shutil.copytree(root / "dist/portable" / folder, base)
    # Hosted Windows runners have no physical GPU. Load Mesa only beside
    # this disposable test copy of the GUI, never in the distributed ZIP.
    if os.environ.get("GITHUB_ACTIONS") == "true":
        mesa = work / "mesa.7z"
        urllib.request.urlretrieve(
            "https://github.com/pal1000/mesa-dist-win/releases/download/26.3.1/mesa3d-26.3.1-release-msvc.7z",
            mesa)
        assert digest(mesa) == "64e84cf13d67dd354640bf443ed0445e6a83afd06a5729f0750b3744d633b3f1"
        extracted = work / "mesa"
        subprocess.run(["7z", "x", "-y", str(mesa), f"-o{extracted}"], check=True, timeout=60)
        lib = next(path for path in extracted.rglob("opengl32.dll")
                   if path.parent.name.lower() in ("x64", "amd64"))
        for dll in lib.parent.glob("*.dll"):
            shutil.copyfile(dll, base / dll.name)
        assert (base / "opengl32.dll").is_file()
    launch(work, package, "tampered")
    fake = work / "test.zip"
    with zipfile.ZipFile(fake, "w") as z:
        z.writestr(folder + "/../../unexpected.txt", b"no")
    launch(work, fake, "unsafe")
    assert not (base / "unexpected.txt").exists()
    launch(work, package, "cancel")
    for mode in ("corrupt", "rollback"):
        with zipfile.ZipFile(package) as source, zipfile.ZipFile(fake, "w", zipfile.ZIP_DEFLATED) as z:
            broken = b"invalid executable"
            old_hash = hashlib.sha256(source.read(folder + "/" + app_name)).hexdigest().encode()
            for item in source.namelist():
                value = source.read(item)
                if item == folder + "/" + app_name:
                    value = broken
                if item == folder + "/SHA256SUMS.txt" and mode == "rollback":
                    value = value.replace(old_hash, hashlib.sha256(broken).hexdigest().encode())
                z.writestr(item, value)
        launch(work, fake, mode)
    launch(work, package, "success")
