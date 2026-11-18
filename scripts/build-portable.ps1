$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --locked --release --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target/x86_64-pc-windows-msvc/release/vless-chrome-client.exe dist/
& "$PSScriptRoot/fetch-xray.ps1" -Destination dist
Copy-Item README.md, LICENSE, THIRD_PARTY.md dist/
Copy-Item docs/WINDOWS-CHECKLIST.md dist/
Copy-Item -Recurse -Force licenses dist/
Get-ChildItem dist -File | Where-Object Name -ne 'SHA256SUMS.txt' | Get-FileHash -Algorithm SHA256 | ForEach-Object { "$($_.Hash.ToLowerInvariant())  $([IO.Path]::GetFileName($_.Path))" } | Set-Content dist/SHA256SUMS.txt
Compress-Archive -Path dist/* -DestinationPath VLESS-Chrome-Client-Windows-x64.zip -Force
