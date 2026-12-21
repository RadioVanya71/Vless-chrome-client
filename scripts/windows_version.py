"""Compile version resources before linking. Never modify a finished executable."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
CLIENTS = {"vless-chrome-client.exe": "Onyx VPN for Windows",
           "vless-native-host.exe": "Onyx VPN native messaging host for Chrome"}


def properties(name, description, file_version=VERSION):
    fields = dict(CompanyName="RadioVanya71", ProductName="Onyx VPN",
                FileDescription=description, OriginalFilename=name,
                InternalName=Path(name).stem, FileVersion=file_version, ProductVersion=VERSION)
    if name in CLIENTS:
        fields["LegalCopyright"] = "Copyright (c) 2026 RadioVanya71 - Onyx VPN"
    return fields


def compile_resource(target, fields):
    compiler = shutil.which("windres") or r"C:\mingw64\bin\windres.exe"
    fmt = "res" if target.suffix == ".res" else "coff"
    strings = "\n".join(f'      VALUE "{key}", "{value}\\0"' for key, value in fields.items())
    source = f"""LANGUAGE 9, 1
1 VERSIONINFO
FILEVERSION {fields['FileVersion'].replace('.', ',')},0
PRODUCTVERSION {VERSION.replace('.', ',')},0
FILEFLAGSMASK 63
FILEFLAGS 0
FILEOS 0x40004
FILETYPE 1
FILESUBTYPE 0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
{strings}
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"""
    with tempfile.TemporaryDirectory() as temp:
        rc = Path(temp) / "version.rc"
        if fields["OriginalFilename"] in CLIENTS:
            shutil.copyfile(ROOT / "assets/onyx.ico", Path(temp) / "onyx.ico")
            source += '1 ICON "onyx.ico"\n'
        rc.write_text(source, encoding="ascii")
        subprocess.run([compiler, "-F", "pe-x86-64", "-i", rc, "-O", fmt, "-o", target.resolve()], cwd=temp, check=True)


def verify(path, fields):
    # Read via Windows FileVersionInfo, independent of the resource writer.
    import json
    import os
    script = """$v = [Diagnostics.FileVersionInfo]::GetVersionInfo($env:VERSION_EXE)
    $v | Select-Object """ + ",".join(fields) + " | ConvertTo-Json -Compress"
    result = subprocess.check_output(["pwsh", "-NoProfile", "-NonInteractive", "-Command", script],
                                     env=dict(os.environ, VERSION_EXE=str(path.resolve())))
    if json.loads(result) != fields:
        raise ValueError(f"Incorrect file properties for {path.name}: {result!r}")
    print(f"Verified {path.name} {fields['FileVersion']} (Onyx VPN {VERSION})")


if __name__ == "__main__":
    for name, description in CLIENTS.items():
        compile_resource(ROOT / "runtime" / Path(name).with_suffix(".res"), properties(name, description))
