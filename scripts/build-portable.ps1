$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$env:RUSTFLAGS = '-C target-feature=+crt-static'
$Target = 'x86_64-pc-windows-msvc'
cargo build --locked --release --target $Target --bins
if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }
$Metadata = cargo metadata --locked --format-version 1 --no-deps | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Could not locate build output' }
$Binaries = Join-Path $Metadata.target_directory "$Target/release"
python "$PSScriptRoot/package-windows.py" --bin-dir $Binaries
if ($LASTEXITCODE -ne 0) { throw 'Portable package failed' }
