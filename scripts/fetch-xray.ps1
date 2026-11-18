param([string]$Destination = 'dist')
$ErrorActionPreference = 'Stop'
$Version = '26.11.9'
$Expected = '1262522266337b824f07beb8e1375786b437683b3890105469088f8e17e0a69d'
$Temp = Join-Path ([IO.Path]::GetTempPath()) ('vless-xray-' + [Guid]::NewGuid())
New-Item -ItemType Directory -Path $Temp | Out-Null
try {
    $Archive = Join-Path $Temp 'xray.zip'
    Invoke-WebRequest -Uri "https://github.com/XTLS/Xray-core/releases/download/v$Version/Xray-windows-64.zip" -OutFile $Archive
    if ((Get-FileHash $Archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $Expected) { throw 'Xray SHA-256 mismatch' }
    Expand-Archive $Archive (Join-Path $Temp 'unpacked')
    New-Item -ItemType Directory -Force -Path $Destination | Out-Null
    Copy-Item (Join-Path $Temp 'unpacked/xray.exe') (Join-Path $Destination 'xray.exe')
    Copy-Item (Join-Path $Temp 'unpacked/LICENSE') (Join-Path $Destination 'LICENSE-Xray.txt')
    Write-Host "Verified Xray $Version copied to $Destination"
} finally { Remove-Item -Recurse -Force $Temp }
