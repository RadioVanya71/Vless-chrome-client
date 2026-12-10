param(
    [string]$HostPath = (Join-Path $PSScriptRoot 'vless-native-host.exe'),
    [switch]$Unregister
)
$ErrorActionPreference = 'Stop'
$Name = 'com.radiovanya.vless_client'
$Directory = Join-Path $env:LOCALAPPDATA 'VlessChromeClient'
$Manifest = Join-Path $Directory "$Name.json"
$Roots = @(
    'HKCU:\Software\Google\Chrome\NativeMessagingHosts',
    'HKCU:\Software\Chromium\NativeMessagingHosts',
    'HKCU:\Software\Microsoft\Edge\NativeMessagingHosts',
    'HKCU:\Software\BraveSoftware\Brave-Browser\NativeMessagingHosts'
)
if ($Unregister) {
    foreach ($Root in $Roots) {
        $Key = Join-Path $Root $Name
        if ((Test-Path $Key) -and ((Get-Item $Key).GetValue('') -eq $Manifest)) {
            Remove-Item -LiteralPath $Key
        }
    }
    Remove-Item -LiteralPath $Manifest -ErrorAction SilentlyContinue
    return
}
$Executable = (Resolve-Path -LiteralPath $HostPath).Path
if (-not (Test-Path -LiteralPath $Executable -PathType Leaf)) { throw 'Native host executable not found' }
New-Item -ItemType Directory -Force -Path $Directory | Out-Null
$Registration = @{
    name = $Name
    description = 'VLESS Chrome Client'
    path = $Executable
    type = 'stdio'
    allowed_origins = @('chrome-extension://bmpdgpekoecdllipaagnmnmgipmfpphk/')
} | ConvertTo-Json
[IO.File]::WriteAllText($Manifest, $Registration, [Text.UTF8Encoding]::new($false))
foreach ($Root in $Roots) {
    $Key = Join-Path $Root $Name
    New-Item -Path $Key -Force | Out-Null
    Set-Item -LiteralPath $Key -Value $Manifest
}
Write-Host "Registered $Name for the current Windows user"
