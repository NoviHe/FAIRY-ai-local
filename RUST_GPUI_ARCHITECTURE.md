# FAIRY — Rust + GPUI Technical Architecture (R1)

## 1. Design constraints
- Native Rust desktop, GPUI sebagai framework tampilan; bukan webview, Electron atau fork Zed. UI orisinal berkarakter FAIRY: gelap, aksen cyan/violet, bentuk inti geometris, tidak memakai artwork/suara ZZZ.
- Windows x64 primary. Ryzen 5 3600XT, RAM 16 GB, RTX 2060 6 GB. GPUI GPU-accelerated tetap memakai resource grafis; ukur overhead, jangan mengasumsikan Rust otomatis lebih cepat dari Python atau UI bebas VRAM.
- Rust application, inference tetap out-of-process melalui HTTP. Jangan compile llama.cpp ke aplikasi atau mengelola CUDA sendiri pada MVP. Backend engine dapat diganti. Gunakan Rust + GPUI dan binary/library native untuk STT/TTS. Python dilarang sebagai dependensi development, build, test, runtime, tooling migrasi, dan voice. Proyek dan database Python lama hanya referensi read-only untuk paritas dan migrasi.
- Model utama Qwen3.5 4B GGUF Q4_K_M/Q5_K_M pemenang benchmark, satu model resident. LU terlebih dahulu, nanti Ollama/LM Studio/llama.cpp. Tidak unduh model tambahan tanpa izin.
- Local-first personality, memory, tools; external delegation dengan approval. Forge no API; capability probe versions. No admin, arbitrary shell, broad permission, auto failover to cloud.

## 2. GPUI feasibility gate
GPUI official docs: https://gpui.rs/docs/installation/ dan https://gpui.rs/docs/platforms/windows/; upstream https://github.com/zed-industries/gpui. Docs menyebut Windows MSVC build tools, Windows SDK, native Win32 platform/backend Direct3D 11/DirectWrite. Pastikan Windows build, driver, Rust toolchain dan actual upstream GPUI revision compatible. Jangan mengandalkan API contoh versi lain. Zed Windows build guide https://github.com/zed-industries/zed/blob/main/docs/src/development/windows.md adalah referensi troubleshooting, bukan instruksi clone/build seluruh Zed.
- Read-only prerequisites: `rustc -Vv`, `cargo -V`, `rustup show`, `where.exe cl`, `where.exe link`, disk free, OS build, GPU driver. Jika cl/link tidak terlihat, cek Developer PowerShell; jangan install tanpa izin. Cek Rust target x86_64-pc-windows-msvc dan SDK.
- Pilih GPUI release atau commit yang kompatibel dari upstream docs; pin semua GPUI crates pada versi/revision yang sama. Gunakan gpui_platform jika versi yang dipilih memerlukannya, dengan pola standalone resmi. Jangan hardcode API contoh tanpa build. Jangan menggunakan dependensi Git HEAD floating.
- Minimal smoke: window, text input, button, async simulated event -> render result, close/reopen, DPI scaling, keyboard focus, Windows accessibility yang tersedia. Run actual Windows + GPU. Jika gagal, catat error linker/GPU/toolchain; fix versi atau defer UI sementara dengan CLI harness Rust. Jangan ganti framework tanpa izin.
- Hindari full Zed workspace build; Cargo target dir dapat sangat besar. Disk historis C: 21.78 GiB bebas, verifikasi dulu. Batasi jobs build awal 2–4, hindari build sambil inference/game aktif; gunakan Cargo cache tanpa menghapus milik proyek lain. Pin Cargo.lock dan toolchain setelah proof.

## 3. Workspace structure (usulan, minimal dulu)
```text
Project-FAIRY-Rust/
  AGENTS.md
  Cargo.toml                 # virtual workspace
  Cargo.lock
  rust-toolchain.toml        # after successful toolchain selection
  crates/
    fairy-types/            # DTOs, errors, ids, policy types; no UI
    fairy-core/             # orchestrator, bounded scheduler, router, governor
    fairy-inference/        # LocalInference trait, LU adapter, later alternatives
    fairy-memory/           # SQLite persistence, migration, lexical retrieval
    fairy-platform/         # Windows telemetry, process, file scope, UIA
    fairy-voice/            # capture/STT/TTS, half-duplex, worker ownership
    fairy-hybrid/           # external adapters, consent, quota (phase C)
    fairy-ui/              # GPUI views, presentation only
  apps/
    fairy-desktop/src/main.rs
    fairy-cli/src/main.rs  # smoke/bench harness, not separate always-on process
  config/
    default.toml
    persona.txt
    permissions.toml
  migrations/
  tests/fixtures/
  scripts/
  docs/FAIRY_PROGRESS.md
```
Do not create every crate on day one; start types/core/inference/ui + app; split as coupling grows. Dependency direction types <- core and adapters; UI depends on core commands/events; no GPU/backend logic in rendering; no cyclic crate dependencies. All public interfaces documented and typed. No network request, database heavy query, subprocess wait on GPUI UI thread.

