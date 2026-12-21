"""Build and audit the Windows dependencies from identified upstream commits."""
from pathlib import Path
import json
import os
import shutil
import subprocess
import tempfile
from windows_version import compile_resource, properties, verify

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "runtime"
GO = "go1.27.5"
COMMON = [
    "golang.org/x/net@v0.64.0",
    "golang.org/x/crypto@v0.60.0",
    "github.com/klauspost/compress@v1.20.2",
    "github.com/pion/dtls/v3@v3.1.14",
]
TARGETS = [
    ("XTLS/Xray-core", "26.11.9", "676eaf66f8f05d4d558ee7a74b4736623d3feeb9",
     "xray.exe", "LICENSE-Xray.txt", "./main", "", "", COMMON),
    ("SagerNet/sing-box", "1.14.9", "45705f2fd5aaece9b64ee55802b5ec04e658c6a0",
     "sing-box.exe", "LICENSE-sing-box.txt", "./cmd/sing-box",
     "with_utls,with_quic,with_grpc,badlinkname,tfogo_checklinkname0",
     "-checklinkname=0 -X github.com/sagernet/sing-box/constant.Version=1.14.9",
     COMMON + [
         "github.com/pkg/sftp@v1.13.13",
         "github.com/andybalholm/brotli@v1.2.7",
         "github.com/go-chi/chi/v5@v5.5.0",
         "github.com/go-jose/go-jose/v4@v4.1.6",
         "google.golang.org/grpc@v1.83.2",
         "github.com/insomniacslk/dhcp@v0.0.0-20260719225207-c76316d4aa82",
         "golang.org/x/mod@v0.43.0",
     ]),
    ("cli/cli", "2.107.0", "402901daf95f1035868ff9b3ca73ed4e5a9c9e5c",
     "verifier/gh.exe", "verifier/LICENSE", "./cmd/gh", "",
     "-X github.com/cli/cli/v2/internal/build.Version=2.107.0",
     ["golang.org/x/net@v0.64.0"]),
]


def build(repo, version, commit, exe, license_name, package, tags, flags, modules):
    print(f"Building {repo} v{version} at {commit}", flush=True)
    env = dict(os.environ, GOTOOLCHAIN=GO, GOOS="windows", GOARCH="amd64",
               CGO_ENABLED="0", GOWORK="off", GOFLAGS="", GOENV="off",
               GOSUMDB="sum.golang.org", GOPRIVATE="", GONOSUMDB="", GONOPROXY="",
               GOPROXY="https://proxy.golang.org")
    with tempfile.TemporaryDirectory() as work:
        source = Path(work)
        def run(*cmd, capture=False):
            return subprocess.run(cmd, check=True, cwd=source, env=env, timeout=600,
                                  stdout=subprocess.PIPE if capture else None).stdout

        run("git", "init", "-q")
        run("git", "config", "core.autocrlf", "false")
        run("git", "fetch", "--quiet", "--depth=1", "--no-tags",
            f"https://github.com/{repo}.git", f"refs/tags/v{version}")
        if run("git", "rev-parse", "FETCH_HEAD^{commit}", capture=True).decode().strip() != commit:
            raise ValueError(f"{repo}: upstream tag has changed")
        run("git", "checkout", "--quiet", "--detach", commit)
        if run("go", "env", "GOVERSION", capture=True).strip().decode() != GO:
            raise ValueError("Unexpected Go toolchain")
        run("go", "get", *modules)
        target = OUT / exe
        args = ["go", "build", "-mod=readonly", "-trimpath", "-buildvcs=false",
                "-ldflags", ("-s -w -buildid= " + flags).strip()]
        if tags:
            args.extend(["-tags", tags])
        fields = None
        if exe in ("xray.exe", "sing-box.exe"):
            fields = properties(exe, f"{repo} (Onyx VPN build)", version)
            compile_resource(source / package / "onyx_windows_amd64.syso", fields)
        run(*args, "-o", target, package)
        if fields:
            verify(target, fields)
        run("go", "mod", "verify")
        shutil.copyfile(source / "LICENSE", OUT / license_name)
        # Keep the actual module versions, checksums and recipe with the corresponding source.
        name = repo.split("/")[1] + "-v" + version
        folder = OUT / "core-sources"
        (folder / (name + "-build.txt")).write_bytes(
            (repo + " " + commit + "\n" + json.dumps(args + ["-o", exe, package]) + "\n").encode()
            + run("go", "version", "-m", target, capture=True))
        run("git", "add", "go.mod", "go.sum")
        tree = run("git", "write-tree", capture=True).decode().strip()
        run("git", "archive", "--format=tar.gz", f"--prefix={name}/",
            "-o", folder / (name + "-source.tar.gz"), tree)
        print(f"Built {exe}", flush=True)


if __name__ == "__main__":
    (OUT / "verifier").mkdir(parents=True, exist_ok=True)
    (OUT / "core-sources").mkdir(exist_ok=True)
    for spec in TARGETS:
        build(*spec)
    shutil.copyfile(ROOT / "scripts/windows_version.py", OUT / "core-sources/windows_version.py")
    shutil.copyfile(ROOT / "Cargo.toml", OUT / "core-sources/Cargo.toml")
    shutil.copyfile(__file__, OUT / "core-sources/build-go.py")
