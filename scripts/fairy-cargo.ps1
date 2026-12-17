$ErrorActionPreference = 'Stop'

$projectRoot = Split-Path -Parent $PSScriptRoot
$toolchainBin = Join-Path $projectRoot 'cache\rustup\toolchains\1.100.1-x86_64-pc-windows-msvc\bin'
$cargo = Join-Path $toolchainBin 'cargo.exe'
if (!(Test-Path -LiteralPath $cargo -PathType Leaf)) {
    throw "Toolchain FAIRY tidak ditemukan di $toolchainBin."
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vsInstall = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$vsInstall) {
    throw 'Visual Studio Build Tools dengan MSVC x64 tidak ditemukan.'
}

& (Join-Path $vsInstall 'Common7\Tools\Launch-VsDevShell.ps1') -Arch amd64 -HostArch amd64 -SkipAutomaticLocation
$env:Path = "$toolchainBin;$env:Path"
$env:CARGO_HOME = Join-Path $projectRoot 'cache\cargo'
$env:RUSTC = Join-Path $toolchainBin 'rustc.exe'
$env:CARGO_BUILD_JOBS = '2'

Push-Location -LiteralPath $projectRoot
try {
    & $cargo @args
    $cargoExit = $LASTEXITCODE
} finally {
    Pop-Location
}
exit $cargoExit
