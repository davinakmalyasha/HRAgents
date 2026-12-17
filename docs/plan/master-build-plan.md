# HRAgents — Master Build Plan

**Purpose:** the single source of truth for what to build next. The desktop
free edition is the product. Nothing here describes the deleted Python server
except as history.

> **Direction (locked 2026-11-01, reaffirmed 2026-11-17):** desktop-first,
> HR-only cockpit — Tauri 2.13, Rust backend, SQLite. Detail lives in
> [`massive-polishment.md`](massive-polishment.md) and
> [`desktop-migration/`](desktop-migration/README.md). Live evidence lives in
> [`desktop-migration/13-implementation-status.md`](desktop-migration/13-implementation-status.md).
>
> **Amendment (2026-12-17):** the repo-root one-folder `career-web/` connect
> kit is the production candidate-facing intake in the current milestone —
> PostgreSQL/Supabase migrations and company config are in place and were
> verified on real PostgreSQL 18; the Rust axum server and React frontend are
> in the current milestone (see the docs roadmap). `tools/career-web/` is now
> the legacy Node test harness only. Desktop→Postgres after P0 is phased
> P0→P3 in [`desktop-migration/22-postgres-supabase-migration.md`](desktop-migration/22-postgres-supabase-migration.md);
> the desktop SQLite default (schema v31) is unchanged by that plan. This
> file's "Next, in order" list below is the sequenced desktop remainder,
> linked from the single docs roadmap rather than duplicated.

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
| Deployment | Free per-user desktop install, one company per install, no server accounts or telemetry in the desktop edition; candidate accounts belong to the separate `career-web/` folder (current milestone) |
| Stack | Rust + Tauri 2.13 + SQLite (SQLCipher) + React 19 + Vite + TypeScript |
| Design | Cool-gray tokens, Inter + JetBrains Mono, attention-first Today, icon+label status |
| Backend rule | Agents extract + communicate only; deterministic code decides; humans gate consequential outcomes |
| Audit | SHA-256 hash-chained append-only log; every decision reconstructible |
| Tools | Typed, least-privilege; no shell/`run_command` tools in product code |
| Models | Offline keyword extractor default; recorded replay in CI; DeepSeek V4.1 Flash via provider key sealed on this PC (DPAPI), never shown again |
| Payroll | Prepare/verify/export only — never executes payments, never writes transfer files |
| Messaging | Resend email (operator-configured API key, queued outbox with retry + automated lifecycle mail); `mailto:`/`ics` fallbacks for manual sends |
| Language | English + Bahasa Indonesia where it matters (Ask library accepts both) |

---

## Status summary (2026-12-17)

