# PROJECT FAIRY — Rust llama.cpp Migration v2.0.1 (Gate B addendum)
Status: PROPOSED; owner selected llama.cpp as primary target; no Windows implementation or benchmark performed.
Hardware: Windows x64 | Ryzen 5 3600XT (6C/12T) | RTX 2060 6 GB | 16 GB DDR4 3066 MT/s | SATA SSD. Existing model: Huihui-Qwen3.5-4B-abliterated.Q5_K_M.gguf (verify actual filename/hash/metadata). No hardware upgrade.

## 0. Precedence and resume
This is a narrow change to the R1 Rust pack, not a new project. Current owner-reported phase is v2.0; actual completed V0–V8 work must be read from repo docs/FAIRY_PROGRESS.md and git status. Do not mark Gate A/B passed from conversation alone, reset history, rerun finished tasks unnecessarily, or restart F0. This addendum supersedes R1 AGENTS.md and v2.0/v2.1 only where primary backend, order of provider migration and LU regression requirements conflict; all safety, approvals, data, test and resource constraints remain. Owner's target is llama.cpp, not Ollama. Hybrid v3.0 and resilience v3.1 remain later and unchanged except backend-neutral references. No new cloud request. No delete/uninstall LU or model files as part of this gate. 
- If V0 already measured, preserve its baseline. If not, measure LU only if available and approved; record unavailable/NA rather than reinstall it. Do not run simultaneous engines.
- Insert M0–M6 at current safe V2.0 boundary, before final V8 endurance signoff. Preserve existing V1/V2/V4–V7 components and resume unfinished work after migration; V3 now tunes llama.cpp. Rerun affected integration tests only plus mandatory gate acceptance.
- Gate U v2.1 now hardens generic trait and verifies llama.cpp as primary with safe switching fixtures/legacy LU if still approved. Ollama/LM Studio remain optional, no mandatory installs. If LU is retired, note owner-approved legacy exception with rollback evidence; do not fake real alternate switching. Gate A and normal B/U/C/D order unchanged.
- Do not overwrite AGENTS.md blindly. Merge the five bullets in section 11 after reviewing actual repo; use this document in Codex alongside active blueprint. All approvals documented, no edits/install/process changes until approved per AGENTS.

## 1. Architecture
GPUI UI -> Core orchestrator/policy -> ResourceGovernor -> LocalInference adapter -> loopback HTTP -> owned llama-server CUDA -> one GGUF.
Core continues to own single FAIRY identity, system prompt, memory, streaming state, tools, consent, logs. Voice CPU, platform, DB and hybrid contracts unchanged. Shared OpenAI-style HTTP/SSE parsing reused only if tests pass; remove LU namespace/port assumption from core, not all legacy code. No linked llama C++/FFI, no Docker/WSL prerequisite, no whole Zed workspace. Separate engine crash boundary. Single model server, no router mode initially. No automatic alternate downloads or cloud switching.
  
## 2. Files (map to actual repository, do not create parallel app)
- crates/fairy-inference/src/{lib.rs,provider.rs,llama_cpp.rs}: adapter and verified capabilities. existing lu.rs legacy only, shared transport reused. If current structure differs, map paths before changes.
- crates/fairy-core/src/{engine_manager.rs,resource_governor.rs}: owned process lifecycle, serialized admission, profile gates and effective state. Actual crate names from inventory. No new daemon unless necessary.
- config/default.toml: provider selector, no user paths/secrets hardcoded; config migration preserves unknown keys where feasible; backup first; legacy LU selectable until owner retires.
- crates/fairy-ui: provider label/status, configured vs applied, start/stop control, no engine logic in UI thread.
- tests/fixtures/{llama_health,models,chat,stream,errors}/: synthetic API fixtures; test executable fake child for lifecycle.
- docs/FAIRY_PROGRESS.md, docs/benchmarks/ and docs/ENGINE_SETUP.md: actual versions/checks/hashes, milestone and rollback evidence.

