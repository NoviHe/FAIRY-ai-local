$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'fairy-private-folder.ps1')

$root = Split-Path -Parent $PSScriptRoot
$workspace = Join-Path $root 'workspace'
Initialize-PrivateFolder $workspace
'Workspace lokal siap dan ACL terverifikasi.'
