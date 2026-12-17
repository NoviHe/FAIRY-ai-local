param([switch]$ApproveB13359, [switch]$VerifyOnly)

$ErrorActionPreference = 'Stop'
if (!$ApproveB13359) { throw 'Use -ApproveB13359 for the pinned Windows CUDA candidate.' }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$root = Split-Path -Parent $PSScriptRoot
$cache = Join-Path $root 'cache/llama-u4-b13359'
$archives = [ordered]@{
    'cache/llama-u4-b13359/llama-b13359-bin-win-cuda-13.5-x64.zip' = '99cab01a4898e8127b62c724912a36cdb7d3de48dea63c03602df5ad72226feb'
    'engines/.staging/b13335-cuda135/cudart-llama-bin-win-cuda-13.5-x64.zip' = 'c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba'
}
$destination = Join-Path $cache 'verified-package'
foreach ($directory in @((Join-Path $root 'cache'), $cache)) {
    $item = Get-Item -LiteralPath $directory
    if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Candidate staging requires a regular project cache directory.'
    }
}
if ($VerifyOnly) {
    $installed = Get-Item -LiteralPath $destination
    if (!$installed.PSIsContainer -or ($installed.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Candidate staging is not a regular directory.'
    }
} elseif (Test-Path -LiteralPath $destination) { throw 'Verified candidate staging destination already exists.' }
foreach ($archive in $archives.GetEnumerator()) {
    $path = Join-Path $root $archive.Key
    $file = Get-Item -LiteralPath $path
    if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $archive.Value) {
        throw "Archive verification failed: $($archive.Key)"
    }
}

$stage = $destination
if (!$VerifyOnly) {
    $stage = Join-Path $cache ('extract-' + [guid]::NewGuid())
    $null = New-Item -ItemType Directory -Path $stage
}
$names = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$total = 0L
foreach ($name in $archives.Keys) {
    $zip = [IO.Compression.ZipFile]::OpenRead((Join-Path $root $name))
    try {
        foreach ($entry in $zip.Entries) {
            if ($entry.FullName -notmatch '^[a-zA-Z0-9_][a-zA-Z0-9._-]{0,127}$' -or
                $entry.FullName.EndsWith('.') -or $entry.FullName -match '^(CON|PRN|AUX|NUL|COM[0-9]|LPT[0-9])(\.|$)' -or
                !$names.Add($entry.FullName) -or $names.Count -gt 128) {
                throw "Unexpected archive entry: $($entry.FullName)"
            }
            $total += $entry.Length
            if ($total -gt 1GB) { throw 'Candidate exceeds extraction size limit.' }
            $entryPath = Join-Path $stage $entry.FullName
            if ($VerifyOnly) {
                $entryFile = Get-Item -LiteralPath $entryPath
                if ($entryFile.PSIsContainer -or ($entryFile.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                    $entryFile.Length -ne $entry.Length) { throw "Unexpected staged file: $($entry.FullName)" }
                $stream = $entry.Open()
                try {
                    if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $entryPath).Hash) {
                        throw "Staged file digest mismatch: $($entry.FullName)"
                    }
                } finally { $stream.Dispose() }
            } else {
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $entryPath)
            }
        }
    } finally {
        $zip.Dispose()
    }
}
foreach ($required in @('llama-server.exe', 'ggml-cuda.dll', 'cudart64_13.dll')) {
    if (!$names.Contains($required)) { throw "Candidate archive lacks $required." }
}
if ($VerifyOnly) {
    if (@(Get-ChildItem -LiteralPath $destination -Force).Count -ne $names.Count) {
        throw 'Staged candidate contains unexpected files.'
    }
    "Candidate b13359 verified: $($names.Count) files, $total bytes."
    return
}
$manifest = Get-ChildItem -LiteralPath $stage -File | Sort-Object Name | ForEach-Object {
    [pscustomobject]@{ name = $_.Name; bytes = $_.Length; sha256 = (Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant() }
}
Move-Item -LiteralPath $stage -Destination $destination
$manifest | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $cache 'verified-package-manifest.json') -Encoding utf8
"Candidate b13359 staged: $($names.Count) files, $total bytes."
