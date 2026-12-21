"""Write a VERSIONINFO resource to our own unsigned build outputs before hashing."""
import ctypes
from ctypes import wintypes as w
from pathlib import Path
import struct
import subprocess
import tomllib

VERSION = tomllib.loads((Path(__file__).resolve().parents[1] / "Cargo.toml").read_text())["package"]["version"]


def wide(value):
    return (value + "\0").encode("utf-16-le")


def align(data):
    return data + bytes(-len(data) % 4)


def block(key, value=b"", children=(), text=True):
    size = len(value) // 2 if text else len(value)
    data = align(struct.pack("<HHH", 0, size, int(text)) + wide(key)) + value
    for child in children:
        data = align(data) + child
    return struct.pack("<H", len(data)) + data[2:]


def resource(fields):
    def version(key):
        a, b, c = map(int, fields[key].split("."))
        return a << 16 | b, c << 16

    fixed = struct.pack("<13I", 0xFEEF04BD, 0x10000, *version("FileVersion"),
                        *version("ProductVersion"), 0x3f, 0, 0x40004, 1, 0, 0, 0)
    strings = block("040904B0", children=[block(k, wide(v)) for k, v in fields.items()])
    translation = block("Translation", struct.pack("<HH", 0x409, 1200), text=False)
    return block("VS_VERSION_INFO", fixed, [block("StringFileInfo", children=[strings]),
                 block("VarFileInfo", children=[translation])], text=False)


def stamp(path, description, file_version=VERSION):
    fields = dict(CompanyName="RadioVanya71", ProductName="Onyx VPN",
                  FileDescription=description, OriginalFilename=path.name,
                  InternalName=path.stem, FileVersion=file_version, ProductVersion=VERSION)
    data = resource(fields)
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    begin = kernel.BeginUpdateResourceW
    begin.argtypes, begin.restype = [w.LPCWSTR, w.BOOL], w.HANDLE
    update = kernel.UpdateResourceW
    update.argtypes = [w.HANDLE, w.LPVOID, w.LPVOID, w.WORD, w.LPVOID, w.DWORD]
    update.restype = w.BOOL
    end = kernel.EndUpdateResourceW
    end.argtypes, end.restype = [w.HANDLE, w.BOOL], w.BOOL
    handle = begin(str(path.resolve()), False)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    if not update(handle, 16, 1, 0x409, ctypes.create_string_buffer(data), len(data)):
        error = ctypes.get_last_error()
        end(handle, True)
        raise ctypes.WinError(error)
    if not end(handle, False):
        raise ctypes.WinError(ctypes.get_last_error())
    verify(path, fields)


def verify(path, fields):
    # Read via Windows FileVersionInfo, independent of the resource writer.
    import json
    import os
    script = """$v = [Diagnostics.FileVersionInfo]::GetVersionInfo($env:VERSION_EXE)
    $v | Select-Object CompanyName,ProductName,FileDescription,OriginalFilename,InternalName,FileVersion,ProductVersion | ConvertTo-Json -Compress"""
    result = subprocess.check_output(["pwsh", "-NoProfile", "-NonInteractive", "-Command", script],
                                     env=dict(os.environ, VERSION_EXE=str(path.resolve())))
    if json.loads(result) != fields:
        raise ValueError(f"Incorrect file properties for {path.name}: {result!r}")
    print(f"Verified {path.name} {fields['FileVersion']} (Onyx VPN {VERSION})")