## 4. Candidate crates and approach (verify compatibility before pin)
| Purpose | Candidate | Constraint |
|---|---|---|
| UI | gpui, gpui_platform if required | pin compatible revision, no Zed fork |
| async | tokio, tokio-util CancellationToken, channels | one runtime in worker; no nested block_on on UI |
| HTTP | reqwest + chosen TLS backend, serde/serde_json | separate local/cloud clients; limits; streaming probe |
| database | rusqlite + bundled SQLite if approved | test FTS5 availability; one writer |
| config | serde, toml | schema validation; no secrets |
| logs/errors | tracing, tracing-subscriber, thiserror | no raw prompts/keys; rotate |
| audio | cpal (capture/playback), hound for WAV | WASAPI/device probe, safe resampling |
| host | sysinfo, windows/windows-sys | Windows feature gating; safe wrapper around FFI |
| GPU metrics | NVML wrapper or fixed nvidia-smi subprocess | nullable WDDM data, no guessed values |
| OCR/UIA | Windows APIs via windows crate or scoped local OCR | verify installed languages/compatibility |
| secrets | project-local credential files in `api/` | restrict Windows ACLs and exclude from Git, logs, backups and release bundles |
| testing | cargo test, mock HTTP fixtures | no real cloud by default |

Do not bundle extra framework (Tauri, Electron, Bevy, heavyweight agent orchestration). No forced crate versions guessed. Resolve by actual Cargo metadata, licenses, Windows compile, minimal feature sets.

## 5. Runtime topology and typed contracts
```mermaid
flowchart TD
 U[GPUI: state and commands] --> K[Core orchestrator]
 K --> P[Local policy + consent]
 P --> S[Resource governor and bounded scheduler]
 S --> L[Universal local inference adapter]
 L --> B[One backend process, one model]
 S --> M[SQLite worker]
 S --> V[CPU voice and OCR worker]
 S --> T[Windows scoped tools]
 S --> E[Optional external adapter]
 E --> C[Codex / AGY / 9Router]
 K --> Q[Event channel]
 Q --> U
```
Use immutable request snapshot + job_id; async UI sends command over bounded channel with nonblocking try_send; worker returns typed progress/final. Batch token updates 30–100ms, guarantee final/error/approval events delivered; bounded/droppable telemetry/progress distinct from reliable control. Never hold locks across awaits or call UI state from background thread; marshal updates via GPUI supported context/executor for pinned version, cx.notify after actual state changes. UI thread owns entity/state; core owns scheduler and policy. SQLite actor executes synchronous DB work off UI/runtime; one writer, transaction and backup. CPU heavy workers offload using bounded blocking tasks; no spawn_blocking unlimited. Cancel token per job, deadline, graceful teardown. External/LLM request serial gate: max one heavy logical turn; never run two backend LLMs concurrently.

Sketch (pseudo Rust interfaces, not drop-in code; pin crates and compile during phase):
```rust
enum AppCommand { Submit(UserRequest), Approve(ApprovalId), Deny(ApprovalId),
                  Cancel(JobId), SetMode(Mode), RefreshStatus }
enum AppEvent { Status(StatusSnapshot), Delta(JobId, String),
                ApprovalRequired(ApprovalPreview), Completed(JobId, TaskResult),
                Failed(JobId, AppError), ProviderChanged(ProviderState) }
enum Mode { Offline, Hybrid, Developer, Gaming, Standby, Essential }
enum Capability { Unknown, Documented, RuntimeVerified, Unsupported }
struct ModelRef { backend: BackendId, id: String }
struct InferenceRequest { model: ModelRef, messages: Vec<Message>, max_output_tokens: u32 }
struct InferenceResult { final_text: String, usage: Option<Usage>, status: JobState }
```
Separate domain error: Unauthorized, Unsupported, ResourcePressure, Timeout, Cancelled, RateLimited, QuotaExhausted, Protocol, Network, Uncertain, Io. Never render tool success unless result verified. External provider output untrusted. No arbitrary path/shell in LLM JSON. User approval single-use binds job ID, destination, scope/file hashes, exact action, TTL, policy version.

