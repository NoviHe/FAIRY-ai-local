# v1.0 — Rust Foundation (Gate A)

Goal: rebuild the working application from Python into a native Rust core + GPUI desktop without losing data or features. Keep old project intact until owner accepts migration. This phase is NOT assumed complete just because old Python version worked. Read RUST_GPUI_ARCHITECTURE.md.

## F0 — Audit (read-only)
Inventory actual old repo, status, schema, entrypoint, installed LU and voice, model IDs, permissions, logs redacted, Windows version/GPU driver/disk. Check Rust/MSVC/SDK. Prepare feature parity matrix with existing/new/unsupported. Historical PC: Ryzen 5 3600XT, 16 GB RAM, RTX 2060 6 GB; RAM available 3.11 GiB and drive C: free 21.78 GiB were old measurements. Do not assume present. Ask approval for repo path, dependencies, data migration, build/cache size. No cloud or hardware change.

## F1 — Rust skeleton and GPUI proof
- New repository or owner-approved branch/project path; do not overwrite Python app. Bootstrap Cargo workspace minimal types/core/inference/ui/desktop+CLI. Pin verified GPUI revision and Rust target/toolchain; lock deps; package build jobs 2 initially. GPUI window/button/input/event and DPI smoke on actual Windows; no inference yet.
- UI separate from async worker, event-based updates, bounded command/event channels. Test cancellation and closure. If GPU/GPUI build fails, keep CLI proof and report blocker, not silently substitute framework.
- Config DTO, error enum, secrets handling, log redaction, feature flags; default offline. Create tracker from template.

## F2 — Chat and local adapter
- Interface LocalInference designed now for v2.1 (probe/list/complete and optional lifecycle). LU first: GET /v1/models, POST /v1/chat/completions, GET /lu/v1/docs if runtime supports; exact ID discovery, loopback Bearer key, no port 8127. Historic model lu/Huihui-Qwen3.5-4B-abliterated.Q5_K_M. Use 4096 context target and actual applied setting; nonstream initially, optional SSE after test.
- System prompt: FAIRY, Indonesian natural, address Master, concise confident analytic dry humor, distinguish facts/unknown, no tool success claim without evidence. Policy independent of persona. Cap user context/history; 512 output target configurable; no hidden reasoning storage. Handle 401, connection refused, malformed response, timeout, cancel. One in-flight request. 20 warm turns, offline test when disconnected by user.
- GUI chat sessions with status, streaming if verified, text input, copy, cancel; keyboard accessible. Don't load LLM in GPUI process.

## F3 — Memory and safe migration
New SQLite location and migration journal as Rust architecture. Read old schema with permission; consistent backup and dry-run mapping. Import new DB transactionally, preserve IDs/source/consent/timestamp. Row counts/hash checks; verify old DB unchanged, repeat import idempotent. Provide export/restore. Do not move credentials. Memory add/list/edit/delete with preview; recall top 3–4 max 450 tokens with FTS5 or lexical fallback; distinguish facts and history. Confirm edits/delete. Test restart, conflicts, index consistency and prompt injection. Optional documents RAG, source citations.

## F4 — Local tools and telemetry
Implement Rust registry with typed enums, strict validation, policy independent. get_system_status: CPU, RAM, storage, uptime, NVIDIA VRAM/temperature if valid, timestamp, null if sensor unavailable. Clock/date/timezone Asia/Jakarta; list/read approved workspace, create note no overwrite; open Notepad/Calculator/Explorer via fixed allowlist; no arbitrary terminal. Confirm side-effect action with exact target/args and TTL; revalidate path scope, reject reparse/junction/traversal/ADS/hardlinks. Use non-elevated Windows account. UIA read-first, click/type only explicit approved controls; no credentials, system settings or elevated UI. Write safety tests. No auto-close apps.

## F5 — Voice offline
Rust native capture/playback + CPU STT/TTS adapter per architecture. Use native whisper.cpp compatible multilingual Base (Tiny fallback) and native Piper with an Indonesian voice. FAIRY Rust has no Python dependency. Check formats/licenses; no automatic download. Device SteelSeries Sonar historically works, enumerate and verify. PTT, VAD, half duplex, mute, transcript, audio cleanup. 20 Indonesian spoken fixtures, WER/RTF and first audio measurement. Wake word optional after noise tests, push-to-talk if unavailable. Voice does not authenticate sensitive actions. Audio not retained by default.

## F6 — Reminders, UI/tray, vision
Rule-based scheduler, SQLite reminder state UTC + Asia/Jakarta, once on restart overdue, cooldown 10min on pressure warnings. No periodic inference. UI state/permission/status panel, original 2D animation, tray and autostart optional with verification. OCR/UIA first from selected screenshot on explicit request; crop, 1 image, private discard. Native vision only when model/projector/API tested; mark unsupported if not. Web research opt-in (no cloud inference in this phase), source/date; no leak tokens/internal network. Accessibility/resize/DPI/windows close. 
## F7 — Release/rollback
Cargo fmt/check/test, actual Windows build and smoke, backup verification, 20 turns/20 voice samples, denied actions, memory persistence, cancel, reminders restart. UI remains responsive. No claim from Linux/mocks alone. Record actual commands/results in docs/FAIRY_PROGRESS.md. Keep old project available; only switch startup after owner accepts. Optional features may be explicitly deferred, safety and data preservation cannot.
Gate A: working Rust desktop + CLI harness, valid LU adapter, local persona/memory/voice/tools, no regressions in mandatory features, migration evidence and rollback. If native voice is unavailable, report F5 and Gate A as blocked pending a native solution. Next v2.0.
