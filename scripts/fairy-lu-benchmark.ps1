param(
    [Parameter(Mandatory)]
    [ValidatePattern('^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$')]
    [string]$Variant,
    [Parameter(Mandatory)]
    [ValidateRange(1, 32768)]
    [int]$DeclaredContext,
    [string]$DeclaredGpuLayers = 'unknown',
    [string]$DeclaredThreads = 'unknown',
    [string]$DeclaredFlashAttention = 'unknown',
    [string]$DeclaredKvCache = 'unknown'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cli = Join-Path $root 'target\debug\fairy-cli.exe'
$cache = Join-Path $root 'cache'
$runId = [guid]::NewGuid().ToString('N')
$reportPath = Join-Path $cache "fairy-lu-$Variant-$runId.json"
$modelId = 'lu/Huihui-Qwen3.5-4B-abliterated.Q5_K_M'
$prompt = 'Sebutkan dua warna dasar secara singkat.'
$minimumRamGiB = 3.0
$minimumFreeVramMiB = 768

if (!(Test-Path -LiteralPath $cli -PathType Leaf)) { throw "CLI FAIRY tidak ditemukan: $cli" }
if (!(Test-Path -LiteralPath $cache -PathType Container)) { throw "Folder cache FAIRY tidak ditemukan: $cache" }

function Read-RamAvailableGiB {
    [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB, 3)
}

function Read-EffectiveEngine {
    $listener = Get-NetTCPConnection -State Listen -LocalPort 8129 -ErrorAction SilentlyContinue |
        Where-Object LocalAddress -eq '127.0.0.1' |
        Select-Object -First 1
    if (!$listener) { throw 'LU tidak mendengarkan pada 127.0.0.1:8129.' }

    $wrapper = Get-CimInstance Win32_Process -Filter "ProcessId=$($listener.OwningProcess)"
    if (!$wrapper -or $wrapper.Name -ne 'locally-uncensored.exe') {
        throw 'Pemilik port LU tidak cocok dengan executable Locally Uncensored.'
    }

    $server = Get-CimInstance Win32_Process -Filter "Name='lu-llama-server.exe'" |
        Where-Object { $_.CommandLine -match [regex]::Escape($modelId.Split('/')[-1]) } |
        Select-Object -First 1
    if (!$server) { throw "Proses llama-server untuk $modelId tidak ditemukan." }

    $flags = [ordered]@{}
    $allowed = @{
        'ctx-size' = '^(?:\d{1,6})$'; 'n-gpu-layers' = '^(?:\d{1,4}|auto)$'; 'gpu-layers' = '^(?:\d{1,4}|auto)$'
        'threads' = '^(?:\d{1,3}|auto)$'; 'threads-batch' = '^(?:\d{1,3}|auto)$'; 'parallel' = '^(?:\d{1,3})$'
        'flash-attn' = '^(?:on|off|auto|true|false|1|0)$'; 'cache-type-k' = '^(?:f16|f32|bf16|q8_0|q5_0|q4_0)$'; 'cache-type-v' = '^(?:f16|f32|bf16|q8_0|q5_0|q4_0)$'
    }
    foreach ($name in $allowed.Keys) {
        $match = [regex]::Match($server.CommandLine, "(?i)(?:^|\s)--$([regex]::Escape($name))(?:=|\s+)(?:`"([^`"]+)`"|([^\s]+))")
        $candidate = if ($match.Success) { if ($match.Groups[1].Success) { $match.Groups[1].Value } else { $match.Groups[2].Value } } else { $null }
        $flags[$name] = if ($candidate -and $candidate -match $allowed[$name]) { $candidate.ToLowerInvariant() } else { $null }
    }

    $modelMatch = [regex]::Match($server.CommandLine, '(?i)(?:--model|-m)(?:=|\s+)(?:"([^"]+\.gguf)"|([^\s]+\.gguf))')
    $model = $null
    $modelHash = $null
    $modelPath = if ($modelMatch.Groups[1].Success) { $modelMatch.Groups[1].Value } else { $modelMatch.Groups[2].Value }
    if ($modelMatch.Success -and (Test-Path -LiteralPath $modelPath -PathType Leaf)) {
        $file = Get-Item -LiteralPath $modelPath
        $model = [pscustomobject]@{ FileName = $file.Name; Bytes = $file.Length }
        $modelHash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
    }

    $serverVersion = $null
    if ($server.ExecutablePath -and (Test-Path -LiteralPath $server.ExecutablePath -PathType Leaf)) {
        $serverVersion = (Get-Item -LiteralPath $server.ExecutablePath).VersionInfo.ProductVersion
    }
    $wrapperVersion = $null
    if ($wrapper.ExecutablePath -and (Test-Path -LiteralPath $wrapper.ExecutablePath -PathType Leaf)) {
        $wrapperVersion = (Get-Item -LiteralPath $wrapper.ExecutablePath).VersionInfo.ProductVersion
    }

    [pscustomobject]@{
        Address = '127.0.0.1:8129'
        Wrapper = $wrapper.Name
        WrapperVersion = $wrapperVersion
        ServerExecutable = $server.Name
        ServerVersion = $serverVersion
        ModelId = $modelId
        Model = $model
        ModelSha256 = $modelHash
        EffectiveFlags = $flags
    }
}

function Read-GpuSnapshot {
    if (!(Get-Command 'nvidia-smi' -ErrorAction SilentlyContinue)) { return $null }
    $line = & nvidia-smi --query-gpu=name,driver_version,memory.total,memory.free --format=csv,noheader,nounits 2>$null
    if ($LASTEXITCODE -ne 0 -or !$line) { return $null }
    $parts = $line -split ',\s*'
    if ($parts.Count -lt 4 -or $parts[3] -notmatch '^\d+$') { return $null }
    [pscustomobject]@{ Name = $parts[0]; Driver = $parts[1]; TotalDedicatedMiB = [int]$parts[2]; FreeDedicatedMiB = [int]$parts[3] }
}

function Save-Report($Value) {
    $json = $Value | ConvertTo-Json -Depth 7
    $bytes = [Text.UTF8Encoding]::new($false).GetBytes($json)
    $stream = [IO.File]::Open($reportPath, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::Read)
    try { $stream.Write($bytes, 0, $bytes.Length) }
    finally { $stream.Dispose() }
}

$available = Read-RamAvailableGiB
if ($available -lt $minimumRamGiB) {
    throw ('Resource guard stopped before baseline. Available RAM {0:N2} GiB, required {1:N1} GiB.' -f $available, $minimumRamGiB)
}
$models = & $cli models 2>$null
if ($LASTEXITCODE -ne 0 -or $models -notcontains $modelId) { throw "CLI tidak mengonfirmasi model $modelId." }
$engine = Read-EffectiveEngine
$gpu = Read-GpuSnapshot
$parsedContext = 0
$contextKnown = [int]::TryParse([string]$engine.EffectiveFlags['ctx-size'], [ref]$parsedContext)
if (!$contextKnown -or $parsedContext -ne $DeclaredContext) {
    $observed = if ($contextKnown) { $parsedContext } else { 'tidak diketahui' }
    throw "Benchmark dibatalkan sebelum chat. Konteks yang diminta: $DeclaredContext. Argumen proses LU: $observed."
}
$records = [Collections.Generic.List[object]]::new()

$report = [ordered]@{
    Schema = 'fairy-lu-benchmark-v3'
    RunId = $runId
    StartedAt = (Get-Date).ToString('o')
    Variant = $Variant
    PromptSha256 = (Get-FileHash -InputStream ([IO.MemoryStream]::new([Text.Encoding]::UTF8.GetBytes($prompt)))).Hash
    RepetitionsRequested = 3
    RequestProfile = [pscustomobject]@{
        CliMode = 'chat-metrics --v3'
        Temperature = 0.6
        MaxTokens = 384
        Thinking = $false
        Prompt = 'Fixed synthetic prompt; content omitted from evidence.'
    }
    Lu = $engine
    Gpu = $gpu
    Declared = [pscustomobject]@{
        Context = $DeclaredContext
        GpuLayers = $DeclaredGpuLayers
        Threads = $DeclaredThreads
        FlashAttention = $DeclaredFlashAttention
        KvCache = $DeclaredKvCache
    }
    Effective = [pscustomobject]@{
        ContextArgument = $engine.EffectiveFlags['ctx-size']
        ContextMatchesDeclared = if ($contextKnown) { $parsedContext -eq $DeclaredContext } else { $null }
        GpuLayerArguments = @($engine.EffectiveFlags['n-gpu-layers'], $engine.EffectiveFlags['gpu-layers'] | Where-Object { $_ }) -join ','
        ThreadsArgument = $engine.EffectiveFlags['threads']
        FlashAttentionArgument = $engine.EffectiveFlags['flash-attn']
        KvCacheArguments = @($engine.EffectiveFlags['cache-type-k'], $engine.EffectiveFlags['cache-type-v'] | Where-Object { $_ }) -join ','
        RuntimeAppliedGpuLayers = $null
        RuntimeAppliedFlashAttention = $null
        RuntimeAppliedKvCache = $null
        EvidenceScope = 'Process arguments only; live runtime application is not exposed by the inspected endpoint.'
    }
    ResourceGuardMinimumAvailableRamGiB = $minimumRamGiB
    Trials = @()
    Summary = $null
}

$stopReason = $null
for ($trial = 1; $trial -le 3; $trial++) {
    $beforeGiB = Read-RamAvailableGiB
    if ($beforeGiB -lt $minimumRamGiB) {
        $stopReason = ('Resource guard stopped before trial {0}. RAM available {1:N2} GiB.' -f $trial, $beforeGiB)
        break
    }
    $gpuBefore = Read-GpuSnapshot
    if ($gpuBefore -and $gpuBefore.FreeDedicatedMiB -lt $minimumFreeVramMiB) {
        $stopReason = ('Resource guard stopped before trial {0}. Free dedicated VRAM {1} MiB, required {2} MiB.' -f $trial, $gpuBefore.FreeDedicatedMiB, $minimumFreeVramMiB)
        break
    }

    $timer = [Diagnostics.Stopwatch]::StartNew()
    $output = & $cli chat-metrics --v3 2>&1
    $exitCode = $LASTEXITCODE
    $timer.Stop()
    $metrics = @{}
    foreach ($line in $output) {
        if ("$line" -match '^([a-z][a-z0-9_]*)=(.*)$') { $metrics[$Matches[1]] = $Matches[2] }
    }
    $trialRecord = [pscustomobject]@{
        Trial = $trial
        Timestamp = (Get-Date).ToString('o')
        GuardRamAvailableGiB = $beforeGiB
        GuardFreeDedicatedVramMiB = if ($gpuBefore) { $gpuBefore.FreeDedicatedMiB } else { $null }
        RunnerWallMs = $timer.ElapsedMilliseconds
        ExitCode = $exitCode
        Metrics = $metrics
    }
    $records.Add($trialRecord)
    $report.Trials = @($records.ToArray())
    $report.StopReason = $stopReason
    $completed = @($records | Where-Object { $_.ExitCode -eq 0 -and $_.Metrics['model'] -eq $modelId })
    $times = @($completed | ForEach-Object { [double]$_.Metrics['total_ms'] } | Sort-Object)
    $report.Summary = [pscustomobject]@{
        Completed = $completed.Count
        MedianTotalMs = if ($times.Count) { $times[[int][math]::Floor(($times.Count - 1) / 2)] } else { $null }
        MinTotalMs = if ($times.Count) { $times[0] } else { $null }
        MaxTotalMs = if ($times.Count) { $times[-1] } else { $null }
    }
    if ($exitCode -ne 0) { $stopReason = "CLI metrik keluar dengan kode $exitCode."; break }
    if ($metrics['model'] -ne $modelId) { $stopReason = 'Model dari probe berbeda atau tidak diketahui.'; break }
    if ($metrics['total_ms'] -notmatch '^\d+$' -or $metrics['lu_http_ms'] -notmatch '^\d+$') {
        $stopReason = 'CLI tidak memberikan metrik waktu yang valid.'
        break
    }
    if ($trial -lt 3) { Start-Sleep -Seconds 3 }
}

$report.Trials = @($records.ToArray())
$report.StopReason = $stopReason
$completed = @($records | Where-Object { $_.ExitCode -eq 0 -and $_.Metrics['model'] -eq $modelId })
$times = @($completed | ForEach-Object { [double]$_.Metrics['total_ms'] } | Sort-Object)
$report.Summary = [pscustomobject]@{
    Completed = $completed.Count
    MedianTotalMs = if ($times.Count) { $times[[int][math]::Floor(($times.Count - 1) / 2)] } else { $null }
    MinTotalMs = if ($times.Count) { $times[0] } else { $null }
    MaxTotalMs = if ($times.Count) { $times[-1] } else { $null }
}
Save-Report ([pscustomobject]$report)

[pscustomobject]@{
    Variant = $Variant
    TrialsCompleted = $completed.Count
    MedianTotalMs = $report.Summary.MedianTotalMs
    DeclaredContext = $DeclaredContext
    EffectiveContext = $engine.EffectiveFlags['ctx-size']
    Report = $reportPath
    StopReason = $stopReason
} | Format-List

if ($stopReason) { throw "$stopReason Report retained at $reportPath" }
