$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --locked --release --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }
$packageName = 'VLESS-Chrome-Client-Windows-x64'
$packageDir = Join-Path 'dist' $packageName
New-Item -ItemType Directory -Force $packageDir | Out-Null
Copy-Item target/x86_64-pc-windows-msvc/release/vless-chrome-client.exe $packageDir
& "$PSScriptRoot/fetch-xray.ps1" -Destination $packageDir
Copy-Item README.md, LICENSE, THIRD_PARTY.md $packageDir
Copy-Item docs/WINDOWS-CHECKLIST.md $packageDir
Copy-Item -Recurse -Force licenses $packageDir
Get-ChildItem $packageDir -File | Where-Object Name -ne 'SHA256SUMS.txt' | Get-FileHash -Algorithm SHA256 | ForEach-Object { "$($_.Hash.ToLowerInvariant())  $([IO.Path]::GetFileName($_.Path))" } | Set-Content (Join-Path $packageDir 'SHA256SUMS.txt')
Compress-Archive -Path $packageDir -DestinationPath "$packageName.zip" -Force
