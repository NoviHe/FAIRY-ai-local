# PROJECT FAIRY — GUI Engine Manager (v2.1 addendum)

Status: owner approved concept; not implemented. Windows x64, Ryzen 5 3600XT, RTX 2060 6 GB, RAM DDR4 16 GB 3066 MT/s. Native Rust + GPUI. No hardware upgrade. llama.cpp CUDA primary backend; Qwen3.5 4B local brain; one local model resident.

## 1. Scope and sequence

Read AGENTS.md, docs/FAIRY_PROGRESS.md, active Rust Optimization v2.0, PROJECT_FAIRY_Rust_LlamaCpp_Migration_v2.0.1.md and Rust Universal v2.1. This addendum supplements them; it does not start a separate project or invalidate completed milestones. Owner reported v2.0 in progress. Respect current actual repo status and approval gates.
- V2.0.1 M0–M6: Codex with owner approval prepares official pinned llama.cpp binary once, validates hardware and CUDA, reuses existing GGUF, connects API and adds low-level owned EngineManager plus minimal GPUI status/start/stop. No need for manual user installation if Codex can do the approved work. Alternatively register a manually extracted existing engine.
- Finish remaining V2.0 and Gate B, including actual Windows benchmark and rollback.
- V2.1 E0–E5: extend the same manager with GPUI installer, registry, model selection, version choice and safe rollback. Integrate into U phases (don't duplicate adapters). llama.cpp only mandatory; Ollama/LM Studio future optional. Engine update check/manual approval management after initial engine works; no auto install/download on startup.
- V3.0 Hybrid and V3.1 Resilience remain unchanged. No new cloud inference or replacement of FAIRY local brain.
- If an existing implementation satisfies the requirement, reuse it and record verification. Do not overwrite AGENTS.md, data, model, engine or prior code. Change only relevant references in AGENTS and README after approval.

## 2. Architecture and ownership

GPUI Engine Settings -> typed commands -> EngineManager / ResourceGovernor -> LocalInference adapter -> llama-server.exe (owned child) -> GGUF. Separate EngineInstaller worker interacts with approved official release metadata and artifacts; no downloader logic in LLM/core or rendering. ModelRegistry references local GGUF and metadata. No FFI, Electron, Tauri, Docker or additional always-on runtime. GPUI thread never blocks on network, hashing, disk, wait or process. Existing Tokio worker and bounded event channels reused. GUI sends intent, receives progress/error; backend enforces permission independently of GUI. No model prompt can install, run shell or update binaries.

Suggested modules, map onto current structure:
- fairy-inference: existing llama_cpp adapter, capability probe, shared typed contracts.
- fairy-core: engine_manager (reuse v2.0.1), engine_registry, install_plan, model_registry, governor.
- fairy-platform: secure filesystem staging + Windows process/job ownership, existing protected secret store.
- fairy-ui: settings/engine, settings/models, settings/resources; status and consent view.
- optional internal engine installer module with streamed archive/download/hash functions; choose dependencies after Cargo review and licensing, no separate crate unless justified.

Use existing LocalInference trait independent of installer. Keep installer file/network APIs separate from cloud inference. Example typed application messages (sketch, map actual Rust types):
```rust
enum EngineCommand {
    Detect, PreviewInstall(ReleaseId), ApproveInstall(ApprovalId),
    CancelInstall(JobId), RegisterExisting(PathBuf), SelectVersion(VersionId),
    SelectModel(ModelId), Start, Stop, TestConnection, Rollback
}
enum InstallState {
    NotInstalled, Planning, AwaitingApproval, Downloading, Verifying,
    Extracting, Validating, Installed, Cancelled, Failed
}
// EngineState (Stopped/Starting/Loading/Ready/Busy/Draining/Stopping/Failed/Unknown)
// remains separate from InstallState. A version can be installed but not active.
```
All network/file/executable parameters from validated plan, never unrestricted string/shell; approvals bound to release tag, asset IDs and expected digests, exact folder/size/action/TTL; changed plan requires fresh confirmation. No auto retry on ambiguous install.

## 3. Storage and configuration

Use the existing FAIRY project root for settings, engine versions, staging, logs and credentials. Reference the existing model in place. Moving these files to a different root requires owner approval. Example:
```text
<engine-root>/llama.cpp/<pinned-tag>/llama-server.exe + release DLLs
<engine-root>/.staging/<job-id>/
<model-root>/existing-file.gguf (reference only by default)
<project-root>/config/engine-registry.json
<project-root>/config/default.toml
<project-root>/logs/
```
Registry records exact version/build, architecture/backend, manifest of files and digests, origin, verification result, installed path, active vs desired, last known good, ownership. Atomic writes; backup config before changes. API keys protected store or approved owner-only file with ACL; not in TOML, commandline, repo, logs. Custom path file picker allows existing GGUF by reference, no duplicate copy or automatic redownload. Resolve canonical file handle, scoped path, extension/metadata/size check, SHA256 on demand only if enough resources. Unknown GGUF architecture/template or projector mismatched => disable affected capability and explain. Voice/storage data migration not part of this task. Engine folder writable only by intended owner, do not run admin. 
Disk limits inherited V2; calculate peak compressed + extracted + previous version + safety reserve BEFORE approval, handle unknown sizes by conservative refusal. Default warning below15 GiB, critical below10 GiB. Use owner-selected SSD only; do not delete user/model files to make space.

## 4. Installer workflow (E1)

1) Detect OS/architecture, available NVIDIA device/driver via existing telemetry or approved fixed nvidia-smi, free disk and installed engine registry. No OS/driver/CUDA Toolkit mutation. Existing binary can be registered with explicit owner trust, path/manifest/hash and --version/--help validated.
2) Explicit Check versions action only online with consent. Official GitHub source ggml-org/llama.cpp releases (https://github.com/ggml-org/llama.cpp/releases). For automated metadata use documented GitHub REST GET /repos/ggml-org/llama.cpp/releases or GET /repos/ggml-org/llama.cpp/releases/tags/{tag}; public unauthenticated limits/403/429 handled, offline/manual registration alternative. Never assume latest auto-selected, exact CUDA/Windows asset filename/version or availability. Pin tag, asset ID, exact URL, architecture, runtime companion, size, SHA256 digest. Filter verified official stable Windows x64 CUDA assets compatible with installed driver. If no known-compatible manifest, block and provide manual official release link, not silent CPU downgrade or arbitrary third-party executable. Prefer curated verified version manifest, no floating master/nightly by default.
3) Show install preview (version, official origin, files, bytes, peak disk, target, GPU backend, verification source and any missing checksum). User confirms specific plan, can cancel. TLS verification on; allowlist official GitHub metadata/download hosts and necessary verified GitHub release asset redirects, don't send credentials cross-host; reject arbitrary redirects, private IP destinations, non-HTTPS. Bounded timeouts and size; rate limit and progress. No extra telemetry or cloud prompts.
4) Download to private .part staging; stream hash, never execute incomplete artifact. SHA256 compare with trusted expected release asset digest or maintainer-published checksum. Computed hash alone is not authenticity. If trusted digest missing, automated install blocks; offer separate manually approved provenance workflow with clear limitations, not fake verified. Hash mismatch => fail, preserve active engine, cleanup only installer-owned staging per policy. 
5) Extract only into new staging dir, safe ZIP validation: no absolute/UNC/drive paths, parent traversal, symlinks/reparse/junctions, ADS, case-insensitive collisions, reserved names or path escaping, hardlinks, special entries; bounded file count/decompressed bytes and expansion ratio; refuse ambiguous archive. Keep DLLs bundled together with executable, trusted working dir. No scripts, no arbitrary files executed, no PATH/registry/services. Validate expected executable and runtime manifest with --version/--help under owned process with timeout and no secrets. A full CUDA smoke test needs selected compatible GGUF and governor approval, never run alongside another engine.
6) Commit staged version directory and registry only after validation. Install does not imply start; user confirms activation. Atomic rename on same volume where possible; on failure preserve current known good; handle locked Windows files by deferring rather than force. Preserve at most explicitly approved previous version for rollback, no automatic deletion. Recovery on next launch reconciles owned staging/registry safely without running unknown binaries.

