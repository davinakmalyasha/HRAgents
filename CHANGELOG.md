# Changelog

All notable changes to HRAgents are recorded here, following
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) in spirit: an
`Unreleased` section for the current round (uncommitted on top of HEAD
`38fdf9b` at the time of writing), then history.

The `2026-12` and `2026-11` sections are generated from `git log --oneline`
(commit subjects, newest first) for the desktop iteration after the curated
`[0.1.0]` entry below. Older curated release entries (the historical Python
server line, kept for archaeology and explicitly not the current product)
are retained verbatim below that entry. Version tags exist in the repository
(e.g. `desktop-v0.1.40`, 2026-12-09); no new version mapping is invented here.
The desktop edition is at schema v31 with 314 Tauri commands in the
Unreleased round.

## [Unreleased]

### Added

- Candidate packet export (`export_candidate_packet`, the 314th Tauri command):
  a `.zip` candidate folder with `candidate.json`, documents including the CV,
  FAD/DCK reports, assessments, evaluation, and a SHA-256 manifest. Evidence
  export only — nothing is recomputed.
- One-folder company connect kit at repo root, `career-web/`: PostgreSQL/Supabase
  migrations (`migrations/0001_init.sql`, `0002_seed_jobs.sql`), company config
  templates (`.env.example`, `config.example.toml`; real `.env`/`config.toml`
  gitignored), seed jobs, and the connect-kit README. Migrations verified
  applied on a real PostgreSQL 18.
- Career-web Rust axum server (`career-web/src/`, reusing `hragents-core`/
  `hragents-agents`) and React/Vite/TypeScript PWA frontend
  (`career-web/frontend/`, hand-written service worker + manifest, zero extra
  deps), with modular seams `CareerStore` Json|Postgres, `AuthProvider`
  Local|Supabase, and `CvStorage` Fs|Pg|Supabase. Verified at the 2026-12-17
  integration gate: 21 Rust tests pass (including an env-gated PostgreSQL
  round-trip against the C3 migrations), the live JSON-mode chain
  register→apply→psikotes→export serves the built PWA, and that export
  imports into the desktop app through the env-gated live test (encrypted CV
  bytes exact). Supabase Auth/Storage adapters are compile-complete and
  env-gated — no live Supabase project was available in this environment.
- Candidate accounts, dashboard, profile completeness, login-gated psikotes,
  CV auto-fill, and CV saving in the legacy Node harness (`tools/career-web/`),
  exercised through `eval.mjs`. Test-harness fixture only — not production.
- External-gates programme packs (accountant hash-bound review, Bahasa CSV
  review, Authenticode preflight, pilot) with in-app recording paths, and the
  PostgreSQL/Supabase migration ADR (phased P0–P3) in the docs.
- Updated this repo-root `CHANGELOG.md` (Unreleased round on top of the retained
  curated history), and a single docs roadmap consolidating genuine remaining
  work (docs home page).

### Changed

- `tools/career-web/` is now documented everywhere as the legacy test harness
  (eval fixture + live-export generator for the Rust e2e proof); the production
  candidate-facing path is the repo-root `career-web/` folder. Docs, README,
  and the hiring self-test were rewritten to say so plainly.
- Desktop→Postgres migration is documented as phased P0–P3 (ADR 22): P0 is the
  `career-web/` folder with the desktop SQLite default unchanged; later phases
  extract store traits before any second store.

### Fixed

- Payroll bracket/baseline hardening: chained adjustment runs price against the
  effective approved baseline, with predecessor-chain validation at compute
  and sign-off.
- Secret-redacted `Debug` output on messaging/email/provider config inputs
  (tokens and API keys render as `<redacted>`).
- Consent re-check at email dispatch in the queued outbox path.
- Candidate document linking on upload in the hiring flow.
- Email finalization no longer aborts after delivery when the linked message
  is gone (the row records sent/unlinked instead of resending).
- Messaging dispatch now persists claims (`Sending` lease + stale reclaim),
  re-validates consent at prepare and at apply, sweeps blocked rows to
  `Failed`, and Meta webhooks skip malformed status items (counted) instead
  of failing the whole batch.
- Batch commits refuse a missing staged tail chunk (`E_BATCH_GAP`) instead of
  importing a clean prefix; legacy import enforces its 100 MB cap before
  parsing, dedupes employee rows with a report, and skips payroll lines of
  non-final runs with a count instead of aborting the commit.
- Scheduler cheap sweeps (retention, offers) catch up immediately after
  downtime; backup remains deferred a full interval.

## 2026-12 (127 commits)

