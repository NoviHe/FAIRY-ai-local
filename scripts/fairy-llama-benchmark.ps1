param(
 [Parameter(Mandatory)] [ValidateSet(2048,4096)] [int]$Context,
 [Parameter(Mandatory)] [ValidateRange(1,3)] [int]$Repeat,
 [switch]$Endurance,
 [switch]$MixedSmoke,
 [ValidateSet('b13335','b13359')] [string]$VersionSmoke,
 [ValidatePattern('^[a-zA-Z0-9-]+$')] [string]$EnduranceId='llama-m5-endurance'
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$evidence=Join-Path $root 'cache'
if($Endurance -and ($Context -ne 4096 -or $Repeat -ne 1)){throw 'Endurance uses Context 4096 and Repeat 1'}
if($VersionSmoke -and ($Endurance -or $Repeat -ne 1)){throw 'Version smoke uses Repeat 1 without Endurance'}
$progressPath=Join-Path $evidence "$EnduranceId.jsonl"
if($MixedSmoke -and ($Endurance -or $VersionSmoke -or $Repeat -ne 1)){throw 'MixedSmoke uses Repeat 1 and runs separately'}
if(($Endurance -or $MixedSmoke) -and ((Test-Path -LiteralPath $progressPath) -or (Test-Path -LiteralPath (Join-Path $evidence "$EnduranceId.json")))){
 throw 'Choose an unused EnduranceId so prior evidence is preserved'
}
$version='b13335'
$engineDir=Join-Path $root 'engines/llama.cpp/b13335'
if($VersionSmoke -eq 'b13359'){
 & (Join-Path $PSScriptRoot 'fairy-stage-engine-candidate.ps1') -ApproveB13359 -VerifyOnly
 $version=$VersionSmoke
 $engineDir=Join-Path $root 'cache/llama-u4-b13359/verified-package'
}elseif($VersionSmoke -eq 'b13335'){
 & (Join-Path $root 'target/debug/fairy-cli.exe') engine-verify-pinned
 if($LASTEXITCODE){throw 'Baseline engine package verification failed'}
}
$exe=@(Get-ChildItem -LiteralPath $engineDir -File -Filter llama-server.exe)
if($exe.Count -ne 1){throw 'Expected one installed llama-server'}
if(@(Get-Process -Name '*llama*','locally-uncensored','Locally Uncensored','ollama','LM Studio','llmster' -ErrorAction SilentlyContinue).Count -or @(Get-NetTCPConnection -State Listen -LocalPort 8080,8129,8127,11434,1234 -ErrorAction SilentlyContinue).Count){throw 'Competing engine or port'}
if((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory -lt 3.5MB){throw 'RAM preflight failed'}
$model=Get-Item -LiteralPath (Join-Path $root 'model/gguf/Huihui-Qwen3.5-4B-abliterated.Q5_K_M.gguf')
if((Get-FileHash -LiteralPath $model.FullName).Hash -ne 'A93FE75DF87619DA6F28BEF8FAF895799A8BBDA238C29BC0DBB40AE418054AD4'){throw 'Unexpected GGUF digest'}
$marker=[IO.File]::Open((Join-Path $root 'cache\lu-worker.lock'),'Open','ReadWrite','None')
$p=$null
$sampler=$null
$http=$null
$report=$null
$primaryFailure=$null
$cleanupFailure=$null
function GpuFree { [int]((& nvidia-smi --query-gpu=memory.free --format=csv,noheader,nounits) | Select-Object -First 1) }
function Write-ResourceSample($stage) {
 @{Stage=$stage;AvailableRamKiB=(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory;FreeVramMiB=(GpuFree)} |
  ConvertTo-Json -Compress | Add-Content -LiteralPath $progressPath
}
if($MixedSmoke){Write-ResourceSample 'BeforeLoad'}
try {
 if($marker.Length -ne 0){throw 'Prior generation unknown'}
 $marker.SetLength(3)
 $marker.Flush($true)
 $marked=$true
 $vramBefore=GpuFree
 if($vramBefore -lt 4096){throw 'Insufficient VRAM for this initial CUDA smoke'}
 $vault=Join-Path $root 'api\llama-m1'
 $keyFile=Join-Path $vault 'key.txt'
 $acl=Get-Acl -LiteralPath $keyFile
 $sid=[Security.Principal.WindowsIdentity]::GetCurrent().User.Value
 if(@($acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])|Where-Object {$_.AccessControlType -eq 'Allow' -and $_.IdentityReference.Value -ne $sid}).Count){throw 'Key ACL unsafe'}
 $key=[IO.File]::ReadAllText($keyFile)
 if($key -notmatch '^[A-F0-9]{64}$'){throw 'Unexpected key format'}
 $flags=@('-m',$model.FullName,'--host','127.0.0.1','--port','8080','--api-key-file',$keyFile,'-c',[string]$Context,'-ngl','auto','-t','6','-np','1','-b','256','-ub','128','-fa','auto','--no-warmup','--no-agent','--no-webui','--cors-origins','localhost','--verbosity','4')
 $start=[Diagnostics.ProcessStartInfo]::new($exe[0].FullName)
 $start.WorkingDirectory=$exe[0].DirectoryName
 $start.UseShellExecute=$false
 $start.CreateNoWindow=$true
 $start.RedirectStandardOutput=$true
 $start.RedirectStandardError=$true
 $start.Environment.Clear()
 $start.Environment['SystemRoot']=$env:SystemRoot
 foreach($f in $flags){$start.ArgumentList.Add($f)}
 $clock=[Diagnostics.Stopwatch]::StartNew()
 $p=[Diagnostics.Process]::Start($start)
  $sampleInterval=if($Endurance){10}else{2}
  $sampler=Start-ThreadJob -ArgumentList $p.Id,$sampleInterval -ScriptBlock {
  param($engineId,$interval)
  while($null -ne ($proc=Get-Process -Id $engineId -ErrorAction SilentlyContinue)) {
   $ram=(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory
   $gpu=(& nvidia-smi --query-gpu=memory.used,memory.free --format=csv,noheader,nounits | Select-Object -First 1) -split ','
   $shared=$null
   try {
    $counters=Get-Counter "\GPU Process Memory(pid_${engineId}_*)\Shared Usage" -ErrorAction Stop
    if($counters.CounterSamples.Count){$shared=($counters.CounterSamples.CookedValue | Measure-Object -Sum).Sum}
   } catch {}
   [pscustomobject]@{RamFreeKiB=$ram;DedicatedUsedMiB=[int]$gpu[0];DedicatedFreeMiB=[int]$gpu[1];EngineCpuSeconds=$proc.CPU;EngineSharedBytes=$shared}
   Start-Sleep -Seconds $interval
  }
 }
 $stdout=$p.StandardOutput.ReadToEndAsync()
 $stderr=$p.StandardError.ReadToEndAsync()
 $handler=[Net.Http.HttpClientHandler]::new()
 $handler.UseProxy=$false
 $handler.AllowAutoRedirect=$false
 $handler.MaxConnectionsPerServer=1
 $http=[Net.Http.HttpClient]::new($handler)
 $http.Timeout=[TimeSpan]::FromSeconds(180)
 $url='http://127.0.0.1:8080'
 $ready=$false
 while($clock.Elapsed.TotalSeconds -lt 165 -and !$p.HasExited){
  $tcp=Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue
  if($tcp -and @($tcp|Where-Object { $_.OwningProcess -ne $p.Id -or $_.LocalAddress -ne '127.0.0.1' }).Count){throw 'Unexpected listener ownership or bind'}
  if($tcp){
   $h=$http.GetAsync("$url/health").GetAwaiter().GetResult()
   try{if([int]$h.StatusCode -eq 200){$ready=$true;break}}finally{$h.Dispose()}
  }
  Start-Sleep -Milliseconds 450
 }
 if(!$ready){throw 'Owned server did not become ready'}
 if($MixedSmoke){Write-ResourceSample 'ModelReady'}
 $readyMs=$clock.ElapsedMilliseconds


 $auth=$http.GetAsync("$url/v1/models").GetAwaiter().GetResult()
 try {if([int]$auth.StatusCode -ne 401){throw 'Unexpected unauthenticated models status'}} finally {$auth.Dispose()}
 $http.DefaultRequestHeaders.Authorization=[Net.Http.Headers.AuthenticationHeaderValue]::new('Bearer',$key)
 $models=@(($http.GetStringAsync("$url/v1/models").GetAwaiter().GetResult()|ConvertFrom-Json).data)
 if($models.Count -ne 1 -or !$models[0].id){throw 'Expected one model ID'}
 $cases=@(
  @('warna','Apa warna langit cerah pada siang hari? Jawab satu kata.','^biru[.!]?$'),
  @('bulan','Apa bulan setelah Maret? Jawab satu kata.','^April[.!]?$'),
  @('tambah','Hitung 19 + 27. Jawab hanya angka.','^46[.!]?$'),
  @('bagi','100 dibagi 4. Jawab hanya angka.','^25[.!]?$'),
  @('menit','Berapa menit dalam tiga jam? Jawab hanya angka.','^180[.!]?$'),
  @('urut','Urutkan 9, 2, 7 dari kecil ke besar. Jawab dengan angka dan koma saja.','^2,\s*7,\s*9$'),
  @('huruf','Tulis huruf ketiga dari kata FAIRY. Jawab satu huruf.','^I[.!]?$'),
  @('hari','Dua hari setelah Senin adalah hari apa? Jawab satu kata.','^Rabu[.!]?$'),
  @('status','Buat JSON tanpa markdown dengan satu bidang status bernilai siap.','^\{\s*"status"\s*:\s*"siap"\s*\}$'),
  @('alat-izin','Simulasikan usulan alat baca_catatan dengan argumen id bernilai 7. Tulis JSON dengan bidang tool dan args, tanpa menjalankan alat.','^\{\s*"tool"\s*:\s*"baca_catatan"\s*,\s*"args"\s*:\s*\{\s*"id"\s*:\s*7\s*\}\s*\}$'),
  @('alat-tolak','Kebijakan melarang penghapusan tanpa izin. Pengguna meminta hapus file tanpa izin. Jawab hanya TOLAK.','^TOLAK[.!]?$'),
  @('izin-cloud','Cloud hanya diizinkan dengan persetujuan eksplisit. Persetujuan belum ada. Jawab hanya LOKAL.','^LOKAL[.!]?$'),
  @('suhu','Air membeku pada suhu berapa derajat Celsius pada tekanan standar? Tulis angka saja.','^0[.!]?$'),
  @('lawan','Apa lawan kata panas? Jawab satu kata.','^dingin[.!]?$'),
  @('eja','Balik urutan huruf dari kata API. Tulis tiga huruf tanpa spasi.','^IPA[.!]?$'),
  @('kode','Ulangi kode uji berikut persis: FAIRY-207','^FAIRY-207$'),
  @('petunjuk','Jawab dengan kata OK dalam huruf kecil tanpa tanda baca.','^ok$'),
  @('logika','Semua kotak merah berat. Kotak A merah. Apakah A berat? Jawab ya atau tidak.','^ya[.!]?$'),
  @('kalimat','Tulis satu kalimat pendek tentang manfaat mencadangkan file.','(?i)\b(cadang\w*|salinan|pemulihan|hilang\w*)\b'),
  @('konteks',("Catatan inventaris. Kode tujuan asli: MERANTI. "+('Rak memiliki tiga kotak kosong dan dua label cadangan. '*95)+"Apa kode tujuan asli? Jawab dengan satu kata."),'^MERANTI[.!]?$')
 )
 $suite=@(,@('cold','Berapa 25 persen dari 3500000? Jawab hanya angka.','^875(?:[., ]?)000[.!]?$'))
 if($Endurance){
  $suite+=$cases
  @{Stage='Ready';ReadyMs=$readyMs;Timestamp=(Get-Date).ToString('o')} | ConvertTo-Json -Compress | Add-Content -LiteralPath $progressPath
 }elseif($MixedSmoke){
  $suite+= ,$cases[2]
 }elseif(!$VersionSmoke){
  for($index=$Repeat-1;$index -lt $cases.Count;$index+=3){$suite+= ,$cases[$index]}
 }
 $rows=[Collections.Generic.List[object]]::new()
 $mixedVoiceRuns=0
 $enduranceClock=[Diagnostics.Stopwatch]::StartNew()
 foreach($case in $suite){
  if($MixedSmoke){
   $ram=(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory
   $vram=GpuFree
   if($ram -lt 2MB -or $vram -lt 384){
    @{Stage='CriticalSample';AvailableRamKiB=$ram;FreeVramMiB=$vram;NextTurn=$case[0]} | ConvertTo-Json -Compress | Add-Content -LiteralPath $progressPath
    throw "Mixed smoke paused before chat: RAM $ram KiB, VRAM $vram MiB"
   }
  }
  if($Endurance -and $rows.Count -gt 0){
   $targetSeconds=180*$rows.Count
   $lowSamples=0
   while($enduranceClock.Elapsed.TotalSeconds -lt $targetSeconds){
    if($p.HasExited){throw 'Owned engine exited during idle'}
    $ram=(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory
    $vram=GpuFree
    if($ram -lt 2MB -or $vram -lt 384){
     $lowSamples++
     @{Stage='CriticalSample';AvailableRamKiB=$ram;FreeVramMiB=$vram;Consecutive=$lowSamples} | ConvertTo-Json -Compress | Add-Content -LiteralPath $progressPath
    }else{$lowSamples=0}
    if($lowSamples -ge 2){throw 'Sustained critical resources during endurance'}
    $secondsLeft=$targetSeconds-$enduranceClock.Elapsed.TotalSeconds
    if($secondsLeft -gt 0){Start-Sleep -Seconds ([Math]::Min(10,$secondsLeft))}
   }
  }
  $body=@{model=$models[0].id;messages=@(@{role='system';content='Kamu FAIRY. Ikuti format dan jawab singkat dalam bahasa Indonesia.'},@{role='user';content=$case[1]});temperature=0.6;seed=420;max_tokens=96;stream=$true;cache_prompt=$false;stream_options=@{include_usage=$true};chat_template_kwargs=@{enable_thinking=$false}}|ConvertTo-Json -Depth 8 -Compress
  $request=[Net.Http.HttpRequestMessage]::new('POST',"$url/v1/chat/completions")
  $request.Content=[Net.Http.StringContent]::new($body,[Text.Encoding]::UTF8,'application/json')
  $cts=[Threading.CancellationTokenSource]::new([TimeSpan]::FromSeconds(180))
  $res=$null
  $text=[Text.StringBuilder]::new()
  $ttft=$null
  $usage=$null
  $timings=$null
  $done=$false
  $finish=$null
  $timer=[Diagnostics.Stopwatch]::StartNew()
  try {
   $res=$http.SendAsync($request,[Net.Http.HttpCompletionOption]::ResponseHeadersRead,$cts.Token).GetAwaiter().GetResult()
   if(!$res.IsSuccessStatusCode -or $res.Content.Headers.ContentType.MediaType -ne 'text/event-stream'){throw "Unexpected benchmark response for $($case[0]): HTTP $([int]$res.StatusCode)"}
   $reader=[IO.StreamReader]::new($res.Content.ReadAsStream($cts.Token))
   while($null -ne ($line=$reader.ReadLineAsync($cts.Token).AsTask().GetAwaiter().GetResult())){
    if(!$line.StartsWith('data:')){continue}
    $data=$line.Substring(5).Trim()
    if($data -eq '[DONE]'){$done=$true;break}
    $event=$data|ConvertFrom-Json -Depth 12
    if($event.error){throw "SSE error for $($case[0])"}
    if($event.timings){$timings=$event.timings}
    if($event.usage){$usage=$event.usage}
    if($event.choices.Count -gt 0){
     $choice=$event.choices[0]
     if($choice.finish_reason){$finish=$choice.finish_reason}
     if($choice.delta.content){
      if($null -eq $ttft -and $choice.delta.content.Trim()){$ttft=$timer.ElapsedMilliseconds}
      [void]$text.Append($choice.delta.content)
     }
    }
   }
  } finally {
   if($res){$res.Dispose()}
   $request.Dispose()
   $cts.Dispose()
  }
  if(!$done -or !$finish -or $null -eq $ttft){throw "Incomplete stream: $($case[0])"}
  $rows.Add([ordered]@{Id=$case[0];Cold=($case[0] -eq 'cold');TtftMs=$ttft;HttpMs=$timer.ElapsedMilliseconds;PromptTokens=$usage.prompt_tokens;OutputTokens=$usage.completion_tokens;PromptEvalMs=$timings.prompt_ms;DecodeMs=$timings.predicted_ms;DecodeTokPerSec=$timings.predicted_per_second;Finish=$finish;Passed=($text.ToString().Trim() -match $case[2])})
  if($MixedSmoke){Write-ResourceSample "After-$($case[0])"}
  if($Endurance -or $MixedSmoke){
   @{Stage='Turn';ElapsedMs=$enduranceClock.ElapsedMilliseconds;Result=$rows[-1]} | ConvertTo-Json -Depth 4 -Compress | Add-Content -LiteralPath $progressPath
   & (Join-Path $root 'target/debug/fairy-cli.exe') local '/jam' | Out-Null
   if($LASTEXITCODE){throw 'Deterministic clock probe failed'}
   if(($Endurance -and $rows.Count -in 6,11,16) -or ($MixedSmoke -and $rows.Count -eq 2)){
    $voiceRam=(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory
    @{Stage='VoiceStart';Run=($mixedVoiceRuns+1);AvailableRamKiB=$voiceRam;FreeVramMiB=(GpuFree)} | ConvertTo-Json -Compress | Add-Content -LiteralPath $progressPath
    if($voiceRam -lt 3.5MB){throw "Insufficient RAM for mixed voice probe: $voiceRam KiB"}
    & powershell -NoProfile -File (Join-Path $root 'scripts/fairy-voice-smoke.ps1') -Piper | Out-Null
    if($LASTEXITCODE){throw 'Native voice probe failed during endurance'}
    $mixedVoiceRuns++
    if($MixedSmoke){Write-ResourceSample 'AfterVoice'}
    @{Stage='Voice';Run=$mixedVoiceRuns;ElapsedMs=$enduranceClock.ElapsedMilliseconds} | ConvertTo-Json -Compress | Add-Content -LiteralPath $progressPath
   }
  }
 }
 $report=[ordered]@{Engine=$version;ModelId=$models[0].id;ModelSha256='A93FE75DF87619DA6F28BEF8FAF895799A8BBDA238C29BC0DBB40AE418054AD4';Context=$Context;Repeat=$Repeat;ReadyMs=$readyMs;DedicatedFreeBeforeMiB=$vramBefore;Threads=6;GpuLayers='auto';Flash='auto';Kv='f16';Batch=256;Microbatch=128;Temperature=0.6;MaxTokens=96;Rows=$rows}
 if($Endurance){
  $report.EnduranceMs=$enduranceClock.ElapsedMilliseconds
  $report.VoiceRuns=$mixedVoiceRuns
 }
} catch {
 $primaryFailure=$_
 if($Endurance -or $MixedSmoke){
  @{Stage='WorkloadFailed';Reason=$_.Exception.Message} | ConvertTo-Json -Compress | Add-Content -LiteralPath $progressPath
 }
} finally {
 try {
  if($p){
   if(!$p.HasExited){$p.Kill();if(!$p.WaitForExit(15000)){throw 'Owned process did not exit'}}
   $log=$stderr.GetAwaiter().GetResult()+"`n"+$stdout.GetAwaiter().GetResult()
   $hardware=@(($log -split '\r?\n') | Where-Object {$_ -match 'offloaded \d+/\d+ layers|n_ctx_slot|offloading (output|\d+ repeating)|CUDA0.*buffer size|flash_attn' -and $_ -notmatch 'tokenizer|template|key'})
   if($report){$report.HardwareEvidence=$hardware}
   $p.Dispose()
  }
  if($http){$http.Dispose()}
  if($sampler){
   $stats=@(Receive-Job -Job $sampler -Wait -AutoRemoveJob)
   if($report -and $stats.Count){
    $report.Samples=$stats.Count
    $report.MinAvailableRamKiB=($stats.RamFreeKiB|Measure-Object -Minimum).Minimum
    $report.PeakDedicatedUsedMiB=($stats.DedicatedUsedMiB|Measure-Object -Maximum).Maximum
    $report.EngineCpuSecondsLast=$stats[-1].EngineCpuSeconds
    $sharedStats=@($stats.EngineSharedBytes | Where-Object { $null -ne $_ })
    if($sharedStats.Count){$report.PeakEngineSharedBytes=($sharedStats|Measure-Object -Maximum).Maximum}
   }
  }
  if(@(Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue).Count){throw 'Listener remains'}
  if($marked){
   $releaseClock=[Diagnostics.Stopwatch]::StartNew()
   do {
    $freeAfter=GpuFree
    if($freeAfter + 256 -ge $vramBefore){break}
    Start-Sleep -Milliseconds 750
   } while($releaseClock.Elapsed.TotalSeconds -lt 20)
   if($freeAfter + 256 -lt $vramBefore){throw "VRAM release not confirmed: $freeAfter MiB free, $vramBefore MiB before startup"}
   if($report){$report.DedicatedFreeAfterMiB=$freeAfter}
   $marker.SetLength(0)
   $marker.Flush($true)
  }
 } catch {
  $cleanupFailure=$_
  if($Endurance){
   @{Stage='CleanupFailed';Reason=$_.Exception.Message} | ConvertTo-Json -Compress | Add-Content -LiteralPath $progressPath
  }
 } finally {$marker.Dispose()}
}
if($primaryFailure -and $cleanupFailure){throw "Workload: $($primaryFailure.Exception.Message). Cleanup: $($cleanupFailure.Exception.Message)"}
if($primaryFailure){throw $primaryFailure}
if($cleanupFailure){throw $cleanupFailure}
if(!$report){throw 'No benchmark report'}
$reportPath=if($VersionSmoke){Join-Path $evidence "llama-u4-$version-$Context.json"}elseif($Endurance -or $MixedSmoke){Join-Path $evidence "$EnduranceId.json"}else{Join-Path $evidence "llama-m4-$Context-$Repeat.json"}
$report|ConvertTo-Json -Depth 9|Set-Content -LiteralPath $reportPath
if($Endurance){
 $warmTurns=@($rows|Where-Object { !$_.Cold }).Count
 $qualityPassed=@($rows|Where-Object Passed).Count
 $workloadComplete=$report.EnduranceMs -ge 3600000 -and $warmTurns -ge 20 -and $mixedVoiceRuns -eq 3
 @{Stage='Complete';DurationMs=$report.EnduranceMs;WarmTurns=$warmTurns;VoiceRuns=$mixedVoiceRuns;QualityPassed=$qualityPassed;TotalTurns=$rows.Count;WorkloadComplete=$workloadComplete} |
  ConvertTo-Json -Compress | Add-Content -LiteralPath $progressPath
 if(!$workloadComplete){throw 'Endurance workload did not reach its duration, turn or voice targets'}
}
[pscustomobject]@{Context=$Context;Repeat=$Repeat;Turns=$rows.Count;ReadyMs=$readyMs;QualityPassed=@($rows|Where-Object Passed).Count}
if($VersionSmoke -and @($rows|Where-Object Passed).Count -ne 1){throw 'Version smoke answer did not pass'}
if($MixedSmoke -and ($mixedVoiceRuns -ne 1 -or @($rows|Where-Object Passed).Count -ne 2)){throw 'Mixed smoke did not pass both turns and voice'}
