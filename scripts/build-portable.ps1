$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$env:RUSTFLAGS = '-C target-feature=+crt-static'
$Target = 'x86_64-pc-windows-msvc'
python scripts/prepare-verifier.py
if ($LASTEXITCODE) { throw 'Signature verifier preparation failed' }
$env:VLESS_GH_SHA256 = (Get-FileHash runtime/verifier/gh.exe -Algorithm SHA256).Hash
$env:VLESS_ROOT_SHA256 = (Get-FileHash runtime/verifier/trusted_root.jsonl -Algorithm SHA256).Hash
python scripts/windows_version.py
if ($LASTEXITCODE) { throw 'Windows version resource compilation failed' }
$env:ONYX_RESOURCE_DIR = (Resolve-Path runtime).Path
cargo build --locked --release --target $Target --bins
if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }
$Metadata = cargo metadata --locked --format-version 1 --no-deps | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Could not locate build output' }
$Binaries = Join-Path $Metadata.target_directory "$Target/release"
python "$PSScriptRoot/package-windows.py" --bin-dir $Binaries
if ($LASTEXITCODE -ne 0) { throw 'Portable package failed' }
