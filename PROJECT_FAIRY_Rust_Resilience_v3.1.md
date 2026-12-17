# v3.1 — Resilient Hybrid Intelligence (Gate D)

Final stage after Gates A B U C. Reuse the existing Rust scheduler, provider adapters, policy, SQLite and governor. No second queue/policy system. Basic safe offline fallback already mandatory in H2. Extend graceful degradation, quota, knowledge cache and deferred recovery. No hardware upgrade or extra model required.

## Backup layers
L0 Rust deterministic tools (clock/status/reminders/approved workspace and apps).
L1 local Qwen3.5 4B through selected universal adapter.
L2 SQLite/FTS5 knowledge and user memory with provenance.
L3 external intelligence (optional). No internet => L0–L2. If local backend/model unavailable too, Essential Mode L0/cache lookup (no fabricated general answer). Alternate local backend only known unloaded, configured/verified and authorized per U. No automatic external fallback. Multiple models never loaded simultaneously.
## Availability and fallback
Separate network (manual offline, unknown, provider reachable/unreachable) from provider availability (available/unknown/auth_required/rate_limited/quota_exhausted/cooldown/unavailable) and job (submitted/running/partial/uncertain/failed/deferred). 9Router loopback health != upstream healthy; 429 not always quota exhausted. TTL readiness60s, no idle completion probes, no outbound probes in Offline. On 3 consecutive failures circuit open120s or longer verified Retry-After/reset. Half-open non-generative probe or authorized synthetic test, not spam. 
| Case | Safe response |
|---|---|
| Internet down/all limits | local Qwen+cache or defer; no cloud |
| Provider 401/403 | reconnect manually via official login; never rotate key to bypass |
| 429 | rate limit cooldown; if documented quota exhausted, label reset only when known |
| 5xx | cooldown, safe local read-only fallback |
| Timeout/stream broken after submit | partial/uncertain, reconcile before repeat; cost unknown |
| CLI exit0 but denied | partial or denied, no fake success |
| LU or selected local fails | Essential Mode; alternate only per U lifecycle |
| RAM/VRAM critical | defer heavy work, no termination of unrelated processes |
| Internet recovered | offer resume, never auto-submit cloud |
Use local context4096, retrieval top3–4 max450 tokens, up to3 reasoning steps bounded if task complex, output cap, honest partial. User can select alternate external with fresh approval, scope/destination/cost revalidated.
## Quota and budget
Reuse v3 budgets.rs; transactional reservation job_id, per provider/max session/day job counts, tokens actual nullable, cost actual nullable, reset time nullable, scope. Atomic reserve before submit, release if canceled before submit, reconcile post-submit; unknown holds reservation until review. No invented hard spending cap or token count; unknown requires ask. Honor provider limits and terms. Dedup local UI requests; local idempotency key does not imply vendor semantics. No automatic retries if uncertain side effects or duplicate spend. Avoid generic cloud use through deterministic route/cache/compact payload.
## Local Knowledge Cache
In fairy-memory SQLite new table knowledge_entries: id, title, content, source_type, source_ref, provider/model, observed_at_utc, verified_at nullable, expiry nullable, scope_id, project_revision nullable, content_hash, data_class, consent, status. FTS5 if available or parameterized lexical search, single writer, transacted index sync, dedup scope+hash. Store approved final technical solutions/docs/web source, not raw agent transcript, reasoning, credentials, snapshots, audio/screenshots. Save preview/consent; no cache automatically sent cloud. TTL per type, code revision stale on mismatch, web date clearly label, live status never cached. Cache cap256MiB within total512MiB; only evict regenerable expired owned entries, don't delete user docs or memory. View/delete/export; backup consistent before migrations, test restore. This is retrieval, not training. 
## Persistent tasks and recovery
SQLite job state: UUID, route_intent, provider, scope_id, ref/hash, state, submit/update timestamp, error_class, reservation, result_ref, expiry, retry_after, consent_required=true, local idempotency key. Persist minimal metadata only; private payload only if explicit consent, otherwise request again. Max pending heavy2, deferred metadata20. Atomic transitions; restart running/submitted -> needs_reconciliation, inspect approved staging/owned child artifacts, never replay; queued -> fresh approval. New approval on resume, payload/source hash/provider revalidated. Cancel stops owned child/audio/queue best effort; remote unknown label, no auto retry. Keep unresolved edits safe until reviewed, no auto cleanup.
## Code and UI
fairy-hybrid/availability.rs, fallback.rs, budgets.rs, pending_jobs.rs, circuit_breaker.rs; fairy-memory/knowledge_cache.rs; core mode/state; GPUI provider badge, explicit local source, deferred task list, cache manager, Essential Mode banner. Reuse existing types/adapters; no CPU/GPU dependency additions. UI async worker event updates, stop always reachable. 
## Config additions (merge actual schema)
```toml
[resilience]
enabled = true
auto_local_fallback = true
auto_external_failover = false
auto_resume_cloud_jobs = false
retry_uncertain_jobs = false
essential_mode_on_local_failure = true
max_local_reasoning_steps = 3
readiness_cache_seconds = 60
max_deferred_jobs = 20
persist_private_payloads = false
[knowledge_cache]
enabled = true
require_save_consent = true
max_cache_mib = 256
top_k = 4
max_recall_tokens = 450
send_to_cloud_by_default = false
live_status_cache = false
```
No vendor API parameters here. Thresholds v2 preserved; one source of truth.
## R0–R6
R0 read-only audit gaps in H2; R1 classifier, cached availability/circuit breaker; R2 safe local fallback/Essential; R3 quota/unknown cost and reserve; R4 knowledge cache opt-in/expiry/index; R5 deferred queue/restart recovery; R6 final mixed/offline/endurance release.
Test mock offline/DNS/401/429/all limits/5xx/timeout/partial, LU unavailable, RAM pressure, process exit denial, no cloud when offline, no replay on restart, fresh approval on restore, cache injection/stale/delete, quota unknown, safety. Real offline test owner disconnects internet manually; verify LU loopback, speech, tools, memory. 20 local turns +60min mixed, actual metrics, no leak/crash, no extra model. 
Gate D: all required safety and recovery tests pass, evidence and rollback, feature limitations accepted, final report and owner acceptance. No guaranteed speed or perfect offline reasoning. 
