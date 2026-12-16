"""Audit the pinned lockfile and the actual Go executables shipped to users."""
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import urllib.request
import zipfile


def audit_rust(temp):
    url = ("https://github.com/rustsec/rustsec/releases/download/cargo-audit/v0.23.0/"
           "cargo-audit-x86_64-pc-windows-msvc-v0.23.0.zip")
    with urllib.request.urlopen(url, timeout=90) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != "aafeb61206730029601a72e669a12231f8674427e6248d02f6cb382cb36d56b4":
        raise RuntimeError("cargo-audit digest mismatch")
    tool = temp / "cargo-audit.exe"
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        name, = [name for name in archive.namelist() if Path(name).name == tool.name]
        tool.write_bytes(archive.read(name))
    result = subprocess.run([tool, "audit", "--json"], stdout=subprocess.PIPE, timeout=180)
    report = json.loads(result.stdout)
    findings = report["vulnerabilities"]["list"]
    if result.returncode and not findings:
        result.check_returncode()
    for item in findings:
        pkg, advisory = item["package"], item["advisory"]
        print(f'::warning::{pkg["name"]} {pkg["version"]} — {advisory["id"]} {advisory["title"]}')
    for category, items in report.get("warnings", {}).items():
        print(f"RustSec {category}: {len(items)}")
    print(f"RustSec checked Cargo.lock, {len(findings)} vulnerability reports")
    return bool(findings)


def audit_go(temp):
    subprocess.run(["go", "install", "golang.org/x/vuln/cmd/govulncheck@v1.11.0"],
                   env=dict(os.environ, GOBIN=str(temp)), check=True, timeout=240)
    risks = False
    for name in ["xray.exe", "sing-box.exe", "verifier/gh.exe"]:
        print(f"Scanning {name}", flush=True)
        result = subprocess.run([temp / "govulncheck.exe", "-mode", "binary", Path("runtime") / name],
                                timeout=180)
        if result.returncode == 3:
            print(f"::warning::{name} contains code covered by Go advisories. Review the report above.")
            risks = True
        else:
            result.check_returncode()
    return risks


with tempfile.TemporaryDirectory() as folder:
    findings = False
    for audit in (audit_rust, audit_go):
        try:
            findings |= audit(Path(folder))
        except Exception as error:
            findings = True
            print(f"::warning::{audit.__name__} failed to complete: {error}")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as report:
            report.write("### Windows dependency audit\n")
            report.write("Review required. See the dependency audit step. Release blocked." if findings
                         else "RustSec and govulncheck completed without reported vulnerabilities.")
    if findings:
        raise SystemExit("Unresolved dependency reports or incomplete scan")