## 5. GPUI view (E2/E3)

Settings > AI Engine (native GPUI):
- engine selector (llama.cpp default), installed version, active version, configured/applied profile, Not installed/Installed/Ready/Busy/Error, hardware/driver/VRAM/RAM and free disk (unknown rendered N/A).
- Install engine button when missing; preview consent sheet; stateful byte progress, Cancel, retry only after explicit action, offline "Register existing" file picker. Show clear checksum/compatibility failure without secret/raw prompt.
- Manage versions: check, choose approved candidate, update, rollback. Controls disabled during unsafe process state, pending install, unknown ownership or critical resources.
- Model picker: browse GGUF, exact discovered model ID, quant/context, compatible projector if needed, read-only model path, no download unless separate consent. Auto Configure suggests (never silently applies) effective options; separate Apply and restart preview.
- Profile settings: Balanced context4096, pressure2048 on next idle reload, Q5 existing initial vs optional Q4 benchmark, GPU layers Auto, threads6 initial, FA Auto, default f16 KV then tested Q8, parallel1, batch256/micro128 initial, idle300s proposal. Safe editing with explicit validation; no fake capability. Voice CPU. Gaming/Standby release owned model after drain, local deterministic tools continue; no always-resident duplicate model.
- Start, Stop, Test Connection buttons wired to actual engine manager and capability probe. Test Connection not automatic generation; actual synthetic chat benchmark opt-in separate. A readiness probe via /health and /v1/models when installed server available, no stale success. Use /v1/chat/completions only when explicitly needed. 
- Distinguish Cancel install (only installer-owned staging), Stop generation (reconcile slot), Stop engine (owned child after drain) and Close GUI. UI thread event-driven, batch updates, no animation needed for progress. Installer logs bounded, no tokens, full prompt or private paths sent remotely.

