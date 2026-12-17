# FAIRY Progress — copy into docs/FAIRY_PROGRESS.md after approval
Project: Rust + GPUI rebuild. Evidence, not claimed completion. Old Python project assumed built for planning only; no Rust gate passed at creation.

| Gate | Blueprint | Status | Phase | Evidence | Next |
|---|---|---|---|---|---|
| A | Rust v1.0 | NOT_STARTED | F0 | none | read-only audit |
| B | Rust v2.0 | BLOCKED | V0 | none | await A |
| U | Rust v2.1 | BLOCKED | U0 | none | await B |
| C | Rust v3.0 | BLOCKED | H0 | none | await U |
| D | Rust v3.1 | BLOCKED | R0 | none | await C |

Status enum NOT_STARTED / IN_PROGRESS / BLOCKED / PARTIAL / VERIFIED_PASS / FAILED / WAIVED_OPTIONAL. User-approved waiver only optional features, never safety. Do not estimate arbitrary completion percentage.

## Checkpoint IDs

Use both IDs in reports, for example **A2 / F1**. Each ID maps to one existing blueprint phase. Within a phase, record individual steps as a checklist. Split a step when its implementation and verification cannot fit in one session.

| Gate | Checkpoint mapping in order |
|---|---|
| A | A1=F0, A2=F1, A3=F2, A4=F3, A5=F4, A6=F5, A7=F6, A8=F7 |
| B | B1=V0, B2=V1, B3=V2, B4=V3, B5=V4, B6=V5, B7=V6, B8=V7, B9=V8 |
| U | U0, U1, U2, U3, U4, U5, U6 (existing phase IDs also serve as checkpoint IDs) |
| C | C1=H0, C2=H1, C3=H2, C4=H3, C5=H4, C6=H5, C7=H6, C8=H7, C9=H8 |
| D | D1=R0, D2=R1, D3=R2, D4=R3, D5=R4, D6=R5, D7=R6 |

## Latest checkpoint

Keep this section at the top of the working tracker after the project status table. Update it in place. Keep completed phase reports below it.

- Checkpoint and blueprint phase, timestamp WIB, status, and approved scope.
- Workspace path, Git revision if available, and actual changed files.
- Completed steps and evidence, including test commands and results, logs or benchmark paths, and unverified items.
- Work in progress and the exact next unchecked step, with its command or file when known.
- Blockers, recovery or rollback steps, and approval still needed.

Before resuming, compare this record against the workspace. If a session stopped between an edit and a checkpoint update, inspect the actual changes and verify the affected step before continuing.

## Acceptance checklist
- [ ] A: actual GPUI Windows smoke, Rust local chat20turns, migration verified old DB unchanged, memory/voice/tools/UI/permissions/offline. 
- [ ] B: measured baseline/tuning/profile/governor, CPU voice, idle+gaming metrics, 60min mixed, 20turn, rollback.
- [ ] U: LU compatibility and Ollama alternate/test evidence, safe one-model switching, regression parity, optional LM Studio/llama.cpp explicit status, benchmark.
- [ ] C: external adapters actual scope/consent/provider proof, safety tests, default offline, one external job, basic fallback.
- [ ] D: offline/quota/local failure, knowledge cache, deferred restart, safety and mixed endurance, final release docs.

## Per-phase report template
Phase, timestamp WIB, repository revision, approved scope:
- What changed (actual files / diff / behavior):
- Tests (commands, observed result, sample size, evidence path; actual Windows vs mock):
- Performance baseline vs after (RAM/VRAM CPU/latency/token throughput; unknown = NA):
- Provider/tool capabilities/version:
- Data migration / rollback:
- Blockers / known limitations:
- Gate (pass/partial/blocked):
- Next phase and approval needed:
- Owner approval:
