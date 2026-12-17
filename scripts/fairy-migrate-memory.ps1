param([switch]$Approved)

$ErrorActionPreference = 'Stop'
if (!$Approved) { throw 'Migrasi data asli memerlukan persetujuan dan switch -Approved.' }

$root = Split-Path -Parent $PSScriptRoot
$cli = Join-Path $root 'target\debug\fairy-cli.exe'
$source = Join-Path $env:LOCALAPPDATA 'ProjectFAIRY\data\memory.db'
if (!(Test-Path -LiteralPath $cli -PathType Leaf)) { throw 'Build fairy-cli terlebih dahulu.' }
if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw 'Database Python lama tidak ditemukan.' }

. (Join-Path $PSScriptRoot 'fairy-private-folder.ps1')

$sourceBefore = (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash
$data = Join-Path $root 'data'
$backups = Join-Path $root 'backups'
Initialize-PrivateFolder $data
Initialize-PrivateFolder $backups
$backupFile = Join-Path $backups 'legacy-memory.db'
$destination = Join-Path $data 'memory.db'
foreach ($path in @($backupFile, $destination)) {
    if (Test-Path -LiteralPath $path) { Assert-PrivateAcl $path }
}

& $cli memory-migrate-legacy --approved
$migrationExitCode = $LASTEXITCODE
$sourceAfter = (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash
if ($sourceBefore -ne $sourceAfter) {
    throw 'Hash sumber berubah selama proses. Tinjau bukti sebelum menggunakan hasil migrasi.'
}
'Hash database Python tidak berubah: true'
if ($migrationExitCode) { exit $migrationExitCode }
Assert-PrivateAcl $backupFile
Assert-PrivateAcl $destination
'ACL backup dan tujuan terverifikasi.'