## 6. Update and rollback (E4)

Installed engine should run fully offline without release API or sign-in; no background update checks default. Explicit Check updates while online, only metadata. Download approved candidate preferably when inference idle and resource check passes. Existing engine may remain installed but never load two models simultaneously. Keep active profile/last known good while staging. Candidate activation: wait active job idle, drain, stop owned old engine, verify residency/port/VRAM empty, start candidate, verify health/auth/model ID, CUDA use and synthetic smoke; if fails, stop owned candidate, confirm empty, restore previous config/version with approved rollback. No arbitrary kill, no force overwrite DLLs, no auto update chain. LU remains legacy rollback only until separate retirement. Offline failure -> Essential Mode if no known good local engine; do not send anything cloud automatically. No mandatory network to start an installed engine. 
Model changes similarly planned and serialized; one resident LLM. Tool and permission policy remain in Rust, do not enable llama-server built-in agents/MCP. Endpoint loopback only with separate secret, no LAN, no server tools. Pin version; never download executable in model context.

## 7. Implementation steps and acceptance (E0–E5)

| Step | Result | Status |
|---|---|---|
| E0 | inventory existing V2.0.1 engine manager and GUI; plan minimal diffs | NOT_STARTED |
| E1 | registry, release metadata/verified install plan + staging + manual registration | NOT_STARTED |
| E2 | GPUI installer progress, consent, cancel, offline/error UI | NOT_STARTED |
| E3 | model/engine settings integration, start/stop/test and resource profiles | NOT_STARTED |
| E4 | version management, explicit update and rollback | NOT_STARTED |
| E5 | end-to-end Windows smoke and Gate U acceptance with evidence | NOT_STARTED |

Tests: mock official release metadata (404/403/429/offline/missing digest/asset mismatch), corrupt/partial download, invalid TLS/redirect, checksum mismatch, ZIP traversal/oversize/duplicate paths, disk full, permission denied, cancel, interrupted staging, registry atomic rollback, DLL missing/incorrect CUDA device, port conflict, owned vs unrelated process, startup health 503 and timeout, missing auth, multi-engine rejection, offline start with previously installed binaries, load/cancel/reconcile, failed update returns known good, model selection no duplicate; test no real downloads by default. Test actual Windows real install once only after consent, startup, several synthetic requests (Gate B full 20 turns/60 min remains mandatory), actual VRAM/RAM/CPU and responsive GPUI, no admin/no secrets and offline operation. GPU driver mismatch shows error, not hidden fallback. Use existing cargo fmt/check/clippy/test; cap jobs2 and avoid concurrent inference during builds if resources low. Record actual output and NOT_RUN for untested items. No fabricated metrics. Gate U only after owner acceptance and existing universal requirements; if alternative backend skipped by owner, mark optional/real switch not validated.
 
## 8. Codex CLI prompt

Baca AGENTS.md, docs/FAIRY_PROGRESS.md, V2.0 Optimization, V2.0.1 llama.cpp Migration dan addendum Engine Manager v2.1 ini. Saya menyetujui konsep GUI Engine Manager. Saya tidak ingin menginstal llama.cpp secara manual kecuali diperlukan. Pada V2.0.1, setelah M0 audit dan persetujuan rencana aktual, siapkan binary resmi Windows x64 CUDA yang compatible/pinned, gunakan GGUF lama jika cocok, uji backend dan minimal GUI status/start/stop. Jangan mengulang pekerjaan yang selesai. Selesaikan Gate B sebelum membangun installer GUI lengkap. Pada V2.1, implementasikan E0–E5 dengan Rust + GPUI native: register existing, install/update/rollback berbasis persetujuan, model picker, konfigurasi dan process lifecycle yang aman. Pertahankan universal architecture, model lokal Qwen3.5 4B, satu model resident, persona/memory/voice/tools dan roadmap hybrid. Gunakan rencana perubahan minimum; jangan instal/download, edit, stop proses, migrasi/hapus data, ubah driver/OS atau melakukan cloud request tanpa approval sesuai AGENTS.md dan batas scope. Laporkan bukti, hasil test, risiko dan next step. Tidak ada otomatisasi dari prompt model.

## 9. References
- https://github.com/ggml-org/llama.cpp/releases
- https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md
- https://docs.github.com/en/rest/releases/releases
- https://docs.github.com/en/rest/releases/assets
API metadata includes asset name, size, browser_download_url and digest when available; verify actual release and pinned executable. No release selection or installer execution was performed in this planning step.
