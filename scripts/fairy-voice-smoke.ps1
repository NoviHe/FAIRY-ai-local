param([switch]$Piper)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$probe = Join-Path $root 'target\debug\examples\voice_probe.exe'
$model = Join-Path $root 'model\whispers\ggml-base-q5_1.bin'
& $probe
if ($LASTEXITCODE) { exit $LASTEXITCODE }

Add-Type -AssemblyName System.Speech
$memory = [IO.MemoryStream]::new()
$voice = [System.Speech.Synthesis.SpeechSynthesizer]::new()
try {
    $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(
        16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,
        [System.Speech.AudioFormat.AudioChannel]::Mono
    )
    $voice.SetOutputToAudioStream($memory, $format)
    $voice.Speak('This is a test of local transcription.')
    $voice.SetOutputToNull()
    $pcm = $memory.ToArray()
} finally {
    $voice.Dispose()
    $memory.Dispose()
}

$start = [Diagnostics.ProcessStartInfo]::new()
$start.FileName = $probe
$start.Arguments = '"' + $model + '" en'
$start.UseShellExecute = $false
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$process = [Diagnostics.Process]::Start($start)
try {
    $output = $process.StandardOutput.ReadToEndAsync()
    $details = $process.StandardError.ReadToEndAsync()
    $process.StandardInput.BaseStream.Write($pcm, 0, $pcm.Length)
    $process.StandardInput.Close()
    $process.WaitForExit()
    $transcript = $output.GetAwaiter().GetResult().Trim()
    $diagnostics = $details.GetAwaiter().GetResult()
    $diagnostics -split "`r?`n" | Where-Object { $_ -match '^audio_ms=' }
    if ($process.ExitCode -ne 0) { throw 'Native Whisper probe failed.' }
    if ($transcript.TrimEnd('.') -ine 'This is a test of local transcription') {
        throw "Unexpected synthetic transcript: $transcript"
    }
    'Native CPU Whisper RAM-to-transcript passed.'
} finally { $process.Dispose() }

if ($Piper) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = Join-Path $root 'cache\piper-native\bin\piper_exe.exe'
    $voiceModel = Join-Path $root 'model\piper\id_ID-news_tts-medium.onnx'
    $start.Arguments = '-m "' + $voiceModel + '" -f -'
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $audio = [IO.MemoryStream]::new()
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $process = [Diagnostics.Process]::Start($start)
    try {
        $output = $process.StandardOutput.BaseStream.CopyToAsync($audio)
        $details = $process.StandardError.ReadToEndAsync()
        $process.StandardInput.WriteLine('Halo, ini tes suara lokal FAIRY.')
        $process.StandardInput.Close()
        $process.WaitForExit()
        $null = $output.GetAwaiter().GetResult()
        $diagnostics = $details.GetAwaiter().GetResult()
        if ($process.ExitCode -ne 0) { throw "Piper native failed: $diagnostics" }
        $wav = $audio.ToArray()
        if ($wav.Length -le 44 -or [Text.Encoding]::ASCII.GetString($wav, 0, 4) -ne 'RIFF') {
            throw 'Piper did not return audio in a WAV stream.'
        }
        if ([BitConverter]::ToInt32($wav, 24) -ne 22050) {
            throw 'Unexpected Piper sample rate.'
        }
        if ([BitConverter]::ToUInt16($wav, 20) -ne 3 -or
            [BitConverter]::ToUInt16($wav, 22) -ne 1 -or
            [BitConverter]::ToUInt16($wav, 34) -ne 32 -or ($wav.Length - 44) % 4 -ne 0) {
            throw 'Piper stdout is not aligned mono float32 WAV.'
        }
        $audible = $false
        for ($i = 44; $i + 3 -lt $wav.Length; $i += 4) {
            if ([Math]::Abs([BitConverter]::ToSingle($wav, $i)) -gt 0.003) {
                $audible = $true
                break
            }
        }
        if (!$audible) { throw 'Piper WAV does not contain a speech signal.' }
        "Piper Indonesian WAV in RAM: $($wav.Length) bytes at 22050 Hz, total $($timer.ElapsedMilliseconds) ms."
    } finally {
        $process.Dispose()
        $audio.Dispose()
    }
}
