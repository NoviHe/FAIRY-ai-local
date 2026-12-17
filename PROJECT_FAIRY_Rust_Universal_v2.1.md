# v2.1 — Universal Local Inference Architecture (Gate U)

Purpose: harden the Universal LocalInference contract after the V2.0.1 migration and Gate B. llama.cpp CUDA is the primary backend with one resident Qwen 3.5 4B. Keep LU for approved rollback. Ollama and LM Studio are optional. Follow the [GUI Engine Manager addendum](PROJECT_FAIRY_Rust_Engine_Manager_v2.1.md) and reuse the same adapter, process manager and governor.

## Adapter contract
Use Rust enum BackendId { Lu, Ollama, LmStudio, LlamaCpp }; trait async contract with probe, list_models, residency, complete, cancel (best-effort), optional load/unload, supported config. Prefer async_trait or concrete enum dispatch, verify deps. ModelRef includes backend-specific exact id and local artifact digest (when available). Normalized final text, usage nullable, token stream events, finish reason, job status, source. Capabilities independent: discovery, text, streaming, tool calls, vision, load, unload, residency, metrics, cancel, local-only. Unknown/unsupported returns typed error; optional operations never fake. OpenAI-compatible != full management or tool parity. Backend config includes server root (not ambiguous /v1 appending), API style, auth secret ref, model, capability overrides only from evidence.
Separate local inference adapters from external agents and 9Router; prevent loops. Shared transport helper for OpenAI chat only where verified, native lifecycle adapter separate.

| Backend | Default server | Verified documented contract to probe |
|---|---|---|
| LU | 127.0.0.1:8129 | GET /v1/models, POST /v1/chat/completions; GET /lu/v1/docs; lifecycle unknown |
| Ollama | 127.0.0.1:11434 | GET /api/tags, GET /api/ps, POST /api/chat, POST /api/generate; keep_alive |
| LM Studio | 127.0.0.1:1234 | OpenAI /v1/chat/completions; native GET /api/v1/models, POST /api/v1/models/load and /unload in compatible versions |
| llama.cpp | 127.0.0.1:8080 (configurable) | GET /v1/models and POST /v1/chat/completions; modern router mode /models/load,/models/unload version-dependent |

LU may itself proxy other backends. Do not treat LU->Ollama and direct Ollama as independent model residency or launch both. Bind allowlisted loopback only, no redirects/proxies, separate tokens. Check port conflict. Model discovery not proof of availability/load; actual probe and resource samples.

## Ollama candidate
Native API supports residency control via keep_alive. Set server max loaded models1, num parallel1 (documented OLLAMA_MAX_LOADED_MODELS, OLLAMA_NUM_PARALLEL), queue cap consistent app, verify server version and actual settings. No environment mutation without approval. On normal chat keep_alive "5m" initial, Gaming/Standby release after active task, no forced switch. API native request:
```json
{"model":"<verified-local-model-id>","messages":[{"role":"user","content":"Halo FAIRY"}],"stream":false,"keep_alive":"5m","options":{"num_ctx":4096,"num_predict":384}}
```
Unload documented /api/generate with model + keep_alive:0 (no prompt); verify /api/ps and VRAM after. Preload only when explicitly approved/configured. If backend shared by other apps or residency unknown, do not unload without permission. Keep manual alternative.
GGUF reuse: existing LU file may be importable using Ollama Modelfile FROM absolute approved file and ollama create local-id -f Modelfile (check official import doc, architecture/template compatibility). Record SHA256, quant, tokenizer/template, license, projector support; importing can duplicate disk blobs and may not support all model/vision builds. Never modify/symlink/delete LU model or download new weights by default. Verify available disk before import. Local no-cloud model ID; do not use cloud tags or external fallback automatically.
## LM Studio
Use supported native models list/load/unload to verify actual loaded instance_id (not assume model ID); API token separate if configured. load request model/context_length/flash_attention when supported; unload body instance_id. JIT or idle TTL options only after runtime docs verify. Keep one loaded model, no implicit switching if multiple apps use server. Headless llmster optional, not required. 
## llama.cpp
Prefer prebuilt compatible CUDA Windows executable with verified source/hash and version, not compiling engine in GUI. Standalone one-model server using documented --model/-m, ctx/GPU layers/threads from help; bind loopback/auth and no uncontrolled auto-start. Modern router mode documented, restrict --models-max 1, optional disable autoload, check installed version. If no lifecycle API, owned process manual start/stop only after approval and idle; never terminate other user's engine. Model folder scoped; disable internal /tools endpoints.
## Model lifecycle state machine
Unavailable -> Empty -> Loading -> Ready -> Busy -> Draining -> Unloading -> Empty; Failed/Unknown possible. User selection is desired vs actual confirmed model. Atomic governor admission, no load while busy; drain current request, cancel only documented/owned policy, ensure server idle; unload old via verified endpoint with authorization; confirm via residency + RAM/VRAM (measurement can lag) before loading selected new. If cannot prove unload, defer/manual transition; no second resident LLM. Load failure -> rollback prior model only if verified empty and consent; else Essential Mode. No repeat reload loop; cooldown60s; optional idle TTL, not auto poll generative.
Backend fallback: if current local adapter fails, alternate only if already configured+verified, resource admission and old residency known empty, user approved switch; otherwise ask/manual or deterministic Essential Mode. No automatic cloud. UI Settings shows backend/model, configured vs active, status/capability, context, load/unload controls disabled if unsupported, test connection read-only, apply preview, rollback.
## U phases
- U0 / E0: inventory the verified M6 installation, Windows hardware and residency evidence.
- U1: harden shared adapter capability and lifecycle contracts. Reuse M2/M3 and test legacy rollback where approved.
- U2 / E1–E2: engine registry, hardware detection, verified install plans, offline registration and native GPUI install preview/progress/cancel.
- U3 / E3: model manager, engine controls and hardware-based configuration suggestions with explicit apply. Test residency, pressure, cancel and model switching.
- U4 / E4: version comparison, approved update, last known good and rollback. Reuse M4 benchmarks where comparable.
- U5: optional Ollama/LM Studio adapters after approval. Record any accepted limitation on live alternate switching.
- U6 / E5: Windows acceptance, offline start/chat and rollback, one resident model, unchanged persona/memory/voice/tools, and owner review before v3.0.
Sources: https://locallyuncensored.com/uncensored-ai-api/ ; https://docs.ollama.com/api/chat ; https://docs.ollama.com/api/ps ; https://docs.ollama.com/faq ; https://docs.ollama.com/import ; https://lmstudio.ai/docs/developer/rest ; https://lmstudio.ai/docs/developer/rest/load ; https://lmstudio.ai/docs/developer/rest/unload ; https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md.
