# HRAgents — Master Build Plan

**Purpose:** the single source of truth for what to build next. The desktop
free edition is the product. Nothing here describes the deleted Python server
except as history.

> **Direction (locked 2026-11-01, reaffirmed 2026-11-17):** desktop-first,
> HR-only cockpit — Tauri 2.12, Rust backend, SQLite. Detail lives in
> [`massive-polishment.md`](massive-polishment.md) and
> [`desktop-migration/`](desktop-migration/README.md). Live evidence lives in
> [`desktop-migration/13-implementation-status.md`](desktop-migration/13-implementation-status.md).

**Legend:** `[ ]` not started · `[~]` in progress · `[x]` done · `[-]` deferred

**Update rule:** every work session ends by updating `13-implementation-status.md`.
An item is `[x]` only when its tests and docs exist and pass. This file changes
only when scope or gates change.

---

## 0. Locked decisions (desktop edition)

| Decision | Choice |
|---|---|
| Persona | Solo HR (1–3 people) at an Indonesian SME doing everything |
| Product | A virtual HR team behind one HR person; hiring is the deep build |
| Deployment | Free per-user install, one company per install, no accounts, no telemetry |
| Stack | Rust + Tauri 2.12 + SQLite (SQLCipher) + React 19 + Vite + TypeScript |
| Design | Cool-gray tokens, Inter + JetBrains Mono, attention-first Today, icon+label status |
| Backend rule | Agents extract + communicate only; deterministic code decides; humans gate consequential outcomes |
| Audit | SHA-256 hash-chained append-only log; every decision reconstructible |
| Tools | Typed, least-privilege; no shell/`run_command` tools in product code |
| Models | Offline keyword extractor default; recorded replay in CI; DeepSeek V4.1 Flash via provider key only, never stored |
| Payroll | Prepare/verify/export only — never executes payments, never writes transfer files |
| Messaging | Human sends via own app (`mailto:`/`ics`); `mark_sent` records the act |
| Language | English + Bahasa Indonesia where it matters (Ask library accepts both) |

---

## Status summary (2026-11-25)

| Track | Status |
|---|---|
| Shell + encrypted DB + login | Pass on the dev slice — per-user install, password-bound vault (ADR 0017), real lock, recovery, audit after restart |
| Hiring case file | Partial — import → extract → score → evidence → gated rejection; CV batch intake and the merit-floor approval are not reachable |
| Ask HR | Partial — builtin + imported policy library, citations, refuse-to-guess; no persisted history |
| People / Leave / Pay-prep / Compliance / Growth / Offboarding / Attendance / Reports | Partial — employee edit, contracts, compensation, leave/shift/rate admin, company payroll, anomaly exceptions, in-app restore, multi-operator, retention purge, and offer→employee now exist; batch CV intake and mailto/ICS remain. The packaged v10 upgrade/backup/restore drill passed on the host |
| Agent helpers | Done — rank, readiness, findings, health, briefing; all read-only |
| E2E | Service-level only (`e2e_hr_journey`, `e2e_agents`, `e2e_session`, replay, parity); no packaged-UI automation |
| Pilot | Open — needs a real company + named reviewer (`15-pilot.md`) |
| Paid distribution | Out of scope — no signing/notarization/auto-update feed |

> History: the Python/FastAPI + Postgres product (≤0.15.x) was deleted at the
> Gate 5 cut. Its frozen parity corpus is `parity/`; its design paper and
> architecture notes are `docs/archive/python-server/` (`README.md` explains
> what was kept vs deleted). Do not follow archived operational docs on desktop.

---

## Next, in order

1. ~~Audit write + domain write in one transaction.~~ Done 2026-11-25: audited
   domain writes use `StoreTx`; an audit failure rolls the write back
   (`transact_rolls_back_the_domain_write_when_audit_fails`).
2. Batch CV intake and mailto/ICS buttons.
3. Payroll mid-month proration and attendance-driven overtime/absence.
4. Performance: async commands, raw document IPC, preview-mock split.
5. Quality: UI tests/axe, i18n/dark theme, a packaged smoke test on a clean
   Windows profile.


---

## Appendix — Python phases (retired)

Phases 0–10 (research → deployment → paper) described the deleted server and
were marked Done for that runtime. They are preserved in git history, not here.
Do not use them to plan desktop work.
