param([ValidateSet(2, 4)][int]$Threads, [switch]$Paired)

$ErrorActionPreference = 'Stop'
$profile = if ($Threads) { "voice-b5-base-${Threads}t.json" } else { 'voice-a6-benchmark.json' }
if (!$Threads) { $Threads = 4 }
if ($Paired) { $profile = 'voice-b5-paired.json' }
$root = Split-Path -Parent $PSScriptRoot
$references = @(
    'Selamat pagi, bagaimana kabarmu hari ini?',
    'Tolong ingatkan saya untuk membeli beras besok.',
    'Buka catatan rapat minggu lalu.',
    'Berapa lama perjalanan menuju stasiun?',
    'Saya akan berangkat setelah hujan reda.',
    'Lampu di ruang tamu masih menyala.',
    'Kita perlu membahas rencana kerja bersama.',
    'Simpan pesan ini sebagai catatan pribadi.',
    'Jangan lupa membawa payung dan jaket.',
    'Apakah jadwal kereta sudah berubah?',
    'Saya ingin mendengar berita terbaru.',
    'Matikan mikrofon ketika rapat selesai.',
    'Bacakan kembali jawaban yang terakhir.',
    'Tolong buat daftar belanja untuk minggu depan.',
    'Hari ini udara di luar terasa sejuk.',
    'Tutup jendela sebelum meninggalkan rumah.',
    'Ayah sedang membuat kopi di dapur.',
    'Kirim pesan setelah saya memeriksa isinya.',
    'Suara dari pengeras terdengar cukup jelas.',
    'Terima kasih sudah membantu pekerjaan saya.'
)

Add-Type @'
using System;
using System.Text.RegularExpressions;
public static class FairyVoiceBenchmark {
    public static byte[] Pcm16(byte[] wav) {
        if (wav.Length <= 44 || (wav.Length - 44) % 4 != 0 ||
            BitConverter.ToUInt32(wav, 0) != 0x46464952 ||
            BitConverter.ToUInt32(wav, 36) != 0x61746164 ||
            BitConverter.ToUInt16(wav, 20) != 3 ||
            BitConverter.ToUInt16(wav, 22) != 1 ||
            BitConverter.ToInt32(wav, 24) != 22050 ||
            BitConverter.ToUInt16(wav, 34) != 32)
            throw new ArgumentException("Expected Piper mono float32 WAV at 22050 Hz.");
        int count = (wav.Length - 44) / 4;
        byte[] pcm = new byte[(int)((long)count * 16000 / 22050) * 2];
        for (int i = 0; i < pcm.Length / 2; i++) {
            int start = (int)((long)i * 22050 / 16000);
            int end = (int)((i + 1L) * 22050 / 16000);
            double sum = 0;
            for (int j = start; j < end; j++) sum += BitConverter.ToSingle(wav, 44 + j * 4);
            short value = (short)Math.Round(Math.Max(-1, Math.Min(1, sum / (end - start))) * 32767);
            pcm[i * 2] = (byte)value;
            pcm[i * 2 + 1] = (byte)(value >> 8);
        }
        return pcm;
    }
    public static string[] Words(string text) {
        return Array.FindAll(Regex.Split(text.ToLowerInvariant(), @"[^\p{L}\p{Nd}]+",
            RegexOptions.CultureInvariant), word => word.Length > 0);
    }
    public static int Errors(string[] reference, string[] hypothesis) {
        int[,] cost = new int[reference.Length + 1, hypothesis.Length + 1];
        for (int i = 0; i <= reference.Length; i++) cost[i, 0] = i;
        for (int j = 0; j <= hypothesis.Length; j++) cost[0, j] = j;
        for (int i = 1; i <= reference.Length; i++)
            for (int j = 1; j <= hypothesis.Length; j++)
                cost[i, j] = Math.Min(Math.Min(cost[i - 1, j], cost[i, j - 1]) + 1,
                    cost[i - 1, j - 1] + (reference[i - 1] == hypothesis[j - 1] ? 0 : 1));
        return cost[reference.Length, hypothesis.Length];
    }
}
'@

function Start-BenchmarkProcess($file, $arguments) {
    $info = [Diagnostics.ProcessStartInfo]::new($file, $arguments)
    $info.UseShellExecute = $false
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    [Diagnostics.Process]::Start($info)
}

