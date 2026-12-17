param(
    [ValidateRange(10, 600)]
    [int]$WaitSeconds = 90,
    [switch]$GateB,
    [switch]$LlamaCpp,
    [switch]$EngineVersions
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cli = Join-Path $root 'target\debug\fairy-cli.exe'
if (@($GateB, $LlamaCpp, $EngineVersions).Where({ $_ }).Count -gt 1) {
    throw 'Select a single mode for offline smoke.'
}
$evidence = if ($EngineVersions) { Join-Path $root 'cache\fairy-u6-versions-offline.json' }
elseif ($LlamaCpp) { Join-Path $root 'cache\fairy-m5-offline.json' }
elseif ($GateB) { Join-Path $root 'cache\fairy-b9-offline.json' }
else { Join-Path $root 'cache\fairy-a3-offline.json' }

function Test-DefaultRoute {
    $connected = @(Get-NetIPInterface | Where-Object ConnectionState -eq 'Connected')
    $routes = @(Get-NetRoute -DestinationPrefix '0.0.0.0/0','::/0' -ErrorAction SilentlyContinue)
    foreach ($route in $routes) {
        if ($connected | Where-Object {
            $_.InterfaceIndex -eq $route.InterfaceIndex -and $_.AddressFamily -eq $route.AddressFamily
        }) {
            return $true
        }
    }
    return $false
}

if (!(Test-Path -LiteralPath $cli -PathType Leaf)) { throw 'FAIRY CLI executable not found.' }
if ($EngineVersions) {
    $pwsh = & pwsh -NoProfile -Command '[Environment]::ProcessPath'
    if ($LASTEXITCODE -ne 0 -or $pwsh -isnot [string] -or !(Test-Path -LiteralPath $pwsh -PathType Leaf)) {
        throw 'Could not resolve the PowerShell 7 executable for version smoke.'
    }
}
"Waiting up to $WaitSeconds seconds for the owner to disconnect Internet."
$wait = [Diagnostics.Stopwatch]::StartNew()
while (Test-DefaultRoute) {
    if ($wait.Elapsed.TotalSeconds -ge $WaitSeconds) {
        throw 'No offline interval observed. No inference request was sent.'
    }
    Start-Sleep -Milliseconds 700
}

if ($EngineVersions) {
    $benchmark = Join-Path $PSScriptRoot 'fairy-llama-benchmark.ps1'
    $rows = @(
        foreach ($version in @('b13359', 'b13335')) {
            if (Test-DefaultRoute) { break }
            $start = [Diagnostics.ProcessStartInfo]::new()
            $start.FileName = $pwsh
            $start.Arguments = "-NoProfile -File `"$benchmark`" -Context 4096 -Repeat 1 -VersionSmoke $version"
            $start.UseShellExecute = $false
            $start.CreateNoWindow = $true
            $clock = [Diagnostics.Stopwatch]::StartNew()
            $process = [Diagnostics.Process]::Start($start)
            $routeReappeared = $false
            $samples = 1
            try {
                while (!$process.WaitForExit(500)) {
                    if (Test-DefaultRoute) { $routeReappeared = $true }
                    $samples++
                }
                if (Test-DefaultRoute) { $routeReappeared = $true }
                $samples++
                $exitCode = $process.ExitCode
                [pscustomobject]@{
                    Version = $version
                    DefaultRouteReappeared = $routeReappeared
                    RouteSamples = $samples
                    ExitCode = $exitCode
                    EndToEndMs = $clock.ElapsedMilliseconds
                    Passed = !$routeReappeared -and $exitCode -eq 0
                }
            } finally {
                $process.Dispose()
            }
            if ($routeReappeared -or $exitCode -ne 0) { break }
        }
    )
    $passed = $rows.Count -eq 2 -and !($rows | Where-Object { !$_.Passed })
    $result = [pscustomobject]@{ Timestamp = (Get-Date).ToString('o'); Versions = $rows; Passed = $passed }
    $result | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $evidence -Encoding utf8
    $result
    if (!$passed) { exit 1 }
    return
}

$start = [Diagnostics.ProcessStartInfo]::new()
$start.FileName = $cli
$start.Arguments = if ($LlamaCpp) { 'llama-managed-smoke' } else { 'chat "Jawab singkat: FAIRY siap."' }
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.CreateNoWindow = $true

$clock = [Diagnostics.Stopwatch]::StartNew()
$process = [Diagnostics.Process]::Start($start)
$output = $process.StandardOutput.ReadToEndAsync()
$errors = $process.StandardError.ReadToEndAsync()
$routeReappeared = $false
$samples = 1
try {
    while (!$process.WaitForExit(500)) {
        if (Test-DefaultRoute) { $routeReappeared = $true }
        $samples++
    }
    if (Test-DefaultRoute) { $routeReappeared = $true }
    $samples++
    $clock.Stop()
    $reply = $output.GetAwaiter().GetResult()
    $validReply = $process.ExitCode -eq 0 -and ![string]::IsNullOrWhiteSpace($reply)
    if ($LlamaCpp) { $validReply = $validReply -and (($reply -split '\r?\n')[0].Trim() -match '^875(?:[., ]?)000[.!]?$') }
    $null = $errors.GetAwaiter().GetResult()
    $result = [pscustomobject]@{
        Timestamp = (Get-Date).ToString('o')
        Backend = if ($LlamaCpp) {'llama.cpp'} else {'LU'}
        DefaultRouteReappeared = $routeReappeared
        RouteSamples = $samples
        ExitCode = $process.ExitCode
        ValidLocalReply = $validReply
        EndToEndMs = $clock.ElapsedMilliseconds
        Passed = $validReply -and !$routeReappeared
    }
    $result | ConvertTo-Json | Set-Content -LiteralPath $evidence -Encoding utf8
    $result
    if (!$result.Passed) { exit 1 }
} finally {
    $process.Dispose()
}
