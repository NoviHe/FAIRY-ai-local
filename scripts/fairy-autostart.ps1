param(
    [ValidateSet('Status', 'Enable', 'Disable')]
    [string]$Action = 'Status'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\debug\fairy-desktop.exe'
$launch = '"' + $exe + '" --tray'
$entry = 'FAIRY-Rust'
$run = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey(
    'Software\Microsoft\Windows\CurrentVersion\Run',
    $Action -ne 'Status'
)
if (!$run) { throw 'Registry Startup untuk pengguna ini tidak tersedia.' }
try {
    $existing = $run.GetValue($entry)
    if ($null -ne $existing -and $existing -cne $launch) {
        throw 'Entri FAIRY-Rust menunjuk ke instalasi lain. Periksa Startup Apps di Windows.'
    }
    switch ($Action) {
        'Enable' {
            if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Build FAIRY desktop dulu.' }
            $run.SetValue($entry, $launch, [Microsoft.Win32.RegistryValueKind]::String)
            if ($run.GetValue($entry) -cne $launch) { throw 'Verifikasi registrasi startup gagal.' }
        }
        'Disable' {
            $run.DeleteValue($entry, $false)
            if ($null -ne $run.GetValue($entry)) { throw 'Verifikasi penghapusan registrasi startup gagal.' }
        }
    }
    [pscustomobject]@{
        Registered = $null -ne $run.GetValue($entry)
        Entry = $entry
        Executable = $exe
    }
} finally {
    $run.Dispose()
}
