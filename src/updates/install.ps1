# Embedded in the Windows client. All paths are data, never PowerShell source.
# The parent supplies the digest of the bytes verified by Sigstore in memory.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$base = $env:VLESS_INSTALL_DIR
$cache = $env:VLESS_UPDATE_DIR
$version = $env:VLESS_UPDATE_VERSION
$expected = $env:VLESS_UPDATE_SHA
$zip = $env:VLESS_UPDATE_ZIP
$parent = [Diagnostics.Process]::GetProcessById([int]$env:VLESS_UPDATE_PID)
[void]$parent.Handle
$token = [Guid]::NewGuid().ToString('N')
$work = [IO.Path]::Combine($base, '.vless-update-' + $token)
$new = [IO.Path]::Combine($work, 'new')
$old = [IO.Path]::Combine($work, 'old')
$receipt = [IO.Path]::Combine($cache, $token + '.started')
$client = 'vless-chrome-client.exe'
$prefix = 'VLESS-Chrome-Client-Windows-x64/'
$guard = $null
$created = $false
$committed = $false
$keepBackup = $false
$moved = [Collections.Generic.List[string]]::new()
$installed = [Collections.Generic.List[string]]::new()

function Safe-Path([string]$root, [string]$item) {
    $out = $root
    foreach ($part in $item.Split('/')) {
        if ($part -notmatch '^[a-zA-Z0-9_][a-zA-Z0-9._-]*$' -or $part.EndsWith('.') -or
            $part -match '^(CON|AUX|NUL|PRN|COM[0-9]|LPT[0-9])(\.|$)') { throw 'Unsafe path' }
        $out = [IO.Path]::Combine($out, $part)
        if ([IO.File]::Exists($out) -or [IO.Directory]::Exists($out)) {
            if ([IO.File]::GetAttributes($out) -band [IO.FileAttributes]::ReparsePoint) { throw 'Link in path' }
        }
    }
    return $out
}

function File-Digest([string]$path) {
    $streamIn = [IO.File]::OpenRead($path)
    try {
        $algo = [Security.Cryptography.SHA256]::Create()
        try { return [BitConverter]::ToString($algo.ComputeHash($streamIn)).Replace('-', '') }
        finally { $algo.Dispose() }
    } finally { $streamIn.Dispose() }
}

function Move-File([string]$from, [string]$to) {
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))
    for ($i = 0; ; $i++) {
        try { [IO.File]::Move($from, $to); return }
        catch {
            if ($i -ge 35) { throw }
            Start-Sleep -Milliseconds 200
        }
    }
}

function Start-Client([string]$mode) {
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.UseShellExecute = $false
    $info.FileName = [IO.Path]::Combine($base, $client)
    $info.WorkingDirectory = $base
    $info.Arguments = $mode + ' ' + $token
    if ($resume) { $info.Arguments += ' --resume' }
    foreach ($key in @('VLESS_INSTALL_DIR','VLESS_UPDATE_DIR','VLESS_UPDATE_PID','VLESS_UPDATE_ZIP','VLESS_UPDATE_SHA','VLESS_UPDATE_VERSION')) {
        $info.EnvironmentVariables.Remove($key)
    }
    return [Diagnostics.Process]::Start($info)
}