$piper = Join-Path $root 'cache\piper-native\bin\piper_exe.exe'
$voice = Join-Path $root 'model\piper\id_ID-news_tts-medium.onnx'
$probe = Join-Path $root 'target\debug\examples\voice_probe.exe'
$model = Join-Path $root 'model\whispers\ggml-base-q5_1.bin'
$rows = foreach ($reference in $references) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-BenchmarkProcess $piper ('-m "' + $voice + '" -f -')
    $audio = [IO.MemoryStream]::new()
    try {
        $errors = $process.StandardError.ReadToEndAsync()
        $process.StandardInput.WriteLine($reference)
        $process.StandardInput.Close()
        $output = $process.StandardOutput.BaseStream
        $buffer = [byte[]]::new(4096)
        $firstPcmMs = $null
        while (($read = $output.Read($buffer, 0, $buffer.Length)) -gt 0) {
            if ($audio.Length + $read -gt 2097152) { throw 'Piper WAV exceeds 2 MiB.' }
            $audio.Write($buffer, 0, $read)
            if ($null -eq $firstPcmMs -and $audio.Length -ge 48) {
                $firstPcmMs = $timer.ElapsedMilliseconds
            }
        }
        $process.WaitForExit()
        $piperMs = $timer.ElapsedMilliseconds
        if ($process.ExitCode -ne 0) { throw $errors.GetAwaiter().GetResult() }
        $pcm = [FairyVoiceBenchmark]::Pcm16($audio.ToArray())
    } finally {
        $audio.Dispose()
        $process.Dispose()
    }

    $threadOrder = if (!$Paired) { @($Threads) } elseif ([array]::IndexOf($references, $reference) % 2 -eq 0) { @(4, 2) } else { @(2, 4) }
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $pcmHash = [BitConverter]::ToString($sha.ComputeHash($pcm)).Replace('-', '') }
    finally { $sha.Dispose() }
    foreach ($trialThreads in $threadOrder) {
        $repeat = if ($Paired -and $trialThreads -eq 4 -and $reference -eq $references[0]) { ' --repeat' } else { '' }
        $process = Start-BenchmarkProcess $probe ('"' + $model + '" id --threads ' + $trialThreads + $repeat)
        try {
            $output = $process.StandardOutput.ReadToEndAsync()
            $errors = $process.StandardError.ReadToEndAsync()
            $process.StandardInput.BaseStream.Write($pcm, 0, $pcm.Length)
            $process.StandardInput.Close()
            $process.WaitForExit()
            $transcript = $output.GetAwaiter().GetResult().Trim()
            $diagnostics = $errors.GetAwaiter().GetResult()
            if ($process.ExitCode -ne 0 -or $diagnostics -notmatch 'audio_ms=(\d+) load_ms=(\d+) inference_ms=(\d+)') {
                throw 'Whisper probe failed to return benchmark timings.'
            }
            $expected = [FairyVoiceBenchmark]::Words($reference)
            $warmMs = if ($diagnostics -match 'warm_inference_ms=(\d+)') { [int]$Matches[1] }
            $null = $diagnostics -match 'audio_ms=(\d+) load_ms=(\d+) inference_ms=(\d+)'
            [pscustomobject]@{
                Threads = $trialThreads
                PcmSha256 = $pcmHash
                Reference = $reference
                Transcript = $transcript
                ReferenceWords = $expected.Length
                WordErrors = [FairyVoiceBenchmark]::Errors($expected, [FairyVoiceBenchmark]::Words($transcript))
                AudioMs = [int]$Matches[1]
                LoadMs = [int]$Matches[2]
                InferenceMs = [int]$Matches[3]
                WarmInferenceMs = $warmMs
                PiperFirstPcmMs = $firstPcmMs
                PiperMs = $piperMs
            }
        } finally {
            $process.Dispose()
        }
    }
    Write-Host "Selesai: $reference"
}

if ($Paired) {
    $summary = foreach ($group in ($rows | Group-Object Threads)) {
        $groupRows = $group.Group
        $words = ($groupRows.ReferenceWords | Measure-Object -Sum).Sum
        $errors = ($groupRows.WordErrors | Measure-Object -Sum).Sum
        $load = $groupRows.LoadMs | Measure-Object -Average -Minimum -Maximum
        [pscustomobject]@{
            Threads = [int]$group.Name
            Fixtures = $group.Count
            WordErrors = $errors
            Wer = $errors / $words
            Rtf = ($groupRows.InferenceMs | Measure-Object -Sum).Sum / ($groupRows.AudioMs | Measure-Object -Sum).Sum
            AverageLoadMs = $load.Average
        }
    }
    [pscustomobject]@{ Summary = @($summary); Rows = $rows } | ConvertTo-Json -Depth 5 |
        Set-Content -LiteralPath (Join-Path (Join-Path $root 'cache') $profile) -Encoding utf8
    $summary
    return
}

$words = ($rows | Measure-Object -Property ReferenceWords -Sum).Sum
$errors = ($rows | Measure-Object -Property WordErrors -Sum).Sum
$audioMs = ($rows | Measure-Object -Property AudioMs -Sum).Sum
$inferenceMs = ($rows | Measure-Object -Property InferenceMs -Sum).Sum
$report = [pscustomobject]@{
    Threads = $Threads
    Fixtures = $rows.Count
    Wer = $errors / $words
    WordErrors = $errors
    ReferenceWords = $words
    Rtf = $inferenceMs / $audioMs
    PiperFirstPcmMs = $rows | Measure-Object -Property PiperFirstPcmMs -Minimum -Maximum -Average
    Rows = $rows
}
$report | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path (Join-Path $root 'cache') $profile) -Encoding utf8
$report | Select-Object Fixtures, Wer, WordErrors, ReferenceWords, Rtf, PiperFirstPcmMs
