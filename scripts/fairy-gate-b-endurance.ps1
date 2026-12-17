param([ValidateRange(1,60)][int]$Minutes = 60)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cli = Join-Path $root 'target\debug\fairy-cli.exe'
$desktop = Join-Path $root 'target\debug\fairy-desktop.exe'
$voice = Join-Path $root 'scripts\fairy-voice-smoke.ps1'
$report = Join-Path $root ("cache\fairy-b9-" + [guid]::NewGuid().ToString('N') + ".jsonl")
$clock = [Diagnostics.Stopwatch]::StartNew()
$turn = 0
$voiceRuns = 0
function Write-Evidence($kind, $fields) {
    $data = [ordered]@{ Kind = $kind; At = (Get-Date).ToString('o'); ElapsedMs = $clock.ElapsedMilliseconds }
    foreach ($key in $fields.Keys) { $data[$key] = $fields[$key] }
    $data | ConvertTo-Json -Compress -Depth 4 | Add-Content -LiteralPath $report -Encoding UTF8
}

$app = Start-Process -FilePath $desktop -ArgumentList '--no-reminder-scheduler' -PassThru
try {
    Write-Evidence 'start' @{ Minutes = $Minutes; RequestedTurns = 20; DesktopPid = $app.Id }
    while ($clock.Elapsed.TotalMinutes -lt $Minutes) {
        $app.Refresh()
        if ($app.HasExited) { throw 'FAIRY keluar selama endurance.' }
        $ram = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB
        Write-Evidence 'sample' @{
            AvailableRamGiB = $ram
            DesktopPrivateMiB = $app.PrivateMemorySize64 / 1MB
            DesktopCpuSeconds = $app.TotalProcessorTime.TotalSeconds
        }
        if ($ram -lt 2) { throw 'RAM tersedia di bawah 2 GiB selama endurance.' }
        if ($turn -lt 20 -and $ram -ge 3 -and $clock.Elapsed.TotalMinutes -ge ($turn * $Minutes / 20)) {
            $metrics = & $cli chat-metrics --v3
            $code = $LASTEXITCODE
            Write-Evidence 'chat' @{ Turn = $turn + 1; ExitCode = $code; Metrics = @($metrics) }
            if ($code) { throw "Chat sintetis gagal dengan exit code $code." }
            $turn++
        }
        if ($voiceRuns -lt 3 -and $ram -ge 3 -and $clock.Elapsed.TotalMinutes -ge ($voiceRuns * $Minutes / 3)) {
            $null = & powershell -NoProfile -File $voice -Piper
            $code = $LASTEXITCODE
            Write-Evidence 'voice' @{ Run = $voiceRuns + 1; ExitCode = $code }
            if ($code) { throw "Probe suara gagal dengan exit code $code." }
            $voiceRuns++
        }
        $null = & $cli local '/jam'
        if ($LASTEXITCODE) { throw 'Tool jam lokal gagal.' }
        Start-Sleep -Seconds 10
    }
    Write-Evidence 'complete' @{ ChatTurns = $turn; VoiceRuns = $voiceRuns }
    if ($turn -lt 20 -or $voiceRuns -lt 3) { throw 'Kuota uji endurance belum terpenuhi.' }
    "Bukti: $report"
} catch {
    Write-Evidence 'failure' @{ Reason = $_.Exception.Message }
    throw
} finally {
    if (!$app.HasExited) {
        $null = $app.CloseMainWindow()
        if (!$app.WaitForExit(6000)) { Write-Warning "Jendela uji masih berjalan dengan PID $($app.Id)." }
    }
}
