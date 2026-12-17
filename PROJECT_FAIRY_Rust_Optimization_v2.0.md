# v2.0 — Local Resource Optimization (Gate B)

Prerequisite Gate A. Preserve the completed LU baseline. Follow the [v2.0.1 migration addendum](PROJECT_FAIRY_Rust_LlamaCpp_Migration_v2.0.1.md) for M0–M6, including agent-managed installation after approval. Tune standalone llama.cpp CUDA for the remaining V3 work, reuse unaffected evidence and verify affected acceptance tests before closing Gate B. The full GUI Engine Manager follows in Gate U. Rust/GPUI overhead measured separately. Record the actual driver, engine, and GPU layers.

## Resource targets (starting points)
| Metric | Normal | Warning | Critical |
|---|---|---|---|
| available RAM | >=3 GiB | <3 sustained 15s | <2 sustained 10s |
| dedicated free VRAM | >=768 MiB | <768 10s | <384 5s/OOM |
| disk free | >=20 GiB | <15 GiB | <10 GiB |
| idle core/tray (excluding model) | target <=250 MiB private, <=3% CPU added | measure | pressure rules |
Recovery RAM>=3.5 GiB + VRAM>=1 GiB 30s; cooldown60s. Sensor unknown not zero; WDDM per-process data incomplete, use system memory + dedicated/shared + group private bytes, avoid RSS double count. Do not forcibly kill unrelated processes. Build jobs 2–4 only when enough resources; Cargo build cache monitored.

## V0–V8
- V0 baseline: actual LU settings, ctx, model hash, quant, GPU layer report, logs redacted, current CPU/RAM/disk/VRAM, model cold/warm, UI closed/open/minimized, voice. No live cloud.
- V1 observability: sysinfo + NVML or fixed nvidia-smi with timeout/backoff; sampling 2s active, 10s idle, no inference polling. Tokio telemetry bounded/droppable; cancellation and error events reliable. Record CPU, min available RAM, peak dedicated/shared GPU, latency, TTFT, usage, actual model/version/revision.
- V2 governor: Normal/Pressure/Critical/Recovery, bounded queues, one heavy logical turn, one in-flight LLM, max pending2, one CPU-heavy worker under pressure. Admission estimates peak+reserve, unknown optional heavy deferred. Stop UI always works; cancel HTTP is not proof server stopped; reconcile before another heavy job.
- V3 LLM: Qwen4B Q5 existing; test 4096 vs 2048, Flash Attention Auto/On if compatible, f16 vs Q8 KV if available, threads Auto vs6 (4/8 optional), auto GPU layers. Q4 comparable after owner-approved download or existing file. 8192 only if passes. Don't force layers 32/99, mlock or mmap tweaks by default. No fake lifecycle endpoint. Separate settings applied vs requested. Temperature baseline0.6, non-thinking if verified, chat384, voice192, reasoning768; cap input. 
- V4 voice: CPU Base vs Tiny and threads2 vs4, bounded ring, streaming sentence TTS if safe, no GPU; release owned worker after idle180s or pressure. Retain warm if headroom; avoid process reload each sentence if compatible. No voice/cloud transfer. 
- V5 memory: SQLite single writer, cache8–16MiB; lexical FTS5 top4; context4096 includes system320/tools300/history800/retrieval450/input900/output640/margin686. Clip oldest completed turns, no security policy truncation; no snapshot history. Index idle batches8; chunk200–400 tokens overlap30–50; no full home scan.
- V6 OCR/web: CPU OCR selected crop, max 1280 long edge / one capture; verify actual vision capability; no continuous screen. HTTP web only public URL, opt-in, local/private/link-local redirect blocked, timeout/size cap, source/date; no auth leaks.
- V7 GPUI: event-driven, batch text 30–100ms, 15–30FPS animation visible, freeze minimized, no blur/3D loop, telemetry render1–2s, tray optional. Measure app incremental RAM/GPU load. Rules/reminder no LLM. Profiles below.
- V8 60-min mixed/20-turn endurance, offline regression, restore and config lock after measured winner, report before/after.

| Profile | LLM | Voice | Other |
|---|---|---|---|
| Balanced | 4B ctx4096 | CPU base | OCR-first, RAG idle |
| Gaming | defer/unload only supported and safe | CPU2 threads PTT | freeze UI, pause indexing/vision/CLI |
| Workstation | 4B optional reasoning ctx8192 if fits | CPU2–4 | no concurrent models |
| Standby | no inference; unload if supported | wake optional | tray/rules, no auto probes |
Cloud permission independent of profile. LU unload unverified => manual stop/switch only. No auto kill server.

## Benchmarks and gates
Same synthetic prompt/model/template, quant/hash, context, seed if supported, output cap. 3 repetitions per variant; P95 >=20 samples. Separate cold/warm load, queue delay, TTFT final-text delta only if streaming, end-to-end throughput vs true decode tok/s. Compare actual output quality, no character-based token fabrication. Voice WER/RTF on 20 utterances. Gaming same scene/duration three runs and optional FPS median/1% low. 
Targets (not guaranteed): warm TTFT<=3s short prompt, >=10 tok/s or >=15% gain vs baseline, deterministic routing P95<=500ms, STT RTF<=0.8 and WER<=20% fixture or no regression, idle core/tray<=250MiB/3% CPU, Gaming FPS drop<=5%, no OOM/crash 60min and 20 turns. Document misses and accepted tradeoffs; security gate mandatory.
Benchmark JSON/CSV no raw personal prompt: run_id, timestamps, model/engine/version, quant/context/cache/threads/layers, cold/warm, queue_ms, ttft nullable, total_ms, tokens nullable, throughput_kind, min_ram, peak_vram/shared, cpu, fps optional, outcome, quality, error. Retain logs rotation 3x5MiB/14d; cache total512MiB; no deletion user/model files. 
Gate B: baseline+winning settings, adaptive governor, profiles, optimized voice/memory/UI, real Windows tests, before/after/rollback/report and owner accepts. Next v2.1. If already meets baseline, implement only necessary changes.