## 6. UI plan
- Desktop: three regions: left chat/session/status/settings, center chat and minimal original AI core waveform, right telemetry/active task; collapsible panels, resize/DPI responsive. Show backend/model/provider, online/offline/essential, usage known/unknown, active job and latency. Chat entry with PTT, mute, cancel, send. Clear approval dialog preview (scope, provider, payload, costs unknown, permitted actions). Model settings show active vs configured and runtime capability, never toggle engine from unverified API.
- State: Idle, Listening, Transcribing, Routing, Thinking, AwaitingApproval, Delegating, Executing, Speaking, Paused, Error; explicit fallback reason. Stop/cancel always reachable, keyboard focus, screen reader support where framework verified. Tray/autostart optional after native Windows probe; normal account, user opt-in. 15–30 FPS max for visual animation; event-driven, no animation minimized, avoid expensive blur; measure dedicated/shared VRAM baseline with UI open/closed.
- Do not copy ZZZ assets. Use original design; no unnecessary decorative labels. Provide simple CLI harness when GUI build fails, retain GPUI as target.

## 7. Inference / native voice / persistence
- LU historical loopback Bearer API 8129 /v1; no direct engine internals. Alternate adapters documented v2.1. HTTP client no redirects/proxy for loopback, explicit host/path allowlist, separate auth; no LAN open. Parse SSE/NDJSON incremental by delimiter with byte limits, distinguish reasoning vs final; nonstream fallback if unsupported.
- Voice: use native CPU whisper.cpp and Piper binaries or libraries with CPAL capture and playback. Check installed executable/help and supported voice; whisper.cpp multilingual base compatible ggml model distinct from faster-whisper assets. Do not assume same model files interchangeable. Check license/format and offline resources; download after approval. Prefer CPAL capture input native format -> mono 16k resample; bounded ring, VAD end 700ms, max 15s; STT on demand, no GPU; Piper id_ID-news_tts-medium if model/voice verified, stdout/temp WAV bounded and safe, playback sample rate from model. Half-duplex, mute wake during playback. Wake custom Hey Fairy only after false-wake tests; bounded worker optional, PTT fallback. References https://github.com/ggml-org/whisper.cpp and https://github.com/OHF-Voice/piper1-gpl.
- Windows platform: use safe allowlisted app IDs -> fixed absolute executable or documented Windows API; Explorer at SystemRoot root; no shell; canonical workspace path, deny absolute user path/traversal/reparse/junction/ADS/hardlink, check final handle and scope where feasible, create_new no overwrite. UI Automation read/select safe controls, no credential/admin/terminal automation, click/type confirmation. Never use raw model shell or admin.
- Keep FAIRY Rust project-owned files under the project root (D:\FAIRY-Rust). Use `model/whispers/` for Whisper, `api/` for provider credentials (LU already uses `api/lu_api_key.txt`), `data/memory.db` for SQLite, and `logs/`, `cache/`, `workspace/`, and `backups/` for runtime files. No AppData or user-profile fallback. Keep credentials, models, private data, and generated output out of Git.
- The old Python DB at `%LOCALAPPDATA%/ProjectFAIRY/data/memory.db` is a read-only migration source. With approval, take a consistent backup under the Rust project root and import transactionally, preserving IDs, consent, source and timestamps. Record schema version and migration journal. Verify counts, hashes, idempotency, recall and rollback. Exclude credentials and raw audio. Leave the old Python workspace intact.
- SQLite memory: explicit consent, parameterized queries, FTS5 top 3–4/450 token; fallback lexical. Separate history, facts, knowledge cache, reminders, deferred jobs. WAL appropriate, one writer, busy timeout, transaction; tests for CRUD/restart/delete/index and restore.

## 8. Build/release gates
After owner approval and toolchain verified, commands from repo root: cargo check --workspace; cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings (only after dependency/warning baseline understood); cargo test --workspace; cargo build --release -p fairy-desktop (actual target name). Gate actual GPUI Windows smoke. Use cargo build -j 2 or env CARGO_BUILD_JOBS=2 initially, increase only if resource headroom; no full clean without consent. Offline dependency cache build optional after fetch with approval. Do not use cargo update automatically.
Mock HTTP fixtures, simulated provider failures, fake clocks and sensors, fixture DB. Actual Windows smoke and real inference benchmark required; no test claiming Windows verified from Linux/mock. Packaging executable plus necessary runtime assets, model files external, licenses and setup doc; no bundle API secrets/private records. User controls startup.