try {
    Add-Type -AssemblyName System.IO.Compression
    if ($expected -notmatch '^[0-9a-f]{64}$' -or $version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+$') { throw 'Bad metadata' }
    if ([IO.Directory]::Exists($work)) { throw 'Staging collision' }
    [void][IO.Directory]::CreateDirectory($new)
    $created = $true
    $stream = [IO.File]::Open($zip, 'Open', 'Read', 'Read')
    try {
        $sha = [Security.Cryptography.SHA256]::Create()
        try { $actual = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','') }
        finally { $sha.Dispose() }
        if ($actual -ne $expected) { throw 'Changed archive' }
        $stream.Position = 0
        $archive = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read)
        try {
            $files = @{}
            [long]$size = 0
            if ($archive.Entries.Count -gt 1024) { throw 'Too many entries' }
            foreach ($entry in $archive.Entries) {
                if (!$entry.FullName.StartsWith($prefix, [StringComparison]::Ordinal)) { throw 'Bad root' }
                if ($entry.FullName.EndsWith('/')) { continue }
                $name = $entry.FullName.Substring($prefix.Length)
                if ($files.ContainsKey($name)) { throw 'Duplicate entry' }
                $size += $entry.Length
                if ($size -gt 768MB) { throw 'Oversized archive' }
                $path = Safe-Path $new $name
                [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
                $file = [IO.File]::Open($path, 'CreateNew', 'Write', 'None')
                try {
                    $reader = $entry.Open()
                    try { $reader.CopyTo($file) } finally { $reader.Dispose() }
                    if ($file.Length -ne $entry.Length) { throw 'Incomplete file' }
                } finally { $file.Dispose() }
                $files[$name] = $path
            }
        } finally { $archive.Dispose() }
    } finally { $stream.Dispose() }
    foreach ($item in @($client,'vless-native-host.exe','xray.exe','sing-box.exe','extension/manifest.json',
                        'verifier/gh.exe','verifier/trusted_root.jsonl','SHA256SUMS.txt')) {
        if (!$files.ContainsKey($item)) { throw 'Incomplete package' }
    }
    $manifest = [IO.File]::ReadAllText($files['extension/manifest.json']) | ConvertFrom-Json
    if ($manifest.version -ne $version) { throw 'Version mismatch' }
    $hashes = @{}
    foreach ($line in [IO.File]::ReadAllLines($files['SHA256SUMS.txt'])) {
        if ($line -notmatch '^([0-9a-f]{64})  (.+)$') { throw 'Bad checksum list' }
        $name = $Matches[2]
        $sum = $Matches[1]
        if (!$files.ContainsKey($name) -or $hashes.ContainsKey($name) -or $name -eq 'SHA256SUMS.txt') { throw 'Unexpected checksum' }
        if ((File-Digest $files[$name]) -ne $sum) { throw 'Checksum mismatch' }
        $hashes[$name] = $sum
    }
    if ($hashes.Count -ne $files.Count - 1) { throw 'Missing checksums' }
    $hashes['SHA256SUMS.txt'] = (File-Digest $files['SHA256SUMS.txt'])
    # Refuse to overwrite unrelated files if the portable ZIP was unpacked
    # directly onto a desktop or another shared folder.
    $owned = @{'SHA256SUMS.txt' = $true}
    foreach ($line in [IO.File]::ReadAllLines((Safe-Path $base 'SHA256SUMS.txt'))) {
        if ($line -match '^[0-9a-f]{64}  (.+)$') { $owned[$Matches[1]] = $true }
    }
    $order = @($files.Keys | Where-Object { $_ -ne $client }) + @($client)
    foreach ($name in $order) {
        $dst = Safe-Path $base $name
        if ([IO.File]::Exists($dst) -and !$owned.ContainsKey($name)) { throw 'Unowned file' }
        if ([IO.Directory]::Exists($dst)) { throw 'Destination is a directory' }
    }
    [Console]::WriteLine('READY')
    [Console]::Out.Flush()
    $signal = [Console]::ReadLine()
    if ($signal -notin @('INSTALL','RECONNECT')) { return }
    $resume = $signal -eq 'RECONNECT'
    if (!$parent.WaitForExit(30000)) { throw 'Client still running' }
    $guard = [IO.File]::Open([IO.Path]::Combine($cache,'install.lock'),'OpenOrCreate','ReadWrite','None')
    $committed = $true
    foreach ($name in $order) {
        $dst = Safe-Path $base $name
        $src = Safe-Path $new $name
        if ((File-Digest $src) -ne $hashes[$name]) { throw 'Staged file changed' }
        if ([IO.File]::Exists($dst)) {
            if (!$owned.ContainsKey($name)) { throw 'Unowned file' }
            Move-File $dst (Safe-Path $old $name)
            $moved.Add($name)
        }
        Move-File $src $dst
        $installed.Add($name)
    }
    $child = Start-Client '--updated'
    if (!$child) { throw 'Start failed' }
    $ok = $false
    for ($i = 0; $i -lt 450; $i++) {
        if ($child.HasExited) { break }
        if ([IO.File]::Exists($receipt)) {
            $ok = [IO.File]::ReadAllText($receipt) -eq $version
            break
        }
        Start-Sleep -Milliseconds 100
    }
    if (!$ok) {
        if (!$child.HasExited) { $child.Kill(); $child.WaitForExit() }
        throw 'Startup not confirmed'
    }
    $committed = $false
    [IO.File]::Delete($receipt)
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    if ($committed) {
        $keepBackup = $true
        $installed.Reverse()
        foreach ($name in $installed) { [IO.File]::Delete((Safe-Path $base $name)) }
        $moved.Reverse()
        foreach ($name in $moved) { Move-File (Safe-Path $old $name) (Safe-Path $base $name) }
        $keepBackup = $false
        [void](Start-Client '--rollback')
    }
    exit 1
} finally {
    if ($guard) { $guard.Dispose() }
    if ($created -and !$keepBackup -and [IO.Directory]::Exists($work)) { Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue }
}