| Track | Status |
|---|---|
| Shell + encrypted DB + login | Pass on the dev slice — per-user install, password-bound vault (ADR 0017), real lock, recovery, audit after restart |
| Hiring case file | Mostly built — FPPK requisition approval (publish gate), one-step pipeline, batch + test-career-web intake (20-candidate seed; home listing → job detail → Lamar button reveals the form, candidate accounts + dashboard with profile-completeness), FAD absolute-criteria reports + DCK completeness, rubric scoring with verbatim evidence, gated rejection, psikotes recording with HR override + signed psych-test provider import (HMAC-signed results via `psych_provider` import, provider verdicts rejected, HR cutoffs in code), AI-assisted interviews (model extracts/drafts, humans rate 1–5, deterministic aggregate + recommendation band) + async candidate interviewer (HR-approved questions, one-time hash-only token, portal bearer API, evidence-only extraction), DAA user approval, D4E final review, talent pool, offers, encrypted offer-letter PDF, typed acceptance attestation, onboarding with compensation/contract, candidate withdrawal, job-board syndication feeds (Indeed XML / JSON / RSS / JobPosting JSON-LD from Open+unexpired jobs), WhatsApp/SMS gateway (Twilio + Meta, sealed tokens, queued outbox, signed status webhooks, STOP/START opt-out); reusable message templates (schema v25) with {name} substitution at draft time, full candidate-folder export (`export_candidate_packet` .zip: candidate.json, documents incl. CV, FAD/DCK reports, assessments, evaluation, SHA-256 manifest). Schema v31; 314 Tauri commands |
| Ask HR | **Yes** — full-LLM agent with 54 read tools and 60 server-validated proposal kinds behind operator Confirm (reauth kinds collect a fresh password locally); persisted 90-day history hydrated into a shared thread on every surface; proposals themselves persist (schema v25, incl. rolling conversation summaries and message templates) and survive restarts with executed/cancelled state; turns run lock-free around provider calls; policy library with citations; deterministic code still decides |
| People / Leave / Pay-prep / Compliance / Growth / Offboarding / Attendance (geofenced employee portal w/ slide punch + HR review) / Documents / Reports / Complaints | Partial — payroll maker–checker + supersede corrections + chained adjustment runs (Adj₂ on effective Monthly+Adj₁ baseline, chain validated at compute and sign-off) exist; employee edit, contracts, compensation, leave/shift/rate admin, leave calendar, deadline notifications, company payroll with one approved run per period, per-line inputs, loans, THR/severance tables, annual 1721-A1 review, anomaly exceptions, in-app restore, multi-operator, retention purge, company profile, document expiry, document replace with lineage (v30), offer→employee, employee/attendance CSV import, a month attendance register with audited check-in correction, a company-wide document vault with full-text search, report CSV exports with drill-through, and payroll preview editing at scale exist; hash-bound accountant review gates exist, external attestation remains; static Bahasa review remains |
| Agent helpers | Done — rank, readiness, findings, health, briefing; all read-only |
| E2E | Service-level suite including the composed hire→payroll→leave→review→final-pay→offboarding→retention→erasure lifecycle journey (`e2e_lifecycle_tail`) and role/SoD hardening regressions (`e2e_hardening`), host packaged WebView2 CDP journey (including installed-release rerun), and clean-Windows CI encrypted journey + packaged launch smoke; second interactive clean VM explicitly waived 2026-11-30 |
| Pilot | Open — needs a real company + named reviewer (`15-pilot.md`) |
| Paid distribution | Out of scope by default — minisign-signed auto-update feed exists; release workflow signs the installer when `WINDOWS_CERTIFICATE_BASE64`/`WINDOWS_CERTIFICATE_PASSWORD` secrets are set (procurement runbook in `15-pilot.md` + `19-external-gates/authenticode-preflight.md`) |

> History: the Python/FastAPI + Postgres product (≤0.15.x) was deleted at the
> Gate 5 cut. Its frozen parity corpus is `parity/`; its design paper and
> architecture notes are `docs/archive/python-server/` (`README.md` explains
> what was kept vs deleted). Do not follow archived operational docs on desktop.

---

## Next, in order

> The external-gates programme that closes every code-side item and packages
> each remaining human act into a single sign-off lives in
> [`20-external-gates-programme.md`](desktop-migration/20-external-gates-programme.md)
> with the evidence packs in
> [`19-external-gates/`](desktop-migration/19-external-gates/README.md), and
> the hands-on hiring walkthrough is
> [`21-hiring-self-test.md`](desktop-migration/21-hiring-self-test.md).

1. ~~Encrypted-path CV extraction, provider evidence boundary, duplicate
   payroll runs, atomic hiring/leave writes, job/pipeline UI, document expiry,
   company profile, rotation resume.~~ Done 2026-11-27; see
   [`13-implementation-status.md`](desktop-migration/13-implementation-status.md)
   §6b.
2. Payroll correctness: record the external accountant's hash-bound review of
   the demo TER/severance/annual tables, THR policy, final-settlement runs, and
   1721-A1 reports. The software gate and review packet are built; domain
   receipt atomicity and employee archive/anonymize are complete.
3. Setup/bulk: workweek/holiday seeding and a demo company; employee and
   attendance CSV import are built.
4. ~~Daily operations: leave calendar, deadline-driven Today, notifications.~~
   Done 2026-11-27; document chase messages remain.
5. Quality: filterable audit viewer, local logs/diagnostics, static English/
   Bahasa i18n with status/error/reminder localization and CSV/hash review
   tooling, and the hosted clean-Windows packaged launch smoke are done; a
   native-speaker review remains. A second interactive clean VM was waived
   2026-11-30.


---

## Appendix — Python phases (retired)

Phases 0–10 (research → deployment → paper) described the deleted server and
were marked Done for that runtime. They are preserved in git history, not here.
Do not use them to plan desktop work.