## 3. M0 — read-only audit / M1 — approved installation
M0: git status/diff, phase log, cargo metadata no dependency fetch if possible, rustc -Vv, existing adapter and process ownership, config/DB paths without exposing secrets. Read-only Windows nvidia-smi, GPU driver/CUDA compatibility, RAM/VRAM/disk; LU model path from configured app, SHA256 and size (hash only with resource headroom). Identify GGUF architecture, chat template, tokenizer and optional matching vision projector. Back up FAIRY config and memory using existing safe strategy; no DB rewrite. Existing C: previously 21.78 GiB free: remeasure and prefer approved 512 GB SATA SSD if space. Explicitly verify what already exists; stop if unknown. 
M1: obtain approved official prebuilt Windows x64 CUDA release and companion CUDA runtime assets if required by that release; pin tag/build/commit, verify upstream published checksum if available and record local SHA256; validate provenance. Do not invent asset names CUDA version/min driver; check release notes and local driver/--help. Extract to approved engine folder (e.g. drive with more space). Keep DLLs together and controlled CWD, no PATH/registry changes by default; no admin, no CUDA Toolkit installation unless necessary and separately approved. No model redownload by default, use existing compatible GGUF read-only, confirm template. If in-use LU storage unsuitable, choose owner-approved copy location, hash-match, keep original. If old GGUF unsupported or poor output, propose official Qwen3.5 4B Q4_K_M download (approval, source, quant, size and license).
M1 prerequisites: stop/unload LU only with consent and after idle; verify no old model resident and no competing GPU workload; port 8080 free or choose another allowed loopback port; use nvidia-smi and known process status, not a guessed 9-layer count from history. No kill of unrelated or unidentified processes. Run --version and --help, record flags and build. Note latest upstream docs can differ from pinned build.
Manual smoke example (PowerShell; example paths must be replaced; no secrets inline):
```powershell
$engine = 'D:\FAIRY\engines\llama.cpp\llama-server.exe'
$model = 'D:\AI\models\Huihui-Qwen3.5-4B-abliterated.Q5_K_M.gguf'
$keyFile = 'D:\FAIRY\private\llama-key.txt' # generated securely; owner-only ACL; do not share
& $engine --version
& $engine --help
# Use only flags verified in the chosen executable. Start with engine defaults for cache/offload.
& $engine -m $model --host 127.0.0.1 --port 8080 --api-key-file $keyFile -c 4096 -ngl auto -t 6 -np 1 -b 256 -ub 128 -fa auto
```
If -ngl auto not recognized, omit to use verified automatic/default behavior or choose a measured bounded value; never force all/99/32 without capacity test. Do not set mlock, disable mmap, draft, huge ctx or enable internal tools by default. If available and verified, add -ctk q8_0 -ctv q8_0 with Flash Attention compatible; test f16 vs Q8 separately. Use actual model/template-specific reasoning setting only after verification (do not assume --reasoning-budget 0 disables all thinking or infer from hidden output). Start with no vision projector if text-only benchmark; vision optional and depends on verified matching projector and headroom. Capture startup layer/CPU/GPU details; GPU backend detection not proof of full offload.