- `38fdf9b` 2026-12-16 — docs: note the provider-card config-load guard in the round status
- `0f7c1d8` 2026-12-16 — fix(ui): gate messaging and psych-provider forms on the config query
- `65f5d89` 2026-12-16 — docs: record the expanded preview e2e coverage in the round status
- `8851706` 2026-12-16 — test(ui): preview e2e flows for job boards, async interview, vault replace, WhatsApp send
- `67f6526` 2026-12-16 — test(ui): drive the external-gates settings cards in the preview e2e
- `12fc4f4` 2026-12-16 — fix(desktop): allow clippy too_many_arguments on the replace_document command
- `f67b362` 2026-12-16 — feat: external-gates programme — chained adjustments, document replace, messaging, psych import, job boards, candidate interview
- `61b34b4` 2026-12-16 — feat: swarm-audit hardening, HTTPS portal, queued email, hiring gates, UX polish
- `6a71158` 2026-12-16 — feat: geofenced attendance portal, employee complaints, Resend email, hiring fixes
- `25e3d43` 2026-12-15 — fix(hiring): resolve web-import jobs by title when ids are placeholders
- `c7a5c9e` 2026-12-15 — feat(hiring): implement picture workflow end-to-end (FPPK, FAD/DCK, psikotes, DAA/D4E)
- `8a042df` 2026-12-15 — fix(payroll): close double-pay paths found by swarm critic audit
- `bd7403d` 2026-12-14 — chore(deps-dev): Bump the landing-dependencies group across 1 directory with 3 updates (#107)
- `2e6fdb8` 2026-12-14 — chore(deps): Bump pymdown-extensions from 10.21.3 to 11.0.1 (#112)
- `bde37d0` 2026-12-14 — chore(deps): Bump the github-actions group across 1 directory with 7 updates (#110)
- `3a60e23` 2026-12-14 — chore(deps): Bump the desktop-ui-dependencies group across 1 directory with 14 updates (#114)
- `4efdf2d` 2026-12-14 — chore(deps): Bump the rust-dependencies group across 1 directory with 14 updates (#115)
- `b33183a` 2026-12-14 — feat(payroll): server-side streamed payslip HTML export
- `6937704` 2026-12-14 — fix(desktop): clippy redundant-closure in phased audit export
- `368437c` 2026-12-14 — feat(reports): calendar-year filter for company report
- `3cc3871` 2026-12-14 — feat(payroll): §6u — adjustment delta runs (v26) + preview cache
- `3044372` 2026-12-13 — feat(ui): §6t — Settings tabs with lazy queries
- `d7c776e` 2026-12-13 — docs: Authenticode procurement runbook (secrets, dispatch, verification)
- `cf7694d` 2026-12-13 — feat(people): payroll-ready manual employee creation
- `5bcedd6` 2026-12-13 — feat(hire): richer offer-terms dialog + note end-to-end
- `0c7b9a8` 2026-12-13 — docs: §6o addendum — phased attendance import
- `acd6fdf` 2026-12-13 — perf(attendance): phase-split streaming import (brief locks per chunk)
- `393bfe0` 2026-12-13 — perf(desktop): §6s — phased backups and audit export (mutex yielding)
- `7ea4d98` 2026-12-13 — feat(documents): §6r — audited document delete with reference guards
- `be0ae5a` 2026-12-13 — fix(durability): §6q — receipt-less manifest-verified restore keep + backup pending-record
- `8a3ad34` 2026-12-13 — feat(payroll): bulk preview policies over filtered set with shared reason
- `bc72b92` 2026-12-13 — feat(payroll): §6p — bulk anomaly resolution + server-persisted preview drafts
- `d50110a` 2026-12-13 — feat(scale): §6o — streaming attendance import, truncation honesty (recap/search/audit pager)
- `3dbee36` 2026-12-13 — feat(scale): §6n — bulk payslips, operator seats, restore count, preview preloads, CSV locale + docs
- `33d185b` 2026-12-13 — docs: §6m P8 bullet + 2,294 keys
- `addfe44` 2026-12-13 — feat(hiring): P8 — CV at single import, names extracted at batch commit
- `c509f3b` 2026-12-13 — docs: §6m journey batch + counts (257 commands, 391 codes, 2,292 keys)
- `bfb6127` 2026-12-13 — feat(payroll): §6m — payroll-ready imports, incomplete-aware preview, kind-aware review gate, retention CRUD
- `d57d38a` 2026-12-13 — docs: §6l durability batch + §7 residuals updated
- `d992485` 2026-12-13 — fix(durability): §6l batch — durable blobs, custody syncs, restore/setup recovery, dual-wrap passwords
- `07c0036` 2026-12-13 — docs: §6k journey/durability/scale round + counts (255 commands, 54 tools, 60 kinds, schema v25)
- `d7d0280` 2026-12-13 — feat: round §6k — message templates, interview continuity, payroll handoff, effect drain
- `a4f0332` 2026-12-12 — docs: §6j residuals updated for extractor saturation landing
- `fe9629c` 2026-12-12 — feat(extractor): per-dimension normalized saturation (depth-to-cap scales with vocabulary size; legacy 1-2 hit and mid-band calibration preserved)
- `0ee0a52` 2026-12-12 — docs: §6j residuals updated for proposal kinds and role gating landings
- `c5a82b4` 2026-12-12 — docs: i18n count 2,249 after role-gating keys
- `a104d17` 2026-12-12 — feat(ui): role-based gating end-to-end (roles.ts mirrors backend lanes, People/Compliance/Hire/Attendance/Ask/Pay/Settings write controls disabled or guarded per seat)
- `9a84f00` 2026-12-12 — docs: i18n count 2,247 after hire paging keys
- `257461f` 2026-12-12 — feat(agent): decline_schedule, send_review_assignment, cancel_leave and save_job_rubric proposal kinds (reauth on the latter two) with canonical execution tests
- `93a7e8d` 2026-12-12 — style: clippy manual-unwrap-or in applications sort whitelist
- `6c8d0e5` 2026-12-12 — feat(hire): server-paged filtered applications pipeline with joined candidate names, by-id candidate/application lookups for detail and deep links, dead list_candidates_page removed
- `54c8dd6` 2026-12-12 — feat(audit): tail-only incremental verification for backup/diagnostics/scheduler paths (anchor-trusted prefix, full fallback), explicit verify and restore stay full
- `2a042de` 2026-12-12 — fix(release): build vendored OpenSSL with Strawberry Perl instead of Git Bash MSYS perl
- `3147d5e` 2026-12-12 — style: rustfmt blank line from removed command registration
- `73ba83a` 2026-12-12 — chore(parity): remove dead unbounded payroll_run_summaries command (paged variant is the surface)
- `ceaa075` 2026-12-12 — fix(backup): sync copied files through writer handles (Windows read-only reopen denied sync)
- `27cd7f4` 2026-12-12 — docs: §6j deep-audit round-3 record, correct stale rows (ask records, i18n count, bundle sizes), schema v24
- `850b4d9` 2026-12-12 — feat(ui): bulk-apply confirmation, explicit review-cycle selection with employee picker reviewer, paged offboarding run summaries, vault cap disclosure, error notices for jobs/history/audit/tables/people tabs, rate-table and form a11y labels
- `8276efd` 2026-12-12 — perf+fix(scale): windowed today/reminders queries, per-employee archive lookups, ephemeral retention pruning, async heavy commands, fsynced backup/restore/snapshot durability with raised caps, pre-restore/pre-import pruning, restore crash-window re-anchor repair
- `361544f` 2026-12-12 — perf(scale): fsynced backup/restore/snapshot writes with raised restore caps, snapshot pruning, windowed reminders/today queries, ephemeral retention at sign-in, async preview/annual/diagnostics commands, agent-tool projections, recovery password reset atomicity
- `851a6dd` 2026-12-12 — fix(agent): error-path token receipts with call-thread drain, AI summary verdict/flag validation, four new consent-filtered read tools, drop duplicated name directory from context
- `a778492` 2026-12-12 — test(coverage): desktop approved-path and restore-sibling guards, SoD executor and bulk-purge branches, security-settings and operator-ceiling guards, UI money/date/dialog tests
- `6f26169` 2026-12-12 — feat(ui+operators): Today show-all decisions, localized payslip HTML, compliance/settings/people error states, operator reactivation with active-count ceiling
- `9ffe0a8` 2026-12-12 — fix(extractors): stopword filtering, clause-aware negation, keyword-centered evidence windows; provider quote minimums, word-boundary grounding, content dedup for scoring
- `0acc8fe` 2026-12-12 — fix(interview): consent rechecks on confirm/submit paths, lock guide and scorecards at Submitted, re-ground basis quotes on confirm, dedupe evidence and reject interviewer speech
- `7ccbf83` 2026-12-12 — fix(payroll+desktop): anomaly-resolution checker lane and maker-checker, legacy TER error severity, zero-share rate validation, PTKP annual guard, minimum-wage absence warning, approved-only protected XLSX export, auditor setting gate and idle-touch polling fixes
- `116d5e8` 2026-12-12 — feat(offers+agent): schema v24 offer drafter tracking with approval SoD and scale indexes, reauth kinds for consequential proposals, message candidate-application tie
- `57b72d0` 2026-12-12 — feat(provider): account interview and CV provider spend against daily budget with receipts, budget-refusal test
- `28d541a` 2026-12-12 — perf(payroll): windowed/grouped payroll preview, SQL approved-run lookup for duplicate checks, header-only run summaries for agent/report paths
- `3aa01a3` 2026-12-12 — fix(security+scale): indirect-subject consent resolution with tool-result scrub and fence escaping, header-only document magic check, deferred sign-in auto-backup, targeted outbox query, leave window filters, server-side purge dates, erasure chat/approval sweeps, payroll XLSX approved-path fix
- `f585d38` 2026-12-12 — fix(parity): update FROZEN.md hashes for round-2 corrected payroll fixtures, document intentional divergence
- `6a4b611` 2026-12-12 — fix(gate): clippy lints in new code, i18n verify exemption for generated error catalog placeholders
- `90b92e4` 2026-12-12 — fix(tests): legacy migration tests account for schema v23
- `5c3f35f` 2026-12-12 — feat(release): optional Authenticode signing via Tauri certificateThumbprint with signtool verification; docs §6i residuals closed
- `a0c5607` 2026-12-12 — feat(ui): Phase-6 tail guards, i18n unlock adoption and error-code catalog with family fallback, server-side people/document filters
- `dcc2e5f` 2026-12-12 — chore(docs): hash-pin docs tooling via pip-compile lockfile, fix unresolvable swagger range, pin setup-python
- `d637861` 2026-12-12 — feat(agent): lock-free turn phases via AgentTurnLock seam, schema v23 rolling summaries and canonical conversation
- `ea22d89` 2026-12-11 — feat(scheduler): run jobs on blocking threads with in-flight gates, system actor for expiry sweeps
- `0148e60` 2026-12-10 — fix(tests): align evidence/citation expectations with discrimination fixes, clippy allow for persist_ask_turn
- `ce7f8af` 2026-12-10 — fix(release): verify-before-publish with generated updater feed, AST parity guard, verifier tests and small-order rejection, pinned supply chain
- `ad24f85` 2026-12-10 — fix(ui): rubric null-until-known, modal keyboard containment, error boundary, picker combobox fixes
- `90f0a61` 2026-12-10 — fix(agent): async provider commands, cooperative turn cancellation, settings consent reset and fetch race guard
- `c080f1d` 2026-12-10 — fix(agent): prompt fencing, token budgets with error receipts, extractor span registry and fabrication fail-closed, guide grounding equality
- `236d48c` 2026-12-10 — fix(retention): erasure policy parity, complete candidate purge, honest residual disclosure, effect dead-letters
- `a6996d8` 2026-12-10 — fix(payroll): fail-closed TER/JKK/minimum-wage, per-shift calendars, service-to-exit, THR absence denominator, duplicate-pay guards, shape validation
- `f090ce1` 2026-12-10 — fix(agent): consent-filter read tools, whole-prompt scrub, validate-arm consent parity, proposal cascade cleanup
- `6e0d459` 2026-12-10 — fix(agent): canonical proposal round-trip, claim-bound execution by proposal id, Ask store generation guard
- `fc8570a` 2026-12-10 — fix(restore): two-phase rotation resume, journal quarantine, sentinel snapshots, CLI snapshot restore
- `b31dae7` 2026-12-10 — fix(security): close round-2 phase 0/1 blockers (encrypted upgrade recursion, batch path traversal, consent lane, restore caps, approved-path parity)
- `e562fc8` 2026-12-10 — fix(release): verify updater signature with a dependency-free Node verifier
- `a912d7b` 2026-12-10 — fix(release): verify step must not expect latest.json on disk (tauri-action generates it at upload)
- `4b2b246` 2026-12-10 — fix(final): remove env replay backdoors, audit notification actions, combobox ARIA, e2e verify-first flow
- `c8b6ba2` 2026-12-10 — docs: refresh status evidence after the deep-audit pass (schema v22, 248 commands, current gates)
- `5e7fa2e` 2026-12-10 — fix(misc): docx header/footer extraction, truncation and anchor-refresh warnings, honest app_info role
- `aa9929d` 2026-12-10 — feat(agents): persist proposals across restarts; bounded search/counts; streaming audit export; dead-code cleanup
- `f452380` 2026-12-10 — feat(agents): propagate tool errors, bound history, account tokens, harden extractors
- `9ae7b24` 2026-12-10 — fix(ops): pin release action, verify signature+version, drop fictional inbox job, surface backup health
- `5b45294` 2026-12-10 — fix(ui): provider settings adoption, full-payload proposal preview, session-leak and loading-state fixes
- `4aa142c` 2026-12-10 — feat(commands): register missing employee command, remove 17 dead commands, wire orphaned features, add parity guard
- `0057731` 2026-12-10 — fix(security): close role-gate blockers in key custody, payroll prep, anchor repair and legacy import
- `975f177` 2026-12-09 — fix(ui): show skip reason rows on agent proposal cards
- `feadd06` 2026-12-09 — fix(i18n): give people_shift a distinct Indonesian translation
- `5c63428` 2026-12-09 — fix(polish): retire replaced interview transcripts and prune pre-migration snapshots
- `c15b8f9` 2026-12-09 — feat(wiring): approval expiry, skip steps, per-employee shifts, workweek and manager UIs
- `21cfcb7` 2026-12-09 — fix(hardening): close lifecycle, payroll, RBAC and agent-consent gaps
- `9e4ffae` 2026-12-09 — chore(ui): align @tauri-apps/api to 2.13 for Rust/npm parity
- `a15d395` 2026-12-09 — chore(desktop): upgrade Tauri 2.12 -> 2.13 (glib 0.22, webkit2gtk 3.1)
- `85594e2` 2026-12-09 — security(deps): update Next.js 16.0 -> 16.5.1, clear moderate advisories
- `e00e3a8` 2026-12-09 — security(deps): clear RustSec findings (serde_json, cookie, url, sqlcipher)
- `3442c18` 2026-12-09 — fix(a11y): keep rail labels in the a11y tree when collapsed (sr-only)
- `3eaf531` 2026-12-09 — fix(anchor): force anchor rewrite after key rotation and repair flows
- `f07df33` 2026-12-09 — test: two-operator leave separation flow, manager-chain guards, keyvault reauth contract
- `7cf7ca8` 2026-12-09 — feat: AI interviews, RBAC, payroll corrections, pagination, and enterprise hardening
- `d806f72` 2026-12-06 — docs: record the live 0.1.32 install verification
- `4ae1a2e` 2026-12-06 — chore: drop the throwaway update verification script
- `d149eb6` 2026-12-06 — docs: refresh the plan summary and surface count
- `8f43cd7` 2026-12-06 — fix(attendance): register the search_employees command the picker calls
- `7a6d25b` 2026-12-06 — feat(compliance): pick erasure subjects by name instead of raw ids
- `0ea237c` 2026-12-06 — feat(settings): native save dialog for backups and exports
- `d3442cf` 2026-12-06 — docs: record the 2026-12-06 UI/UX pass; feat(pay): run-list filters
- `8ea433a` 2026-12-06 — perf(pay): list runs from headers, hydrate the selected run only
- `047c358` 2026-12-06 — feat(ux): keyboard search, actionable notifications, real review forms, settings nav
- `cfc3680` 2026-12-06 — feat(scale): payroll preview editor, attendance register, document vault, real reports
- `9bf8ccd` 2026-12-05 — fix(safety): close bypasses, fake data, self-approval; add confirm/toast primitives
- `68e5221` 2026-12-02 — fix(ui): provider models load automatically, drop Custom card
- `3ee76e4` 2026-12-01 — fix(ci): unblock desktop gate on agent push
- `38f6f98` 2026-12-01 — feat(agent): full-LLM copilot with tool loop, proposals, simplified provider setup

## 2026-11 (28 commits)

- `6d765a8` 2026-11-30 — docs: record the assistant bubble
- `6bde91c` 2026-11-30 — feat(ask): floating assistant bubble on every surface, docked Ask input
- `0081a05` 2026-11-30 — feat(desktop): frameless window with inline controls, live audit pill
- `b2446d1` 2026-11-30 — fix(ui): move update control from top bar to beside the operator profile
- `df7e723` 2026-11-30 — style(ui): slim themed scrollbars with stable gutter, no tab-switch jump
- `d5d50e7` 2026-11-30 — feat(ui): one-click theme button in top bar, appearance first in settings
- `bddf8a8` 2026-11-30 — fix(desktop): no console window, show/hide password on all secret fields
- `5ae2b90` 2026-11-30 — chore: remove a scratch inspector script
- `fb93d46` 2026-11-30 — feat(desktop): top-bar update control and opt-in 90-day stay signed in
- `14f6fae` 2026-11-30 — fix(ui): unstyled form controls and headings across Attendance, People, Reports
- `42ff0e6` 2026-11-30 — fix(ui): unreadable dark-theme login panel and Pay column overflow
- `87c893f` 2026-11-30 — docs: record the hardened-build auto-update drill
- `94eb446` 2026-11-30 — style: apply cargo fmt to the audit-hardening pass
- `10ea491` 2026-11-30 — fix: close 4 audit blockers in payroll gates, search expiry, and restore
- `d1df6ef` 2026-11-30 — chore(update): live-drill comment to prove the push-to-main update channel
- `cf0e431` 2026-11-30 — docs: waive the second clean-VM gate
- `8f682bf` 2026-11-30 — docs: record the push-only auto-update chain
- `dae2d9b` 2026-11-30 — fix(ci): use resolvable setup action pins
- `eecb6b6` 2026-11-30 — docs: record the installed-release HR rerun
- `4ea0733` 2026-11-30 — test(e2e): tolerate the live update channel
- `5d7de75` 2026-11-30 — docs: record the live auto-update drill
- `0662428` 2026-11-30 — fix(update): install automatically from the sign-in screen
- `70f57ad` 2026-11-29 — fix(ci): stamp the release version into the app manifest
- `6b13bf8` 2026-11-29 — chore: exercise the push-to-main update channel
- `27ea4b9` 2026-11-29 — fix(ci): give the release action its GitHub token
- `614130b` 2026-11-29 — Statutory review gates, retention, localization, auto-update, and packaged HR E2E (#96)
- `025a143` 2026-11-07 — docs: live desktop screenshots in README, drop stale server tour (#89)
- `5013792` 2026-11-05 — Gate 5 cut: desktop free edition, Python server deleted, parity frozen (#86)

---

## [0.1.0] — desktop free edition (2026-11-23)

Desktop-first HR cockpit: Tauri 2.12 shell, Rust 2024 core, encrypted SQLite,
React 19 UI, deterministic hiring/payroll, audit chain, recovery, rotation,
import slices, attendance, reports, and agent helpers. The Python/FastAPI server
was deleted at the Gate 5 cut; its frozen parity corpus remains in `parity/`.

The entries below are the **historical Python server** line and are kept for
archaeology. They are not the current product.

---

## [0.19.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.18.0...hr-agents-v0.19.0) (2026-10-30)


### Features

* **policy:** recalibrate the auto-schedule and merit-floor bands ([3806870](https://github.com/davinakmalyasha/HRAgents/commit/380687007befd626343dfd13b88851e7cbe99a64))

## [0.18.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.17.0...hr-agents-v0.18.0) (2026-10-30)


### Features

* **hiring:** draft applications from CVs arriving by email ([61618ad](https://github.com/davinakmalyasha/HRAgents/commit/61618ad102c14ccf12490bacd3a51d8c60226a86))

## [0.17.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.16.0...hr-agents-v0.17.0) (2026-10-30)


### Features

* **knowledge:** Indonesian labor-law pack for Ask HR answers ([134a234](https://github.com/davinakmalyasha/HRAgents/commit/134a23448cfa7ec44716ab39e2efe69594c62330))

## [0.16.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.15.3...hr-agents-v0.16.0) (2026-10-29)


### Features

* **payroll:** fingerprint attendance import fills overtime and absence ([5906a2c](https://github.com/davinakmalyasha/HRAgents/commit/5906a2c2800352bb6a25e06bee0beff9002aff80))

## [0.15.3](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.15.2...hr-agents-v0.15.3) (2026-10-28)


### Documentation

* examples use latest, so the quickstart cannot go stale ([ec18650](https://github.com/davinakmalyasha/HRAgents/commit/ec186505dd188f6ab25e81763f23f37bfd62ad84))
* finish the consistency pass — versions, phase status, connector claim ([6a17e63](https://github.com/davinakmalyasha/HRAgents/commit/6a17e63b64f423b3b5670fc3502b5dfcefcf96be))
* pin the quickstart image and say departments, not workspaces ([85cc6e7](https://github.com/davinakmalyasha/HRAgents/commit/85cc6e7d58d2111c3262aa91e9f5468f81abefd2))

## [0.15.2](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.15.1...hr-agents-v0.15.2) (2026-10-28)


### Documentation

* close the portfolio loop — video script, tag immutability, image check ([6f76cdc](https://github.com/davinakmalyasha/HRAgents/commit/6f76cdc17ff6204ea777f615416e77dbbd5720c9))

## [0.15.1](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.15.0...hr-agents-v0.15.1) (2026-10-28)


### Bug Fixes

* **providers:** unimplemented email paths report degraded, not ok ([c44ee31](https://github.com/davinakmalyasha/HRAgents/commit/c44ee316e187d27d17346db4dffbb46c48d0bdb5))


### Documentation

* bring portfolio-facing words in line with the built product ([3c55d15](https://github.com/davinakmalyasha/HRAgents/commit/3c55d15d10944764d9700e4fda73f0fda7bde832))

## [0.15.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.14.0...hr-agents-v0.15.0) (2026-10-28)


### Features

* **mcp:** approval-backed document requests and the request_document tool ([9c34c48](https://github.com/davinakmalyasha/HRAgents/commit/9c34c4838aa29499088aa39c14ffe0959d44fcfa))

## [0.14.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.13.1...hr-agents-v0.14.0) (2026-10-28)


### Features

* **mcp:** bind catalog templates to configs and surface the gate to agents ([7dc993d](https://github.com/davinakmalyasha/HRAgents/commit/7dc993d6754227fccaa778eb161e519642b9c9b5))

## [0.13.1](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.13.0...hr-agents-v0.13.1) (2026-10-27)


### Documentation

* **plan:** refresh the remaining-work status snapshot ([1aea018](https://github.com/davinakmalyasha/HRAgents/commit/1aea01843dc2198a102e8cb80f1161f77340493b))

## [0.13.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.12.0...hr-agents-v0.13.0) (2026-10-27)


### Features

* **mcp:** annotate tools and tell clients the mode they actually got ([d044982](https://github.com/davinakmalyasha/HRAgents/commit/d044982c948b56642fcb2333af66e11f94687b66))
* **mcp:** let an operator expose only the tools a client needs ([aa3789b](https://github.com/davinakmalyasha/HRAgents/commit/aa3789bbb12aeeb7164c63b18e4664cde56e8d01))

## [0.12.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.11.0...hr-agents-v0.12.0) (2026-10-27)


### Features

* **ops:** monitor per-job score distributions from the real scoring path ([6490195](https://github.com/davinakmalyasha/HRAgents/commit/6490195cee91a589ad614cd729fad4807b567c84))

## [0.11.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.10.0...hr-agents-v0.11.0) (2026-10-26)


### Features

* **ops:** add a connector catalog of templates to Connections ([4c12189](https://github.com/davinakmalyasha/HRAgents/commit/4c121890be810970585a7d4724a4dfc7dbc76e60))

## [0.10.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.9.0...hr-agents-v0.10.0) (2026-10-26)


### Features

* **mcp:** opt-in write tools for intake and requests behind the API key ([82d87e2](https://github.com/davinakmalyasha/HRAgents/commit/82d87e27f1a93c405a207f7e034e89d5ece541d2))
* **ops:** manage MCP connections from the dashboard ([02ca535](https://github.com/davinakmalyasha/HRAgents/commit/02ca535fedaac9a3cbf4e1740b2d28257c9fd000))


### Bug Fixes

* **db:** do not apply a tenant policy to install-wide tables ([4baf9a0](https://github.com/davinakmalyasha/HRAgents/commit/4baf9a045a83af80ebf3c446f12cf87cd009b0c9))

## [0.9.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.8.0...hr-agents-v0.9.0) (2026-10-26)


### Features

* **mcp:** package a read-only hragents-mcp server for external clients ([a49b4a8](https://github.com/davinakmalyasha/HRAgents/commit/a49b4a82c6822935a401b545108d598428c378ee))

## [0.8.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.7.0...hr-agents-v0.8.0) (2026-10-26)


### Features

* **mcp:** attach external tools without granting a shell or inventing a preview ([f34cf48](https://github.com/davinakmalyasha/HRAgents/commit/f34cf48e2c0c7c6890470281cec8d75e53e2730c))


### Documentation

* regenerate the contract for the MCP status route ([1e6e896](https://github.com/davinakmalyasha/HRAgents/commit/1e6e896195eac9ad21226bbf903097f2bc50bd84))

## [0.7.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.6.0...hr-agents-v0.7.0) (2026-10-25)


### Features

* **chat:** name the routed workspace while the answer is in flight ([72de0c7](https://github.com/davinakmalyasha/HRAgents/commit/72de0c70a88154f59abe0c023524f6b9a330cad8))


### Documentation

* bring the plan and release process up to 0.6.0 ([b5073fe](https://github.com/davinakmalyasha/HRAgents/commit/b5073fee3a45f242b506cf4fb941881fa360df91))
* regenerate the spec for the stream route's description ([05f9a98](https://github.com/davinakmalyasha/HRAgents/commit/05f9a98bd7c6c43053446ce79fcd871b5a1ddb62))
* region and tunnel recipes, including the rate-limiter trap ([62416e7](https://github.com/davinakmalyasha/HRAgents/commit/62416e749a86f4b94597f03ed159b8c32a838455))

## [0.6.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.5.0...hr-agents-v0.6.0) (2026-10-25)


### Features

* **landing:** a static marketing site that says what the product refuses to do ([9e11d43](https://github.com/davinakmalyasha/HRAgents/commit/9e11d434e0e25fd3145e159ffa0bf86244d0759f))

## [0.5.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.4.0...hr-agents-v0.5.0) (2026-10-25)


### Features

* **compliance:** import and verify credential registries from the dashboard ([69bcd49](https://github.com/davinakmalyasha/HRAgents/commit/69bcd49c19ced4cbf9fae77d5dc58b6dcd56b2e5))
* **compliance:** journal every purge attempt and recover from a crash ([d20b411](https://github.com/davinakmalyasha/HRAgents/commit/d20b411e84df29de9cb8c3dc3b30199762c9325a))
* **governance:** take the whole record with you ([cd41d51](https://github.com/davinakmalyasha/HRAgents/commit/cd41d515fdb98704f16421494d0d64191fa74e32))
* **observability:** measure what the model cost and trace the work ([effa533](https://github.com/davinakmalyasha/HRAgents/commit/effa533063bfd27b35d880bac9ad3de3a55bca9c))
* **security:** scan uploads before storing them, and write the rotation runbook ([11fe26c](https://github.com/davinakmalyasha/HRAgents/commit/11fe26cf4b905f26f365f9f85f62c130c9361d44))


### Documentation

* regenerate the spec for the scanner error code ([ec4fbf3](https://github.com/davinakmalyasha/HRAgents/commit/ec4fbf3e774271e8befa5008503b91c02d5a0cfa))

## [0.4.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.3.0...hr-agents-v0.4.0) (2026-10-24)


### Features

* **credentials:** operator-verified registries gate certificate claims ([8397e7b](https://github.com/davinakmalyasha/HRAgents/commit/8397e7b8218d578428dd8a8bddb01bbd0f8c8324))
* **evals:** compare fairness pairs as pairs, not as two cases ([4e85546](https://github.com/davinakmalyasha/HRAgents/commit/4e8554674287aeec0ca7587433f0d51723433ae4))


### Documentation

* a four-screen tour, captured from the running demo ([7287264](https://github.com/davinakmalyasha/HRAgents/commit/7287264151fbfde40bb1cbc13ae8e494c0a027dc))

## [0.3.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.2.0...hr-agents-v0.3.0) (2026-10-24)


### Features

* **scoring:** tenure is not role fit ([0201652](https://github.com/davinakmalyasha/HRAgents/commit/02016523ee3bb0261ff57ef36f725450d4595e21))


### Bug Fixes

* **ci:** gate the image on vulnerabilities, not vendor example strings ([57e162b](https://github.com/davinakmalyasha/HRAgents/commit/57e162b118ac108569182ccaa123262f1eccc3ee))


### Documentation

* real screenshots, the paper, and versioned docs in the plan ([5351cb8](https://github.com/davinakmalyasha/HRAgents/commit/5351cb840f300b74a948d2357074002b80454a96))
* version the site, so a release keeps its own documentation ([7bab9d0](https://github.com/davinakmalyasha/HRAgents/commit/7bab9d0ccabe283fa7f741ec133139919eb09983))

## [0.2.0](https://github.com/davinakmalyasha/HRAgents/compare/hr-agents-v0.1.0...hr-agents-v0.2.0) (2026-10-24)


### Features

* **notifications:** ping the queue on escalation, alert on a failed clock ([0d69de8](https://github.com/davinakmalyasha/HRAgents/commit/0d69de8802f6aed62a46b33ee3f2218d76c25bc8))
* **providers:** a Configure form generated from each provider's schema ([69c3586](https://github.com/davinakmalyasha/HRAgents/commit/69c3586aee41b86403cf5609ab1c62ccaf4a54bb))
* **providers:** operator-editable settings, sealed at rest ([5116892](https://github.com/davinakmalyasha/HRAgents/commit/5116892afd3d8226ab050c781b2024a9d33dadfb))
* **scoring:** a dimension without evidence contributes zero ([ade5070](https://github.com/davinakmalyasha/HRAgents/commit/ade5070612f47c0428ef93b441fb9177e2095cc4))


### Bug Fixes

* **ci:** gate on CRITICAL, not on every SARIF result ([ac2c003](https://github.com/davinakmalyasha/HRAgents/commit/ac2c003bb5f8309adf8172ca2fe8bf8d75b636c6))
* **ci:** GHCR needs a lowercase repository path ([b16d422](https://github.com/davinakmalyasha/HRAgents/commit/b16d422cc6bfcd023aa7da039eee4cb7fb65c060))
* **ci:** scan before pushing, and fail on a fixable critical ([9e8875e](https://github.com/davinakmalyasha/HRAgents/commit/9e8875ed24a4d71611eccb00d98091cfae0ce42c))


### Documentation

* a rendered site for the architecture, deployment and API ([f5ea17f](https://github.com/davinakmalyasha/HRAgents/commit/f5ea17f1b7aaa164aa565f7fd225fb97fca048e4))
* record how the image pipeline fails ([70ada53](https://github.com/davinakmalyasha/HRAgents/commit/70ada538d9dde8be45969f3035d0da13675bee35))

## 0.1.0 (2026-10-23)


### Features

* a lost update is now a conflict, not a silent overwrite ([90a971c](https://github.com/davinakmalyasha/HRAgents/commit/90a971c051e4c6757f023be0fa757c5c05355731))
* **api:** a Page[T] envelope, and the employees list migrated onto it ([627404f](https://github.com/davinakmalyasha/HRAgents/commit/627404f3d57b88153421820200074304ea55fa89))
* **api:** a typed error contract -- stable `code`, stable `type`, problem+json everywhere ([6425434](https://github.com/davinakmalyasha/HRAgents/commit/64254349345328b536a3d5992a1da26f70643239))
* **api:** expose the rubric that scored an evaluation ([96b4f89](https://github.com/davinakmalyasha/HRAgents/commit/96b4f894b9e74c5b6a8845f87d4fada5394a0414))
* **api:** expose the versioned rubric registry ([c59dd73](https://github.com/davinakmalyasha/HRAgents/commit/c59dd734a4b16b3287beab1f2ce7a2764261527c))
* **api:** hardening middleware with readiness probe and rate limits ([6d9fd72](https://github.com/davinakmalyasha/HRAgents/commit/6d9fd72a1ad0a7fa69a74cc96fc2190a443cb378))
* **api:** paginate every remaining list endpoint on the Page[T] envelope ([ace697e](https://github.com/davinakmalyasha/HRAgents/commit/ace697e7bb20b3579f8cc257d93eeac1fb557957))
* **api:** paginate the hiring pipeline and job lists ([d56dbb8](https://github.com/davinakmalyasha/HRAgents/commit/d56dbb8163a89be926e28abfaf9ee4d858ba1f62))
* **api:** push the heaviest paged reads into SQL ([70706bd](https://github.com/davinakmalyasha/HRAgents/commit/70706bd4bbcf6e4910268e2186f632f57dbae94b))
* **api:** push the two worst aggregations into SQL ([d1ba4ed](https://github.com/davinakmalyasha/HRAgents/commit/d1ba4edbfd858e13c6408597d580172349139449))
* **api:** recipient capture, dispatch evidence, and candidate replies endpoint ([75ea6af](https://github.com/davinakmalyasha/HRAgents/commit/75ea6afb0b3bf090abb6fa2cf770d93bdb844a80))
* **api:** report first-run status and seed starter content ([01cd361](https://github.com/davinakmalyasha/HRAgents/commit/01cd361f0de01f6a1f720cfe6caf3eb46b66241f))
* **api:** the audit trail gets its own permission ([ad6c888](https://github.com/davinakmalyasha/HRAgents/commit/ad6c8888524c760cb884e448143262c61c5630dc))
* **api:** wa.me dispatch-link endpoint for queued WhatsApp messages ([caa4c42](https://github.com/davinakmalyasha/HRAgents/commit/caa4c42360f8c82ec1a7b397d0cb9f15a364c9d0))
* **auth:** ActorRef, one authentication per request, and an approver-role table ([77cbe96](https://github.com/davinakmalyasha/HRAgents/commit/77cbe96e71c62993dcf7d28622df37a829478407))
* **auth:** an employee can finally act on their own records ([3412fa7](https://github.com/davinakmalyasha/HRAgents/commit/3412fa77b4c8649bc3bceabd1ef260fca1ceabd2))
* **auth:** no request body in the API names the actor ([2ce1f9b](https://github.com/davinakmalyasha/HRAgents/commit/2ce1f9b637f27a017da228a72088113352958eaa))
* **auth:** the override reviewer is the API key, not a request field ([7899210](https://github.com/davinakmalyasha/HRAgents/commit/7899210b735d11479a4b7eb3c6e7045be10cc905))
* candidate and application purge, with the ledger fed at submission ([5f609ca](https://github.com/davinakmalyasha/HRAgents/commit/5f609ca727211cb2f78fe9a2122671dfe195f361))
* **chat:** front-door routing and Ask HR chat API ([#5](https://github.com/davinakmalyasha/HRAgents/issues/5)) ([66be43a](https://github.com/davinakmalyasha/HRAgents/commit/66be43ab36a024cb18b225045445b5890414eddb))
* **cli:** run_messaging sends the outbox and polls replies ([45a5cf0](https://github.com/davinakmalyasha/HRAgents/commit/45a5cf0b8e64c1c6eca238a1b0df1ad38c5e85c9))
* **communications:** pre-queue preview of a rejection message ([4734deb](https://github.com/davinakmalyasha/HRAgents/commit/4734deb05bbc87dff9aa5f40f1dd44f8835a47ea))
* **compliance:** consent, retention, erasure and incident pages run in SQL ([4274cf0](https://github.com/davinakmalyasha/HRAgents/commit/4274cf078bf02519c090e2f9a5436e0484c4ae2e))
* **compliance:** the compliance calendar — derived deadlines plus operator dates ([ab82039](https://github.com/davinakmalyasha/HRAgents/commit/ab82039fe6509afe98b690fced3f6f5c79fefcf7))
* **db:** candidate replies and transport columns (migration 0010) ([8a736c9](https://github.com/davinakmalyasha/HRAgents/commit/8a736c9e1043014392028289c5861e4b177b1575))
* **db:** durable persistence and pipeline seam (W0) ([#2](https://github.com/davinakmalyasha/HRAgents/issues/2)) ([6edb707](https://github.com/davinakmalyasha/HRAgents/commit/6edb7076a5358de784a1b5577b1a38355bec4567))
* **db:** give the orphaned references real foreign keys (migration 0022) ([22cfe17](https://github.com/davinakmalyasha/HRAgents/commit/22cfe1799e50bb9d99927cbb252c52d34d199fec))
* **db:** persist leave requests, policies, adjustments and the holiday calendar ([fa9a399](https://github.com/davinakmalyasha/HRAgents/commit/fa9a39936cc72ac876737106694a7c95f547de13))
* **db:** persist onboarding templates and per-hire plans, including waivers ([253f09a](https://github.com/davinakmalyasha/HRAgents/commit/253f09af8b7ebdceb410ffc6d98b0a39c520f8ec))
* **db:** persist payroll runs and payslip lines in Numeric columns ([ff70801](https://github.com/davinakmalyasha/HRAgents/commit/ff70801342441134368a4a4cca444f36bc687a3b))
* **db:** persist the Ask HR transcript and handoff queue (first tenant indexes) ([3f7de8a](https://github.com/davinakmalyasha/HRAgents/commit/3f7de8a5b9e427f44411bbbf3e4e1818ce3daebb))
* **db:** put the model's invariants under the database (migration 0023) ([b7fcc45](https://github.com/davinakmalyasha/HRAgents/commit/b7fcc45d64bc10cf773fbc7a089be9f00154b67e))
* **evals:** the 50-profile dataset and its edge cases ([e025239](https://github.com/davinakmalyasha/HRAgents/commit/e025239c55d251bfafca16bebedcc6722d26ec2b))
* **growth:** cycle, assignment, summary and goal pages run in SQL ([26ec616](https://github.com/davinakmalyasha/HRAgents/commit/26ec616dc7c31ab53b327307606c1596a3ec1b54))
* **growth:** resolve the employee at creation, then point the FK at them ([51349ba](https://github.com/davinakmalyasha/HRAgents/commit/51349ba8842627bd2ea26a9ddf538092c0aeb4e3))
* **leave:** the supporting document must exist on the employee's vault ([a55fa35](https://github.com/davinakmalyasha/HRAgents/commit/a55fa353235cd0a184ac98bdf1355db76c879a63))
* **messaging:** candidate message and reply pages run in SQL ([ba71b62](https://github.com/davinakmalyasha/HRAgents/commit/ba71b62448ba50d2e89da9207418d5393f2d1aad))
* **messaging:** live WhatsApp manual-links transport ([79c5ee9](https://github.com/davinakmalyasha/HRAgents/commit/79c5ee9406aff4127ae2d2337b1c5cff3538f95a))
* **messaging:** outbox dispatcher and reply ingestion ([eae546d](https://github.com/davinakmalyasha/HRAgents/commit/eae546d27f02a50d577ca139eeaa7c7bcbbb42d2))
* **messaging:** sandbox-safe transport resolution wired into the app ([a3a75cf](https://github.com/davinakmalyasha/HRAgents/commit/a3a75cf3747b93b0757d145ce8bbc1b7bb45d13e))
* **messaging:** transport ports with live SMTP and IMAP adapters ([ad056c5](https://github.com/davinakmalyasha/HRAgents/commit/ad056c50e76145b4e078098784679d9ff774b1b2))
* **observability:** correlate requests with the logs that describe them ([c2578fa](https://github.com/davinakmalyasha/HRAgents/commit/c2578fa54f7c53baa9c38b613929d69f994d6696))
* **observability:** log the decision points operators wait on ([16433dd](https://github.com/davinakmalyasha/HRAgents/commit/16433dd5228801fbd72c1c5fb0fabdab405a93fe))
* **onboarding:** starter-template endpoint and a live flow smoke script ([2c4f98d](https://github.com/davinakmalyasha/HRAgents/commit/2c4f98de8427ee8b4002d79841825a19a9336806))
* **ops:** a demo dataset seeded through the real services ([3f185c7](https://github.com/davinakmalyasha/HRAgents/commit/3f185c7abe03dfb31ad09e5e1fdd51c709905adc))
* **ops:** queue gauges and Prometheus alert rules ([940efcb](https://github.com/davinakmalyasha/HRAgents/commit/940efcb78378d50fe60516f9ffcfe29f0042bb2f))
* **ops:** reply-SLA job flagging unanswered dispatches ([e45cec8](https://github.com/davinakmalyasha/HRAgents/commit/e45cec831747defe71e546985233ae2451e8ae18))
* **ops:** run_scheduler CLI with dry-run and JSON output ([614fa16](https://github.com/davinakmalyasha/HRAgents/commit/614fa1696d5618b5586f8bcc4d3e32e8ac23486f))
* **ops:** scheduled job runner calling existing engines ([7af1d21](https://github.com/davinakmalyasha/HRAgents/commit/7af1d213ddb3fcd84e9ed677a7a98bf261bd9f56))
* **ops:** self-host image, compose stack, and a verified backup drill ([2903f90](https://github.com/davinakmalyasha/HRAgents/commit/2903f9033ccc72280231e4f46bdbf759ffeb1ede))
* **payroll:** a reviewed run is immutable; a re-run supersedes it ([2cb41f2](https://github.com/davinakmalyasha/HRAgents/commit/2cb41f26cf01345e1bc5fea48ab5fa2e49fbf65d))
* **payroll:** payroll purge pseudonymizes the money and keeps the trail ([9a57500](https://github.com/davinakmalyasha/HRAgents/commit/9a575007f2754f18e959aa97c96530285f828ea6))
* **people:** employee document list endpoint ([3fca1bc](https://github.com/davinakmalyasha/HRAgents/commit/3fca1bc9ec7b942e2e2b318fbad495db3c67b0f3))
* **people:** leave calendar and offboarding asset pages run in SQL ([61cab69](https://github.com/davinakmalyasha/HRAgents/commit/61cab691b74be31f57756b6dbc58838df2f94bb2))
* **people:** task and contract pages run in SQL ([59d5425](https://github.com/davinakmalyasha/HRAgents/commit/59d542560736a0fb02a08e9199318471753d89ca))
* **people:** the people workspace takes its actor from the principal too ([a1e2767](https://github.com/davinakmalyasha/HRAgents/commit/a1e27676c2c510055c5a641605d2891f6db49a0d))
* **pipeline:** the application board's page runs in SQL ([5029621](https://github.com/davinakmalyasha/HRAgents/commit/5029621157be895081f67bbc82b1b03199d5c80b))
* **providers:** report what each capability is wired to ([b067221](https://github.com/davinakmalyasha/HRAgents/commit/b0672214c7a165e22587a8a857c5074202d1edc3))
* **pwa:** a notification toggle that proves itself ([574635d](https://github.com/davinakmalyasha/HRAgents/commit/574635df7b3966c73144bcb8d930d8c0cffda52b))
* **pwa:** push notifications with operator-issued VAPID keys ([5ed1558](https://github.com/davinakmalyasha/HRAgents/commit/5ed15584539609b24315151e82d8f4b448844ac1))
* **queue:** a stale-lease reaper and an audited dead-letter requeue ([c6b2043](https://github.com/davinakmalyasha/HRAgents/commit/c6b20436ca49f24df1188ed83e41f6c34046b770))
* **rbac:** department packs and permission enforcement ([#4](https://github.com/davinakmalyasha/HRAgents/issues/4)) ([cc43e21](https://github.com/davinakmalyasha/HRAgents/commit/cc43e21e157c4766f0fdbcf398290cbb61d4ab19))
* **records:** document vault, org units, and verification API ([61a0ebc](https://github.com/davinakmalyasha/HRAgents/commit/61a0ebcf5a686d756995c859878c414897374da0))
* **recruiting:** decide scheduling proposals through the shared approval engine ([04b91a3](https://github.com/davinakmalyasha/HRAgents/commit/04b91a3b446212b212885130f363429653cacb01))
* **recruiting:** dispatch evidence on queued communications ([e3b9eeb](https://github.com/davinakmalyasha/HRAgents/commit/e3b9eebb7087a0490cfa1a4babe8f621a003803a))
* **recruiting:** expose score evidence on evaluation views ([0891241](https://github.com/davinakmalyasha/HRAgents/commit/0891241ee9c652c3340c2f98b532d732b6ae4fc6))
* **recruiting:** full offer records behind the approval gate ([f8397e0](https://github.com/davinakmalyasha/HRAgents/commit/f8397e0025738e0ee35883f0c2a19911722c836d))
* **recruiting:** gate candidate communication behind recorded decisions and named humans ([0b1d850](https://github.com/davinakmalyasha/HRAgents/commit/0b1d850248209f4272667b12cbeb31899458aef1))
* **recruiting:** gate manual application stage moves behind named humans ([caf05de](https://github.com/davinakmalyasha/HRAgents/commit/caf05debb0cf44feca8c0d345a6caf125e0a86fa))
* **recruiting:** offer and proposal pages run in SQL ([9d9d52f](https://github.com/davinakmalyasha/HRAgents/commit/9d9d52f27414ee70a24f9abc6b0487d9bb2596a2))
* **recruiting:** the actor comes from the API key, not the request body ([3de0ddc](https://github.com/davinakmalyasha/HRAgents/commit/3de0ddc32e0bc52fa7768f436e346436755524de))
* **recruiting:** the evaluation's application is a foreign key ([05e3d16](https://github.com/davinakmalyasha/HRAgents/commit/05e3d1681b024c01be14bd11f3af49b1998b6150))
* **recruiting:** WhatsApp recipient and manual-link dispatch gate (migration 0011) ([a65d55f](https://github.com/davinakmalyasha/HRAgents/commit/a65d55f7402f317fcb25dd4c3e7b3a173c88e7eb))
* retention purge removes employee and document data end to end ([ef471c1](https://github.com/davinakmalyasha/HRAgents/commit/ef471c1eb4576f2f67428a9d375793170db0a919))
* **scoring:** a per-occupation rubric, fixing automatic rejection of non-engineers ([e4215d2](https://github.com/davinakmalyasha/HRAgents/commit/e4215d2a78f39e9b46bb5dd658e769ff5262f69a))
* **scoring:** automation requires evidence on every dimension ([1a8f9fa](https://github.com/davinakmalyasha/HRAgents/commit/1a8f9fa8a5468d34a67bc0c9ecd8ec86dcfd4922))
* **scoring:** calibration corpus and publications weight rebalance ([81e8dca](https://github.com/davinakmalyasha/HRAgents/commit/81e8dca8fad31fa1f08e7937edeff43ba07a8c62))
* **scoring:** every dimension carries the evidence that produced it ([50575bd](https://github.com/davinakmalyasha/HRAgents/commit/50575bd10702a0b80aad906ffc58104de00414a3))
* **scoring:** routing thresholds travel with the verified rubric ([6d3e38c](https://github.com/davinakmalyasha/HRAgents/commit/6d3e38ce2d0794ca90f49803ff243f7a18138423))
* **scoring:** snapshot the rubric into every evaluation ([a7b7eba](https://github.com/davinakmalyasha/HRAgents/commit/a7b7ebab3c8f8ee6cb1ea055a2de7b462114082a))
* **scoring:** versioned rubric registry with a verified gate ([6cfa37f](https://github.com/davinakmalyasha/HRAgents/commit/6cfa37f56eed668f155f11f679a6d2cf2e8e2f46))
* **setup:** a first-run wizard and starter checklists ([0b59f57](https://github.com/davinakmalyasha/HRAgents/commit/0b59f57306d96f502e4e114669427443e17310c4))
* **tenancy:** tenant_id on all tables with forced row-level security ([#6](https://github.com/davinakmalyasha/HRAgents/issues/6)) ([11acd5b](https://github.com/davinakmalyasha/HRAgents/commit/11acd5b1da25ccf440fc09c92ef537772711e4a2))
* the concurrency guard reaches the application store ([8986174](https://github.com/davinakmalyasha/HRAgents/commit/8986174343557dcf016883d49f9bc3178519a663))
* the concurrency guard reaches the hand-written adapters, starting with onboarding ([0e4144b](https://github.com/davinakmalyasha/HRAgents/commit/0e4144bd1b6b25f6504eea31e69989e2a0f29c60))
* the concurrency guard reaches the leave adapter ([8e562a4](https://github.com/davinakmalyasha/HRAgents/commit/8e562a48d17114db74fce598088a54f3b61de8b3))
* the concurrency guard reaches the offer store ([be91caf](https://github.com/davinakmalyasha/HRAgents/commit/be91caf06645b3804fd7a606210834fb0d274e0a))
* the concurrency guard reaches the payroll adapter ([624ba72](https://github.com/davinakmalyasha/HRAgents/commit/624ba7216e74161c69cf41805c1fa62ea55823e1))
* the concurrency guard reaches the recruiting adapters ([684b2af](https://github.com/davinakmalyasha/HRAgents/commit/684b2afd202de9d2f75bda4a2359e4c6e02d177b))
* the concurrency guard reaches workspace/chat, completing the rollout ([03e0ac1](https://github.com/davinakmalyasha/HRAgents/commit/03e0ac1959cddda38bd7fa0acf8f56b40cb68b47))
* **tools:** destructive tool calls need a named human decision ([c40157b](https://github.com/davinakmalyasha/HRAgents/commit/c40157b5544ece54eb39bc9a77e1bb2b9c9c31f1))
* **web,api:** approvals inbox -- the one place a named human decides anything ([0a5342c](https://github.com/davinakmalyasha/HRAgents/commit/0a5342ceba7e24252117a67993413022f56cd041))
* **web,api:** audit trail viewer -- search the chain, export the slice ([aa02c08](https://github.com/davinakmalyasha/HRAgents/commit/aa02c083c3a0520f3e8fb0ee47623542edcd8d9f))
* **web,api:** growth workspace -- review forms that match the server's rules ([97e1556](https://github.com/davinakmalyasha/HRAgents/commit/97e15566fd233830c80437f30058273e102d6b7f))
* **web:** a first-run setup card on an empty dashboard ([753737c](https://github.com/davinakmalyasha/HRAgents/commit/753737c5ddb31a690daca4d3d1f5b9bb10eaf8ee))
* **web:** candidate communication panel for offers and rejections ([4b0da04](https://github.com/davinakmalyasha/HRAgents/commit/4b0da04939fa310b3eb8003d930ce510211c145e))
* **web:** compliance consent registry and the purge, behind a typed confirmation ([8a142d3](https://github.com/davinakmalyasha/HRAgents/commit/8a142d332b4c7c06f3bef1f39ae1a74e88e359a0))
* **web:** compliance workspace -- unverified tables, breach ladder, erasure gate ([517bfdd](https://github.com/davinakmalyasha/HRAgents/commit/517bfdddba72a03e26b780e6f8cf80047396b441))
* **web:** confirm, cancel, and reschedule scheduling proposals ([3416463](https://github.com/davinakmalyasha/HRAgents/commit/3416463af8874f571cba090a6bf3df76b1c16b16))
* **web:** dashboard scaffold with locked design tokens, shell, i18n, and /app serving ([#8](https://github.com/davinakmalyasha/HRAgents/issues/8)) ([496d862](https://github.com/davinakmalyasha/HRAgents/commit/496d862ff4ecca2302b7103ae87757c71c4ce6bd))
* **web:** draggable pipeline board with gated stage moves ([6acf8a9](https://github.com/davinakmalyasha/HRAgents/commit/6acf8a9f72ae57175a8a0b3f9a72e4f4fa59568d))
* **web:** growth reminders can be run and their effect seen ([f494d0c](https://github.com/davinakmalyasha/HRAgents/commit/f494d0c82a0533426677d6d518b23dc3949e8321))
* **web:** growth summary editor -- draft from forms, finalise by a person ([a73e24b](https://github.com/davinakmalyasha/HRAgents/commit/a73e24bbba82eecda9e7bfd573047f33abd6a515))
* **web:** hiring pipeline board and candidate detail ([#12](https://github.com/davinakmalyasha/HRAgents/issues/12)) ([693604c](https://github.com/davinakmalyasha/HRAgents/commit/693604c4ea1e4110822808386294b652713258b1))
* **web:** HITL review queue with named-reviewer sign-off and audit receipts ([#13](https://github.com/davinakmalyasha/HRAgents/issues/13)) ([d8791a0](https://github.com/davinakmalyasha/HRAgents/commit/d8791a09dcdee7e32bfdb12a0d37bd4372a885ee))
* **web:** inspectable score formula and per-dimension evidence ([8a22c16](https://github.com/davinakmalyasha/HRAgents/commit/8a22c16e4e7c3cae15f22e473d0152e93eea215f))
* **web:** interview scheduling view with policy gates ([e111336](https://github.com/davinakmalyasha/HRAgents/commit/e111336ec901b2da5fc699bb98067e56b98af807))
* **web:** job management with guarded status lifecycle ([1af4cfa](https://github.com/davinakmalyasha/HRAgents/commit/1af4cfae11d1f87eedcde3df2332ad8093848446))
* **web:** leave workspace -- board of who is away, queue of requests ([ee0b059](https://github.com/davinakmalyasha/HRAgents/commit/ee0b059e2956bbfb0cbaa8417b5568b62370fc89))
* **web:** link an on-file document to an onboarding step ([5db482f](https://github.com/davinakmalyasha/HRAgents/commit/5db482fb1cb5e7e0576aad5136e5f4b6d06219c9))
* **web:** offboarding workspace -- checklist, asset clearance, and the two gates ([78a053e](https://github.com/davinakmalyasha/HRAgents/commit/78a053eaaba6144d7a7d23a0fafaab6d582a7a4a))
* **web:** offer records panel with approval, messaging, and acceptance ([8becdf6](https://github.com/davinakmalyasha/HRAgents/commit/8becdf6ce21c31197a0c7d11c09828e002b1b647))
* **web:** offer the install prompt and load workspaces on demand ([80e4503](https://github.com/davinakmalyasha/HRAgents/commit/80e45036526ab4f455b47e8dfb4161d954bd4598))
* **web:** offer the server starter checklist when no template exists ([3bd4feb](https://github.com/davinakmalyasha/HRAgents/commit/3bd4feb2919b27b408952783aaef60fef30d37c0))
* **web:** onboarding checklist with named-actor completion and waivers ([5ea5621](https://github.com/davinakmalyasha/HRAgents/commit/5ea56212ccf3552a6ac06a1b38d02c54662c03c2))
* **web:** onboarding data layer with ordering and progress helpers ([7f6029f](https://github.com/davinakmalyasha/HRAgents/commit/7f6029f4564ad7d916b89a428c11cf4a4bb2f8ac))
* **web:** onboarding plan board and start-plan flow ([8a21aba](https://github.com/davinakmalyasha/HRAgents/commit/8a21aba0ede5b91dc4ebfbeddea6e0ba8f33cfc9))
* **web:** payroll workspace -- runs board, run detail, and the review packet ([93fd918](https://github.com/davinakmalyasha/HRAgents/commit/93fd918874df9bb69b0d6f1d34fe66a699a57bb0))
* **web:** PWA offline shell and CSV batch import with CV uploads ([#14](https://github.com/davinakmalyasha/HRAgents/issues/14)) ([d46028e](https://github.com/davinakmalyasha/HRAgents/commit/d46028e5910e1286337046f3a2acfbab318a4483))
* **web:** records workspace with org chart, directory, and expiry vault ([9bcf34b](https://github.com/davinakmalyasha/HRAgents/commit/9bcf34bc1abc82114994215860f104415c062b5c))
* **web:** say when a queue is restricted or failed ([0e9adc8](https://github.com/davinakmalyasha/HRAgents/commit/0e9adc86b565aa6dd87b57d999cbfa1181666db1))
* **web:** show dispatch attempts and captured replies in the communication panel ([2aaa480](https://github.com/davinakmalyasha/HRAgents/commit/2aaa480af520da8dc2126661b5035861825fe540))
* **web:** show the rubric and per-dimension run agreement ([bb980c8](https://github.com/davinakmalyasha/HRAgents/commit/bb980c81caf037bfbea3a7c051a75fc5e6f52ba0))
* **web:** show the superseded payroll run and start a linked re-run ([1068bad](https://github.com/davinakmalyasha/HRAgents/commit/1068badcd2959d4ebccff0fbcae392bf5a6096eb))
* **web:** skip link, landmarks, and WCAG AA contrast across boards ([fefd3ab](https://github.com/davinakmalyasha/HRAgents/commit/fefd3ab2491a0cf250eff12c128299f76e62f16a))
* **web:** the command palette, wired to what the shell can honestly offer ([e5b59b9](https://github.com/davinakmalyasha/HRAgents/commit/e5b59b987e0508c159dfe461cd9c0b64555c560c))
* **web:** the compliance calendar on the compliance board ([c4ba755](https://github.com/davinakmalyasha/HRAgents/commit/c4ba7552ae09a8ede21a1ea65d8368c9bd37c9fc))
* **web:** the dashboard can sign in ([21de80b](https://github.com/davinakmalyasha/HRAgents/commit/21de80b118f57f388a094a8245ee58d34ed77f68))
* **web:** the operations page for dead letters ([21fe8ee](https://github.com/davinakmalyasha/HRAgents/commit/21fe8ee4870a6b386b8b9fa7685419d0df35e026))
* **web:** WhatsApp link composer in the communication panel ([c481438](https://github.com/davinakmalyasha/HRAgents/commit/c4814385e16ffe18039f557f1999ef8e281723c7))
* **web:** wire the attention-first home to real queues and fix datetime API contracts ([#11](https://github.com/davinakmalyasha/HRAgents/issues/11)) ([eddb386](https://github.com/davinakmalyasha/HRAgents/commit/eddb3866f05ae00d51c411ffe3a093a1b66748f2))
* **web:** wire the onboarding workspace into the shell with EN/ID copy ([5db6b10](https://github.com/davinakmalyasha/HRAgents/commit/5db6b10176df418a8c388660c7cfd36029581183))
* **web:** workspace metadata API and Ask HR chat with citations and handoffs ([#10](https://github.com/davinakmalyasha/HRAgents/issues/10)) ([4275200](https://github.com/davinakmalyasha/HRAgents/commit/427520093adad0e9c46fb8bdc77ade3309116991))
* **workspaces:** scope agent tools to the routed workspace and add handoff queue ([#7](https://github.com/davinakmalyasha/HRAgents/issues/7)) ([4402f95](https://github.com/davinakmalyasha/HRAgents/commit/4402f954c3ac6592de573a8f35239929fae4afc1))


### Bug Fixes

* **api,web:** the problem detail is typed as what it actually is ([c8f458c](https://github.com/davinakmalyasha/HRAgents/commit/c8f458cec4037313b1ee86b232daa9555c9c25d6))
* **audit:** eight sites were writing the weakest provenance claim onto the chain ([9c8b00f](https://github.com/davinakmalyasha/HRAgents/commit/9c8b00f27b848104f0aa147c25628993f66d8576))
* **auth:** 18 write routes were authorized by a read permission ([1354093](https://github.com/davinakmalyasha/HRAgents/commit/1354093f37cde06149897649df2f0d4bd9effbec))
* **auth:** a reviewer could file another reviewer's performance form ([edc2695](https://github.com/davinakmalyasha/HRAgents/commit/edc26956aaec3dbbb3db6a04c94747133e324058))
* **auth:** four sync endpoints mutated state with no actor ([e53b842](https://github.com/davinakmalyasha/HRAgents/commit/e53b842f6f7924b65b90b1a0860019f4a2362b80))
* **auth:** one employee could read another's HR chat thread ([12b8539](https://github.com/davinakmalyasha/HRAgents/commit/12b85395dab405dd04ebefceb1a8fe8f3924687e))
* **auth:** people administration is authorized by people:write, not people:read ([a595aa1](https://github.com/davinakmalyasha/HRAgents/commit/a595aa1eb5d5aca11294b24d41f6962a7a96550d))
* **auth:** the chain was losing provenance and role in three services ([9f8c99f](https://github.com/davinakmalyasha/HRAgents/commit/9f8c99f8a05743e9c41063225cd44e61cdfe624f))
* **auth:** the reminder sweep recorded its caller as the scheduler ([f17fad9](https://github.com/davinakmalyasha/HRAgents/commit/f17fad92a3d8100ad8683b3064f468838b1fc802))
* **auth:** the requester could sign off their own request ([a07dfb6](https://github.com/davinakmalyasha/HRAgents/commit/a07dfb6afb223bc0542ba408565b9dfc9276176a))
* **authz:** deciding an approval now checks the authority it is assigned to ([9dfd530](https://github.com/davinakmalyasha/HRAgents/commit/9dfd53087d32910fd643d226f8981b6be05cf8cc))
* **authz:** the fence that missed people.py now sees it, and eleven writes name a permission ([ad232aa](https://github.com/davinakmalyasha/HRAgents/commit/ad232aa8fc591928ea21ac726300c8252c6ebe5d))
* business dates are read in the business zone, not the host's ([b28e9f3](https://github.com/davinakmalyasha/HRAgents/commit/b28e9f3d29d7e4fa9c639c44018df1e6396acb11))
* **compliance:** a failing purge handler no longer stops the sweep ([7112856](https://github.com/davinakmalyasha/HRAgents/commit/7112856c52802c1055e8a1fe7fea6c969cc0384e))
* **compliance:** the consent gate fires before the document is read, and consent capture needs a human ([b6bd879](https://github.com/davinakmalyasha/HRAgents/commit/b6bd8799b3a2e9de21e4dad1101d0190d512b37a))
* **compliance:** the erasure chain claimed deletions that never happened ([3b477a0](https://github.com/davinakmalyasha/HRAgents/commit/3b477a0b9fd3fb86d50b4979d73ad13078106251))
* **db:** enforce foreign keys in the SQLite harness, and seed evaluation parents ([0377151](https://github.com/davinakmalyasha/HRAgents/commit/037715141771510ccf597c52faa5423449904b63))
* **db:** the calendar migration creates the tenant index the mixin declares ([e86438c](https://github.com/davinakmalyasha/HRAgents/commit/e86438cecd0f5cc14415ef6cc408ce62ea76cd7b))
* **hardening:** evict the least recently used bucket, never the live one ([342e8e5](https://github.com/davinakmalyasha/HRAgents/commit/342e8e5926e07da42111b739b550a403db5dc448))
* **identity:** one actor classification and one named-human gate ([dafc9f6](https://github.com/davinakmalyasha/HRAgents/commit/dafc9f6bb81a8c8fa664a07d71d32a937f9cc30d))
* **onboarding:** refuse agent actors with 403 and document waiver semantics ([3cb1f22](https://github.com/davinakmalyasha/HRAgents/commit/3cb1f22c0eac9f021d4fa3f6a105bbd84086b650))
* **payroll:** a cancelled run says why, everywhere it is read ([8cec803](https://github.com/davinakmalyasha/HRAgents/commit/8cec80399d092ec709e4a7939b0a1159668c30fe))
* **payroll:** exact Decimal money, progressive TER, absence proration, keyed rates ([9cca50a](https://github.com/davinakmalyasha/HRAgents/commit/9cca50a1dab8e9e5523149abe6b715a746cfa32f))
* **payroll:** implement THR, PTKP and minimum wage; drop hardcoded statutory rates ([549151f](https://github.com/davinakmalyasha/HRAgents/commit/549151f2d9f1bca255f08ced4d478267bfcb8931))
* **people:** type the contract page order tuple ([99282c9](https://github.com/davinakmalyasha/HRAgents/commit/99282c93bfe08a5fcc9605fba149c8935b95ab1c))
* **platform:** make rate tables, erasure, and ops honest ([efbe472](https://github.com/davinakmalyasha/HRAgents/commit/efbe4729e684191f5973ce7e049b70398c6d81d3))
* **recruiting:** a sub-floor score can no longer reject a candidate by itself ([499ca1c](https://github.com/davinakmalyasha/HRAgents/commit/499ca1c81a997134db5a756c47662355463661e4))
* **scoring:** a truncated document must not be scored as if it were whole ([13dba09](https://github.com/davinakmalyasha/HRAgents/commit/13dba09fb434233ff759ca6f1e01db7f175b538c))
* **security:** the escalation sweep ignored its id and named no actor ([2493a8e](https://github.com/davinakmalyasha/HRAgents/commit/2493a8e1aa2fd258bcae26b080edba0d1b7b05be))
* **security:** two ceilings a caller could simply walk around ([f5a9610](https://github.com/davinakmalyasha/HRAgents/commit/f5a9610619f7f8a87943c307360026b1a27088be))
* **web,api:** cancelling now asks why, and records it ([0399693](https://github.com/davinakmalyasha/HRAgents/commit/03996930750a2380a0874a5bb1075fc18fcd0d80))
* **web:** a dropped request must not read as a rejected one ([5096c6f](https://github.com/davinakmalyasha/HRAgents/commit/5096c6fd1c1a68e51cafefe561c1756e2ad361e9))
* **web:** growth sections no longer depend on the viewer having assignments ([f2460c7](https://github.com/davinakmalyasha/HRAgents/commit/f2460c746b5a61300ade17f4a308742ad073ff41))
* **web:** offboarding can start more than one exit, and a waiver says why ([b233290](https://github.com/davinakmalyasha/HRAgents/commit/b233290d94fdd954bcade84ccffb2244a256fd4f))
* **web:** the 390px pass — shrinkable identity, capped dialogs, wrapping chat ([f580c65](https://github.com/davinakmalyasha/HRAgents/commit/f580c65387fd75ca757fb16eeb95434fbb0b2bb9))
* **web:** two features still asked for a name the server now refuses ([6ab2ab5](https://github.com/davinakmalyasha/HRAgents/commit/6ab2ab509554884a9107f6dccf97326a8392f02e))
* **worker:** run the evaluation pipeline end to end ([2ff8c56](https://github.com/davinakmalyasha/HRAgents/commit/2ff8c5665c5bec8952d5a7be0345d4e05cbb8b99))


### Performance Improvements

* **audit:** counting entries no longer reads them ([567cead](https://github.com/davinakmalyasha/HRAgents/commit/567cead3265cfda5471871187357553495da5c6d))
* **audit:** stream chain verification and lock appends against races ([9522911](https://github.com/davinakmalyasha/HRAgents/commit/952291158ce9563d3487d42dc9ec485a162b9243))
* **db:** index tenant_id on every table, enforced structurally ([8bff884](https://github.com/davinakmalyasha/HRAgents/commit/8bff8846bd64120786dd550d5242fb1cea010214))
* **offers:** revisions are fetched once, not once per offer ([b792911](https://github.com/davinakmalyasha/HRAgents/commit/b7929114a0c2f806614c796422d0a0406c0cf014))
* **people:** one employee's documents is one query, not one per employee ([e3aa0fb](https://github.com/davinakmalyasha/HRAgents/commit/e3aa0fbc478167f60a7762be0ecaeae9225097d1))
* **recruiting:** a candidate lookup no longer scans the whole pipeline ([baad111](https://github.com/davinakmalyasha/HRAgents/commit/baad111f6fe075b5cb9949e5a70cb2fed076b775))
* **recruiting:** push communication read filters into SQL with indexes ([cadbb0b](https://github.com/davinakmalyasha/HRAgents/commit/cadbb0b6e4e3a856c1bf570ed3d069aeb5137a23))
* **tasks:** the reminder sweep asks the store once, not per review form ([1bb5430](https://github.com/davinakmalyasha/HRAgents/commit/1bb5430e571987c501299ea96ed73638b0af6195))
* **web:** read one page per queue on the home screen ([f39d4d3](https://github.com/davinakmalyasha/HRAgents/commit/f39d4d3bfb3ca4e112df1fdcf635485a198ad3c7))


### Documentation

* **architecture:** define board stage transition policy ([389a319](https://github.com/davinakmalyasha/HRAgents/commit/389a319cff46900409151edb54a830b3e20eba0f))
* **architecture:** document candidate communication automation bounds ([0796785](https://github.com/davinakmalyasha/HRAgents/commit/07967851fb0f8e1a7d734989088239a7d9e221fe))
* close the list-pushdown residual and name the Python-side lists ([cc9ddd5](https://github.com/davinakmalyasha/HRAgents/commit/cc9ddd5750065df03ab659d47a9f36cab31e3483))
* correct the claims that had drifted from the code ([107235f](https://github.com/davinakmalyasha/HRAgents/commit/107235fed13b8d39e5e98fc39497de7bc33f8382))
* correct the polish backlog against the code ([e90b5af](https://github.com/davinakmalyasha/HRAgents/commit/e90b5af0d2cd5b296357cc65bc9027deedcab939))
* deployment runbook and ops status ([94ac7ed](https://github.com/davinakmalyasha/HRAgents/commit/94ac7ed54a2380745d20a63e48d11e6dd061b59c))
* destructive tool gate shipped, 1069 backend tests ([28bd066](https://github.com/davinakmalyasha/HRAgents/commit/28bd066e0bc26c77b0f57bebfe4d419b17e2378a))
* document the first-run path ([9886897](https://github.com/davinakmalyasha/HRAgents/commit/988689716331918ddda9f7b27ebffd274a8e9087))
* document the scheduler runner ([6099bd2](https://github.com/davinakmalyasha/HRAgents/commit/6099bd280e8ebc22c7681b39e9d9292a70bc2bdd))
* one identity module, 1150 backend tests ([a02a8a5](https://github.com/davinakmalyasha/HRAgents/commit/a02a8a58d071d3c45444d61914f930a9d547e2fe))
* pre-queue preview shipped, 1053 backend tests ([243b100](https://github.com/davinakmalyasha/HRAgents/commit/243b100f866adf2fe2739883d1800709dd52cfda))
* record evidence plumbing and the remaining score rule ([80a36eb](https://github.com/davinakmalyasha/HRAgents/commit/80a36eb2dc16bf8cf7b9b16e5594578d0d6e5eb7))
* record hiring workspace progress in build plans and README ([1ddee18](https://github.com/davinakmalyasha/HRAgents/commit/1ddee18cfa4bcdc28dc9903c6cff43212b623422))
* record payroll run immutability ([f292d6e](https://github.com/davinakmalyasha/HRAgents/commit/f292d6e502b5b97d9f223f94349de9d0d807d9df))
* record rubric provenance and close the stale integrity lines ([5213ff0](https://github.com/davinakmalyasha/HRAgents/commit/5213ff07f51a1fa6e66ca450c3e4ef9468884b88))
* record the bounded ingest path ([b48ae6a](https://github.com/davinakmalyasha/HRAgents/commit/b48ae6a9213f8caad4abf75716ef259610d1ed85))
* record the capped home queues ([fe7b561](https://github.com/davinakmalyasha/HRAgents/commit/fe7b561fe6512c8beefcd1c78c6220cd62083aee))
* record the correlation ids and the first log lines ([e271ce2](https://github.com/davinakmalyasha/HRAgents/commit/e271ce2b6c7e07f254358be9bb0fd77647016fe3))
* record the email transport bridge ([1c0edfe](https://github.com/davinakmalyasha/HRAgents/commit/1c0edfe13ff372a4177ee4cf6bb24671e2c57da9))
* record the evidence-aware auto-schedule gate ([3049511](https://github.com/davinakmalyasha/HRAgents/commit/3049511e531979d006dcca79ceaa3b5d73ded1ea))
* record the home's truthful queue states ([1bb000b](https://github.com/davinakmalyasha/HRAgents/commit/1bb000b2e2d21c1ab35b0149125359651e7e0085))
* record the isolated purge failures ([1b2561f](https://github.com/davinakmalyasha/HRAgents/commit/1b2561f80b2294db02bf86ea3077ce8ef70a9767))
* record the logging additions, the eval truth, and the release blocker ([c817f53](https://github.com/davinakmalyasha/HRAgents/commit/c817f530e420293fd511ea3b61a48c05ce18a655))
* record the provider status surface ([e878b2c](https://github.com/davinakmalyasha/HRAgents/commit/e878b2c74bd4f29d66715113cd4c00fee1a4aec6))
* record the PWA install prompt and measured Lighthouse pass ([fb34ee2](https://github.com/davinakmalyasha/HRAgents/commit/fb34ee27be718fea574eab86012474237688176c))
* record the reference-integrity closure and the interviewer decision ([704baee](https://github.com/davinakmalyasha/HRAgents/commit/704baee7c260c018951649cbacf9f4aee8ea1e78))
* record the release automation's real state ([d94f89f](https://github.com/davinakmalyasha/HRAgents/commit/d94f89fc96fe8e25d98114bdc992462813882ddf))
* record the rubric registry and the remaining template-as-data gap ([732f420](https://github.com/davinakmalyasha/HRAgents/commit/732f420ad6e6a26271506c6054ebe0f19a3d79ee))
* record the shared approval-decision accessor ([377eb64](https://github.com/davinakmalyasha/HRAgents/commit/377eb640ed3009de1947d07bd3edcaecf6b64eca))
* record the transport state in the hiring dashboard ([629bbcd](https://github.com/davinakmalyasha/HRAgents/commit/629bbcd8dd6cc69e09063fc8ceb71d7470e853aa))
* record verified per-family thresholds ([3f991f5](https://github.com/davinakmalyasha/HRAgents/commit/3f991f5eb9a72befe90e408ef09871fba8324d6e))
* record WhatsApp manual links and reply SLA timers ([59c984b](https://github.com/davinakmalyasha/HRAgents/commit/59c984baba10803bfd7e8dabd5eabea54ab87aea))
* records workspace shipped, 1050 backend tests ([23e37f3](https://github.com/davinakmalyasha/HRAgents/commit/23e37f32c8a63c2982eb74b77edb0a6584384d18))
* remaining-work and the master plan now state the exact coverage. ([ef471c1](https://github.com/davinakmalyasha/HRAgents/commit/ef471c1eb4576f2f67428a9d375793170db0a919))
* say where the demo seed is visible ([693b515](https://github.com/davinakmalyasha/HRAgents/commit/693b515eed57467072bf0c4f115f87f943f001a4))
* sync the plan with the workspaces shipped this session ([013a2e1](https://github.com/davinakmalyasha/HRAgents/commit/013a2e180b21f531999b5530c8772130eaab3512))
* the pipeline runs, 1101 backend tests ([aef4557](https://github.com/davinakmalyasha/HRAgents/commit/aef455750e28d07faa4ddd915add4c016bbafc22))
* tick board transition items in build plans ([962c37c](https://github.com/davinakmalyasha/HRAgents/commit/962c37cb6f414aaf5333e4df3c7bb9d8749771b6))
* tick offer records in build plans ([dd2f78b](https://github.com/davinakmalyasha/HRAgents/commit/dd2f78ba6c228339eb4b5a67bcf98329316217ef))
* tick scheduling decision items in build plans ([515f552](https://github.com/davinakmalyasha/HRAgents/commit/515f55229b0edaa91e8b5e2f7724dc7ffe28fce7))
* tick the leftovers that are actually done, with the evidence ([b71f211](https://github.com/davinakmalyasha/HRAgents/commit/b71f2119f28e1a39a2f9c65692bb92cef1fd71a6))
* tick the onboarding workspace and refresh test counts ([f056e80](https://github.com/davinakmalyasha/HRAgents/commit/f056e8089c0873da75a1f9f48f0b145f4e93cf63))
* tick the payroll and dashboard items that already shipped ([7ba310d](https://github.com/davinakmalyasha/HRAgents/commit/7ba310dc70d9b5ce7d3c5c1edbba4b87d3a3cf62))

## Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Releases are prepared automatically by [release-please](https://github.com/googleapis/release-please):
merge the release PR to bump the version, tag, and publish. See
[`docs/plan/release-process.md`](docs/plan/release-process.md).