## 4. M2 — HTTP and adapter
Root URL http://127.0.0.1:8080, API prefix /v1. Use actual discovered exact model ID, not assumed filename or LU ID. Separate local credentials from LU/9Router, use secure storage; server key file ACL owner-only, no repo/log/executable commandline key. Bind loopback only, reject redirects, proxy, non-loopback custom targets unless explicitly revisited; no LAN/firewall opening; auth separate even loopback. Disable server-side agent, MCP, built-in tools, web exposure and downloads; tool execution only in Rust. Health public by design; never expose it beyond loopback. 
| API | Contract |
|---|---|
| GET /health | 503 loading, 200 ready; readiness not residency proof for optional sleeping server |
| GET /v1/models | discover model ID; list not proof of load or free VRAM |
| POST /v1/chat/completions | messages, temperature, max_tokens, stream; Bearer if key configured |
| SSE chat response | incremental delta; preserve UTF-8 split chunks, finish_reason/DONE/errors; separate reasoning and final |
| GET /props, /metrics, /slots | optional only if verified, no unnecessary exposure; do not assume enabled |
No use of Ollama /api/ps/keep_alive, LU routes, or undocumented stop endpoint. Router load/unload APIs and sleep-on-idle are version-dependent; deferred unless runtime verified and expressly chosen. 
Smoke in separate PowerShell using owner-only file (don't print key or full request headers):
```powershell
$root = 'http://127.0.0.1:8080'
$headers = @{ Authorization = 'Bearer ' + (Get-Content -LiteralPath $keyFile -Raw).Trim() }
Invoke-RestMethod -Uri "$root/health" -TimeoutSec 5
$models = Invoke-RestMethod -Uri "$root/v1/models" -Headers $headers -TimeoutSec 10
$models.data | Select-Object id
# Set $modelId explicitly to exact discovered ID, don't guess.
$body = @{ model = $modelId; messages = @(@{role='system';content='Kamu FAIRY. Jawab singkat dalam bahasa Indonesia.'},@{role='user';content='Berapa 25 persen dari 3500000?' }); temperature = 0.6; max_tokens = 384; stream = $false } | ConvertTo-Json -Depth 8
$result = Invoke-RestMethod -Uri "$root/v1/chat/completions" -Headers $headers -ContentType 'application/json' -Method Post -Body $body -TimeoutSec 180
$result.choices[0].message.content
```
Set $keyFile separately in this shell and $modelId after discovery. Verify 401 for protected endpoint without key; do not use /health for that test. Never paste actual secrets to Codex/chat. 
Rust contracts (adapt existing types; sketch, not compilable drop-in):
```rust
enum BackendId { Lu, LlamaCpp, Ollama, LmStudio }
enum EngineState { Stopped, Starting, Loading, Ready, Busy, Draining, Stopping, Failed, Unknown }
struct LocalModelRef { backend: BackendId, id: String, digest: Option<String> }
// Existing LocalInference interface: probe, list_models, complete/stream,
// capabilities, cancel best-effort; lifecycle manager separate for owned process.
```
Use current reqwest/Tokio stack, no additional runtime. Bounded payload and stream line sizes, connect/read/deadline, cancellation token, normalized typed errors, metrics nullable. No lock across await. Optional tool calling only with real template/capability tests and strict allowlist/schema; invalid output cannot invoke tools. Preserve conversation and personas outside engine. Synthetic config (names map to repo schema, not tested config):
```toml
[inference]
backend = "llama_cpp"
server_root = "http://127.0.0.1:8080"
model_id = "" # fill from /v1/models after probe
credential_ref = "fairy/llama/local"
[engine.llama_cpp]
management = "owned_process"
executable = "" # approved absolute path
model_path = "" # approved absolute path
context = 4096
gpu_layers = "auto"
threads = 6
parallel = 1
batch = 256
ubatch = 128
flash_attention = "auto"
kv_type_k = "f16"
kv_type_v = "f16"
idle_seconds = 300
auto_start = false
```
Candidate Q8 KV after benchmark, not assumed applied. Keep options typed; no unrestricted extra args from user/model/web. Use std::process/tokio::process Command argument arrays, canonical executable/model allowed paths, sanitize inherited secrets/env, bounded stdout/stderr without prompt/key logging; child CWD trusted. Windows job object optional after capability test, owned process tree only. Do not adopt existing PID based on name. External manually managed server never stopped automatically.

## 5. M3 — lifecycle / governor
State flow Stopped -> Starting/Loading -> Ready -> Busy -> Ready -> Draining -> Stopping -> Stopped; Failed/Unknown explicit. Reserve resources and serialize transition with one admission lease. Start only approved configured engine with verified former residency empty; no duplicate launch if port busy. Poll health with bounded backoff only while starting, distinguish 503 from crash/timeout. No unbounded retries. Cancel inference client + reconcile actual server slot/owned process status; disconnected HTTP not proof of completion. For resource pressure or shutdown, stop admitting job, let finish or cancel approved owned work, drain, request supported graceful shutdown if available; otherwise owner-approved owned-child termination policy after timeout, never unrelated process. Confirm exit and release VRAM, retry at most once after cooldown only if policy allows. If state unknown refuse next LLM; Essential deterministic tools remain. On crash, present reason; no silent cloud. Idle unload default proposal 300s (measure cold-start tradeoff) via stopping owned idle process or separately verified sleep feature (never both lifecycle owners). No forced shutdown when other client active or ownership unclear. User can choose warm model vs unload; bounded max one process/model, max one heavy turn, pending2. Critical memory prevents new inferencing, no OS/pagefile changes. Same historical V2 governor thresholds: available RAM warning <3 GiB for 15s, critical <2 for 10s; free dedicated VRAM warning <768 MiB 10s critical <384 MiB 5s/OOM; disk <15/<10 GiB. Recovery RAM>=3.5 GiB + VRAM>=1 GiB for 30s, cooldown60s; unknown not zero; do not claim thresholds guarantee fit, use admission headroom. UI reports active vs configured, effective context/quant/layers when known, errors and load times; Stop remains available.
Profiles:
- Balanced: ctx4096, one local 4B, voice CPU on demand, idle TTL if approved.
- Pressure: defer heavy jobs, ctx2048 on next idle reload; no live profile mutation unless supported.
- Gaming: drain then exit owned engine if authorized, no LLM resident; deterministic tools, optional CPU PTT, freeze animation.
- Standby: no LLM resident after approved idle policy; Essential mode continues.
- Workstation: ctx8192/Thinking only after measured feasibility; external tasks optional later with explicit consent.

## 6. M4 — measurements and optimization
Do not assume faster than LU. Keep old baseline V0. Compare same existing file/hash, chat template, effective context/sampling, prompt/output budgets, hardware background/voice/rendering. Do not conflate backend and quant; compare Q4 vs Q5 only separately and after approval. Start Q5 existing 4096 f16 auto offload, change one variable at a time: ctx2048/4096, KV f16/Q8, Flash Auto/On, threads4/6/8 or Auto, batch256/128 vs 128/64 (if memory pressure). Preserve quality. Q4_K_M candidate if Q5 has excessive CPU offload, errors or latency. Avoid arbitrary 8192 until lower context passes. Use one prompt set (20 mixed Indonesian chat, reasoning, instruction following, tool JSON including deny cases, long context). 3 measured cold/warm repeats per configuration, P95 only with enough samples >=20. Use actual server timings or official bench binary --help verified; true decode tok/s vs total tokens/elapsed labeled separately; TTFT first final-text delta not reasoning; if token counter absent NA. Capture min available RAM, peak dedicated/shared VRAM, CPU, load ms, prompt eval, generation, actual layer count (unknown if unavailable), version, exact flags, model/hash, quality and errors. V2 targets (aspirational not promises): >=10 decode tok/s or >=15% gain vs comparable baseline, warm TTFT<=3s short prompt, no OOM/crash 20 turns + 60 min, deterministic P95<=500ms, idle core<=250MiB private & <=3% added CPU, gaming FPS drop<=5% relative to measured baseline. Preserve previous voice WER/RTF target and UI responsiveness.
Reject profile if output malformed/repeated, basic tool validity regresses, UI freezes, resource critical persists, OOM, or voice fails; document tradeoffs if aspirational goal unmet. If llama.cpp stable but slower, owner chooses whether control is worth tradeoff; rollback always safe. No fabricated metrics. Store synthetic bench CSV/JSON without prompts/keys and retention from V2. Keep pending queue bounded.

## 7. M5 — regression and safety tests
Mock fixtures: ready/loading/timeout/401/404/503, invalid model ID, malformed JSON, disconnect/mid SSE + split UTF-8, reasoning-only, missing usage, prompt too long, invalid tool call/replay denied, cancellation and late events, duplicate start/port conflict, failed engine exit, unknown residency; process ownership/child only, telemetry unknown and critical, offline behavior. Test config migration/rollback no key logs. User memory SQLite backup/row count and recall parity; do not modify old DB. Existing text chat/voice PTT/Piper, monitoring/notes/app launch (approval unchanged), GPUI responsive on actual Windows. Real offline smoke with network disabled by user or approved method; no change to OS/network without permission. Exact model ID used. After drain/unload/reload check known GPU memory release, 20 turns and 60 min, idle/Gaming, no heavy simultaneous model. If tests cannot run on Windows, mark NOT_RUN and do not certify. Standard cargo fmt/check/clippy/test according to repo policy and resource budget (jobs2 initially; no build while engine/game busy). No untrusted raw shell actions.

## 8. M6 — activation, rollback and retirement
Approval required before flipping config default to llama_cpp. Atomic config backup (no secrets), last-known-good paths/flags/model digest/version; restore previous config on failure after ensuring active model unloaded. If legacy LU present and owner approves, restore LU loopback route/credential reference and test original model only after confirmed empty llama.cpp, no simultaneous inference. Otherwise restore previous verified llama.cpp profile or Essential Mode until owner chooses; keep LU offline. Preserve model file and DB, do not delete. Exit tests actual process/port known; no auto cloud. LU uninstall is a separate owner-requested post-gate operation only after backup and confirming model location unaffected; never remove a shared GGUF path or user data. 
Migration M gate: actual Windows CUDA use, chat + streamed final, tool policy unchanged, one engine resident, empty confirmation, offline and voice regressions pass, measured V2 benchmarks and rollback validated, owner accepts. Gate B concludes after remaining V phases and V8, not after install. 
Next: V2.1 universal adapter/provider capability and switch-state hardening; optional Ollama/LM Studio later only by approval. Then V3.0 hybrid; V3.1 offline resilience. Keep model independent of backend.

## 9. Acceptance tracking
| Phase | Evidence to attach | Initial status |
|---|---|---|
| M0 | actual phase/tree, baseline, paths/version/inventory; no secret | NOT_STARTED |
| M1 | approved release and hash, CUDA/device/layers, health | NOT_STARTED |
| M2 | API smoke, adapter tests, no LU logic in core | NOT_STARTED |
| M3 | one owned process, release after each managed turn, profile/pressure drain, cancel reconciliation | VERIFIED_PASS |
| M4 | 4096/2048 measured CSV, 4096 Balanced candidate, strict-output findings carried into M5 | VERIFIED_PASS |
| M5 | unit/Windows regressions, 20 turns and 60 min, physical offline | PARTIAL |
| M6 | approved desktop default and live smoke pass, Essential verified, physical offline open | PARTIAL |
Record status and evidence in existing docs/FAIRY_PROGRESS.md; actual current progress unknown here. Report files changed, tests pass/fail/not run, actual metrics/NA, risks, rollback, next action and approval.

## 10. Official references
- https://github.com/ggml-org/llama.cpp/releases — approved pinned binary release, exact compatible assets to verify.
- https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md — flags (GPU layers auto/all, -np slots, -fa on/off/auto, K/V cache types, api-key-file), health, chat, optional lifecycle.
- https://github.com/ggml-org/llama.cpp — core source and build docs.
Docs checked 15 Dec 2026 per conversation date. Upstream master is not a dependency pin. Confirm installed build help and API actual behavior; none of these commands were run against the user's Windows machine.

## 11. AGENTS.md minimal merge (review before editing)
- Owner selected llama.cpp CUDA external process as primary local provider during v2.0.1; LU legacy rollback only until separate retirement approval. Keep Qwen3.5 4B and core/voice/DB/UI intact.
- Insert M0–M6 from PROJECT_FAIRY_Rust_LlamaCpp_Migration_v2.0.1.md before completing V8/Gate B; resume verified actual V-phase, no full restart. Gate U uses llama.cpp as primary; other engines optional, record any approved legacy exception.
- Use pinned official binary, one owned llama-server process, one resident model, loopback/auth, no engine built-in agent/tools or automatic cloud. No permanent engine assumptions in core.
- Benchmark Q5 existing then optional Q4, tune measured ctx/cache/layers/threads; preserve existing governor, safety, approval and test rules.
- No LU data removal, model download, install, config flip, process stop or next gate without required approval. Do not recursively delegate to Codex/AGY.

## 12. First prompt to Codex CLI
Baca AGENTS.md, docs/FAIRY_PROGRESS.md, PROJECT_FAIRY_Rust_Optimization_v2.0.md dan PROJECT_FAIRY_Rust_LlamaCpp_Migration_v2.0.1.md. Saya memilih llama.cpp CUDA standalone sebagai backend utama FAIRY, bukan LU atau Ollama. Progress masih V2.0; verifikasi fase aktual repo dan jangan ulang yang sudah selesai. Perlakukan addendum sebagai keputusan pemilik yang memperbarui pilihan backend dan urutan migrasi saja. Mulai M0 audit read-only (status git, struktur adapter, data/config, versi engine, model, disk/RAM/VRAM, progress V0–V8). Buat rencana perubahan minimum, daftar file, risiko, rollback, hasil audit dan urutan M1–M6. Jangan edit, install/download, hentikan proses, pindahkan/menghapus model, ubah konfigurasi, akses cloud atau jalankan benchmark berat tanpa izin sesuai AGENTS.md. Setelah saya menyetujui, lakukan tahap satu per satu. Pertahankan Rust + GPUI, persona, memory, voice, tools, resource governor dan roadmap hybrid; jalankan tests aktual Windows, catat hasil jujur di progress. Selesaikan Gate B sebelum lanjut U.
