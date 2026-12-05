# 13 — Implementation status

**Snapshot:** 2026-11-27 · **Edition:** free desktop (unsigned, no account, no telemetry)

This file is evidence, not a plan. It records what the UI can actually reach,
what the tests can prove, and what is deliberately still missing. The
pre-build design drafts live in [`../../archive/desktop-plan/`](../../archive/desktop-plan/README.md).

Legend: **Yes** = reachable from the app and covered by tests · **Partial** =
backend exists but a UI path or safety gate is incomplete · **No** = absent.

---

## 1. Current tree

| Item | Value |
|---|---|
| Rust workspace | 5 crates + Tauri shell |
| Database schema | **v16** — hash-bound statutory reviews, employee archive records, structured notification fields, plus v15 payroll inputs/loans/offer terms |
| Tauri commands | 209 registered in `apps/desktop/src/` |
| UI surfaces | 9 — Today, Hire, People, Pay, Attendance, Documents, Reports, Ask, Settings |
| Test evidence | run §6 on the release commit; no historical total is claimed |

---

## 2. Reachable and tested

| Area | State | Where |
|---|---|---|
| Shell, per-user install, single instance | **Yes** | `apps/desktop`, NSIS `currentUser` |
| Schema migration safety | **Yes** — seeded v10→v12 chat and holiday tests; v11 repair is idempotent | `store` migration tests, `0011`, `Store::migrate_to` |
| Password-bound key vault (Argon2id + ChaCha20-Poly1305) | **Yes** | `store/keyvault.rs`, `apps/desktop` startup/login |
| Legacy DPAPI key migration | **Yes** | `login` Legacy path, verified vault write then key-file removal |
| Recovery key (64-hex = data key), reset password, rebuild vault | **Yes** | `recover_with_key`, Recovery screen |
| Change password, recovery-key reveal/rotation, key-vault rewrap | **Yes** | `change_password`, Settings |
| Real lock: drop DB key + connection; unlock preserves 12h cap | **Yes** — idle lock is fail-safe, event-driven in the UI, and audit failure cannot leave the app unlocked | `lock`/`unlock`, `session_guard`, `App.tsx` |
| Reads fail closed after lock/expiry | **Yes** | `require_read`, `e2e_session` |
| Money in integer sen, business date | **Yes** | `core/money.rs`, `core/time.rs` |
| SHA-256 audit chain, append-only triggers, verify | **Yes** | `core/audit.rs`, migration `0007` |
| Audit truncation anchor | **Yes** — HMAC anchor in a protected sidecar + Windows Credential Manager; partial/mismatch states block login and require audited repair/re-anchor | `store/audit_anchor.rs`, `AuditAnchor.tsx` |
| Local logs / diagnostics | **Yes** — protected rolling log, panic hook, redacted JSON bundle | `core/logging.rs`, `export_diagnostics` |
| Deterministic scoring, evidence, policy outcome | **Yes** | `core/hiring.rs`, `Hire` |
| Offline extraction TXT/PDF/DOCX | **Yes** | `agents/documents_text.rs` |
| Encrypted CV extraction on the packaged path | **Yes** — uploaded bytes are decrypted before parsing; PDF and TXT covered by an encrypted-DB e2e | `tests/e2e_encrypted_documents.rs`, `extract_and_evaluate` |
| Provider extraction + recorded replay | **Yes**; the model returns only verbatim evidence, deterministic code scores it | `agents/provider.rs`, `hiring_services.rs` |
| Rejection over the merit floor needs a signed override | **Yes** | `request_rejection_override`, `decide_approval`, Reject dialog |
| Job create, filter, and one-step pipeline stages | **Yes** — UI plus ordered transitions; closed jobs reject new candidates | `Hire.tsx`, `Application::advance` |
| Candidate consent: pending default, grant, withdraw propagation | **Yes** — import now writes a consent record; withdrawal blocks scoring, offers, and messaging | `grant_consent`/`withdraw_consent`, `hiring_services.rs` |
| Leave working days, overlap, approval closure | **Yes** — Auto button uses the work calendar; overlap refused; deciding closes the Today approval | `leave_workdays`, `record_leave`, `decide_leave` |
| Payroll one approved run per period | **Yes** — service guard plus partial unique index; duplicate approved runs are refused | migration `14`, `compute_payroll`, `approve_payroll` |
| Offer and message terms survive reload | **Yes** — `position_title`/`note`, message `kind`/`sent_at` | migration `14`, `store` roundtrip tests |
| Company profile (legal name, NPWP, address) | **Yes** — editable in Settings; used by the company record | `update_company`, Settings |
| Employee CSV import | **Yes** — header CSV, all rows validate before one transaction; optional payroll fields | `import_employees_csv`, Settings |
| Attendance CSV import | **Yes** — `employee_no,date,in,out`, all-or-nothing, audited per row | `import_attendance_csv`, Attendance |
| Document expiry and PDF/image preview under CSP | **Yes** — upload accepts an optional expiry; CSP allows the blob previews | `Documents.tsx`, `tauri.conf.json` |
| Ask read-only records answers | **Yes** — headcount, who-is-on-leave-today, and a named employee's leave balance, cited as local records | `answer_from_records` |
| Scheduling, offers, messages, feedback | **Partial** — offer→employee, mailto, ICS, encrypted offer-letter PDF, and typed acceptance attestation exist; message templates remain | `hiring_services.rs`, `offer_letter.rs`, `HireWorkflow.tsx` |
| Offer letter + acceptance attestation | **Yes** — PDF generated from the approved terms, stored encrypted as a candidate document; typed name is checked and the letter SHA-256 is audited; explicitly not a qualified e-signature | `generate_offer_letter`, `sign_and_accept_offer` |
| Staff loans / advances | **Yes** — loan ledger, outstanding balance, payroll deduction restricted to the balance, repayment posted only at sign-off | migration `15`, `create_loan`, `approve_payroll` |
| Employee edit/exit + payroll profile | **Yes** | `update_employee`, People edit modal |
| Contracts create/list/terminate | **Yes** | `create_contract`, People Overview |
| Effective-dated compensation | **Yes** | `set_compensation`, People Overview |
| Leave types + entitlements + decisions | **Yes** | `create_leave_type`, `People` Leave tab |
| Attendance shifts + check-ins + summary | **Yes**; summary key now includes month/shift | `Attendance.tsx` |
| Payroll monthly/THR/final arithmetic + parity | **Partial** — arithmetic/parity pass; keyed TER, THR cap, severance, annual review, and hash-bound accountant review gates exist. Compute/sign-off blocks until current named reviews are recorded; the external accountant attestation itself is still pending | `core/payroll.rs`, `core/statutory.rs`, `ipc/lib.rs`, `parity/` |
| Payroll per-line inputs | **Yes** — bonus, additional allowance, loan, other deductions, severance, unused leave, day rate, and a mandatory reason; the signed run retains the operator inputs | `PayrollDecision`, migration `15`, `Pay.tsx` |
| Annual PPh 21 / 1721-A1 | **Yes as a review report** — approved monthly+THR runs, occupational allowance, PTKP, progressive brackets, withheld/delta; no automatic refund or payment | `reconcile_annual_pph21`, `annual_tax_reconciliation`, `Pay.tsx` |
| Leave calendar | **Yes** — month grid with holidays, working days, approved/pending requests, and half-day markers | `leave_calendar`, `People.tsx` |
| Deadline notifications | **Yes** — deterministic reminders persisted and deduplicated, bell/unread count, read/dismiss; scheduler refreshes them | migration `15`, `notifications`, `App.tsx`, `scheduler.rs` |
| Local logs + diagnostic bundle | **Yes** — rolling protected log, panic hook, JSON bundle with versions/counts/audit head and an operator-reviewable log tail | `core/logging.rs`, `export_diagnostics` |
| Packaged WebView2 smoke | **Host CDP pass; clean Windows CI smoke pass** — the clean-built MSVC release did setup → recovery key → Hire → review gate → packet export → table verify → named review → Bahasa switch → lock/unlock via Playwright CDP on this host. The clean `packaged-smoke` job passes the encrypted HR journey and a packaged launch/log check on `windows-latest`; WebView2 CDP cannot attach in the hosted session, so the full CDP journey remains host/self-hosted evidence | `e2e/packaged.spec.ts`, `scripts/run-packaged-e2e.mjs`, `desktop.yml` |
| Signed automatic updates | **Yes** — `tauri-plugin-updater` reads `latest.json` from the latest GitHub release, verifies the minisign signature, and installs only before sign-in or while locked. The release workflow runs only after the full desktop gate succeeds. The top bar carries a one-click update control (spinner while checking, percentage while downloading, badge when ready); Settings → Updates adds the version, last check, release notes, and the auto-install preference. Live drills: 0.1.8 → 0.1.9 → 0.1.11 → 0.1.13 all installed themselves with company data intact | `updater.ts`, `UpdateHost.tsx`, `App.tsx`, `release-desktop.yml`, `17-updates.md` |
| Opt-in 90-day stay signed in | **Yes** — off by default. Turning it on requires the password and writes a DPAPI-sealed record holding the SQLCipher key for this Windows user only (`hragents.remember.json`). The app then opens without the password for 90 days. Sign-out, key rotation (rewritten), restore, recovery, or expiry removes it; locking keeps it. Disclosed in the confirmation dialog and §3 | `remember.rs`, `set_stay_signed_in`, `try_remembered_sign_in`, Settings |
| HR role-play acceptance | **Host packaged pass** — a fresh install hired, onboarded, paid, backed up, and locked a 3-person company through the real WebView2 app. The pass found and fixed a Pay card-header overlap. Recorded in `18-hr-acceptance.md`; the reviewer/accountant fixtures are explicitly not production | `e2e/packaged.spec.ts`, `18-hr-acceptance.md` |
| Audit truncation anchor | **Yes** — HMAC-keyed sidecar + Windows Credential Manager, verified at login/scheduler, reset on restore/rotation; repair and explicit re-anchor are audited | `store/audit_anchor.rs`, `audit_anchor_status` |
| Recovery operator enrollment | **Yes** — a recovery-key holder can enroll a new operator when the old account is lost; audited before login | `enroll_operator_after_recovery`, Recovery |
| Statutory rate table entry + reauth verification | **Yes**; demo rows are unverified | `RateTablesModal`, `upsert_rate_table`, `verify_rate_table` |
| Blocking anomaly resolution with named reason | **Yes** | `resolve_payroll_anomaly`, Pay modal |
| Company payroll from preview | **Yes** — server-rebuilt preview, explicit attendance decisions, explicit THR policy | `compute_payroll_from_preview` |
| Payroll sign-off, payslip, XLSX packet | **Yes** | `approve_payroll`, `payslip`, `export_payroll` |
| Today approvals from payroll/leave/document/rejection | **Yes** for those four; offers, interviews, growth, and offboarding are not queue items yet | `open_approval`/`close_approval` in the owning flows |
| Reports + org tree | **Yes**; some month/error polish remains | `reports.rs`, `Reports.tsx` |
| Growth cycles/assignments/goals | **Partial** — demo defaults and synthetic progress remain | `growth*.rs`, `PeopleGrowth.tsx` |
| Offboarding checklist + final pay link | **Yes** — requires an approved FINAL run containing the employee | `offboarding.rs`, `growth_services.rs` |
| Erasure: approval, executor, blob deletion, VACUUM | **Yes**; still not one SQL transaction | `compliance_services.rs`, migration `0007` |
| Retention policies/holds/sweep/purge | **Yes** — due candidates purge through the erasure lifecycle after reauth | `purge_retention_due`, Compliance |
| Breach report/contain/notify/close | **Yes** | `Compliance.tsx` |
| Document vault upload/read/verify | **Yes**; PDF renders inline, verify re-hashes | `Documents.tsx`, `verify_document` |
| Document request attach/verify/reject | **Yes** | `Documents.tsx`, `growth_services.rs` |
| Full backup set (DB + documents + key vault + manifest) | **Yes** — the raw install key is never archived; archive, staging, and restored files are 0600/DACL-protected | `backup_set`, Settings |
| Automatic backup on setup/unlock (24h, keep 7) | **Yes** | `maybe_auto_backup` |
| In-app restore with pre-restore snapshot + path rebase | **Yes** | `restore_backup_set`, Recovery |
| Global search over people/candidates/jobs/policies/documents | **Yes**; hits open the record | `ipc/search`, `App.tsx` |
| Frontend bundle | **315.17 kB / 95.94 kB gzip** initial; shared UI chunk 143.77 kB / 46.52 kB gzip; Pay route 58.51 kB, Hire 52.54 kB, People 48.32 kB, Compliance 21.96 kB; preview mock lazy 58.24 kB | `npm run build` |
| Ask with citations | **Yes** — full-LLM agent (`agent_act`): the model drives read tools (max 4 turns), then answers or returns an action proposal; deterministic code only reads, validates, and executes via existing gated commands after operator Confirm. Persisted history, atomic clear, 90-day retention; floating bubble on every surface shares the `useAgent` hook with the Ask page; CV scoring stays deterministic | `agent_loop.rs`, `agent_helpers.rs`, `Ask.tsx`, `AskBubble.tsx`, `useAgent.ts`, `ProposalCard.tsx` |
| Big-company UI pass (2026-12-06) | **Yes** — shared toast/confirm/reason/query-state primitives; every destructive one-click routed through confirmation or an audited reason dialog; `window.prompt` eliminated from product flows. People: directory search/status filter/CSV export, per-employee tab mounts, compensation resolved as-of today (future-dated rows shown separately), exit only via offboarding (`E_EXIT_VIA_OFFBOARDING`), searchable employee picker. Hire: pipeline search/stage/sort, real job status control, multi-slot schedule proposals, decline schedule, message queue/cancel/reply, offer send/decline/onboard confirmations, batch import processes every file (sequential 100-file batches). Pay: run list from header summaries (no full line hydration) with filters, detail fetched per selection, preview editor with search/paging/bulk-fill/inline row validation, payslip print/download + whole-run payslip export, readiness-gated sign-off, fenced demo seed. Attendance: month register, shift selection, weekday-masked shifts, audited check-in correction/deletion with reauth, CSV preview/template/row errors. Documents: global vault surface with FTS search, filters, full hash, modal preview, owner deep links. Reports: CSV exports, per-section states, no silent caps, drill-through. Today: subject-aware deep links, clickable reminders/outbox, leave snapshot picker. Settings: section jump-nav, operator-disable dialog, holiday confirmation, save toasts. Ask: history restores locally instead of re-billing the LLM, shared thread, clear-with-confirm. Separation of duties: approvals record their requester; a second active operator must sign off (`E_SELF_APPROVAL`), single-operator self-sign-off is flagged in the audit payload | `components/ui.tsx`, `EmployeePicker.tsx`, `DocumentsVault.tsx`, screens above, `crates/hragents-ipc/src/lib.rs` |
| Multi-operator add/disable UI | **Yes** — 1–3 accounts, reauth, last-operator guard | `Settings`, `create_operator`, `keyvault.rs` |
| Rate-table editor UX | **Per-field editor + review ledger** — bracket/overlap validation, canonical content hashes, named accountant attestations, and XLSX + JSON review packets | `RateTables.tsx`, `StatutoryReview.tsx`, `validate_rate_table_shape` |
| i18n / dark theme | **Yes** — 1,318 static keys, centralized status labels, error-code summaries, structured reminder/briefing text, CSV export/verify, and an auditable reviewer record; unknown server text and record data stay as entered | `i18n.tsx`, `i18n-tools.mjs`, `status.ts`, Settings |
| Batch CV intake / offer→employee / mailto-ICS buttons | **Yes** — chunked resumable intake, bulk consent + scoring from stored CVs, offer→employee, mailto, ICS, offer-letter PDF, and typed acceptance attestation exist | `batch_stream.rs`, `Hire.tsx`, `HireWorkflow.tsx` |
| In-app import of legacy JSON | **Yes** — Rust file picker, pre-import backup, preview/commit | `legacy_import_*`, Settings |
| Provider settings UI | **Yes** — 4 presets (ChatGPT, Claude, Gemini, OpenCode Go) + custom gateway; key pasted once and DPAPI-sealed (never env, never shown); live model fetch with curated fallback; consent checkbox + session + audit gate (no password field) | `Settings.tsx`, `provider.rs`, `agent_helpers.rs` |
| Retention purge / employee anonymization | **Yes** — candidate purge and employee archive+anonymize use transactions and queued blob deletion; holds, unresolved payroll, typed confirmation, and residual-PII disclosure gate the employee path | `employee_retention.rs`, `archive_crypto.rs`, Compliance |
| Audit write + domain write in one transaction | **Yes for domain writes** — offboarding, offer decline/expiry, ask-provider history, retention seed/purge, and employee archive/anonymize now join the existing transactional receipts; filesystem export receipts follow the completed export | `Store::transact`, `StoreTx`, `pending_effects` |
| Velocity: command async/spawn_blocking | **Yes** — long operations run off the UI thread; search uses a read-only SQLCipher connection; payroll export has progress/cancel. Writes stay single-writer by design | `apps/desktop`, `Store::open_read_only` |

---

## 3. Safety gates

- **No auto-rejection.** Overrides are explicit rows; `reject_candidate` refuses
  an above-floor rejection without an approved override.
- **No payment execution.** XLSX review packet only.
- **No shell tools.** No command surface exists.
- **No hardcoded statutory rates for production.** Demo rows are saved
  unverified; verification requires a source note and fresh reauth.
- **Named human.** Audit actor comes from the session, not the request body.
- **Encryption at rest.** SQLCipher + ChaCha20-Poly1305 documents; backup
  archives include the wrapped key vault, never a plaintext key.

Known residual gaps:

- Retention purges due candidates and supports employee archive+anonymize. The live profile loses direct identity, but signed payroll snapshots and append-only audit payloads retain the recorded name; the UI discloses this before action.
- Erasure is not one SQL transaction; a crash between statements can leave a
  partial purge (the receipt and status are written after the deletes).
- Some growth/compliance/auth receipts still save and audit in separate
  transactions; the scheduling, offer, message, feedback, attendance,
  job/stage, leave, company, evaluation, and payroll paths are atomic.
- Payroll now enforces a hash-bound accountant review ledger. Monthly/adjustment
  compute requires current reviews for all seven monthly tables; THR also
  requires the current THR PPh 21 policy review; final sign-off requires a
  review bound to the computed run; annual export requires a report-hash review.
  Preview remains available. The demo tables are still illustrative and the
  external accountant attestation has not been supplied.
- The `Pph21Annual` table drives a review report, not an automatic refund or
  payment; the operator must decide how an under/over-withholding is settled.
- Provider scoring is a transparent evidence-count policy, not a semantic
  judgment; it must not be marketed as a model score.
- The static UI, known status labels, mapped error codes, reminders, and
  briefings are localized in English and Bahasa Indonesia. Unknown server text,
  record data, and provider output remain as entered/English. `i18n:export`
  produces the CSV review packet; `i18n:verify` checks placeholders and
  untranslated text; `i18n:record-review` records a named reviewer and hash. A
  native-speaker review is still pending.
- The packaged WebView2 CDP smoke passes on this host (`npm run test:e2e:app`)
  against the embedded-asset build, including a rerun against the installed
  signed release. The clean `windows-latest` `packaged-smoke`
  job passes the encrypted HR journey plus a packaged launch/log check. The
  hosted runner cannot expose WebView2 CDP from its non-interactive session.
  A second interactive clean VM was considered and explicitly waived by the
  operator (2026-11-30): no VM is available and, for single-company use, the
  clean-CI smoke plus the host installed-release journey are accepted as
  sufficient.
- Domain writes and their audit receipts now commit together. File exports and
  post-commit blob deletion are acknowledged separately; blob deletion is
  queued in the same transaction and retried on the next unlock.
- The audit anchor now has two slots on Windows: a protected sidecar and an
  instance-scoped Credential Manager entry. Missing one slot blocks login and
  offers repair; disagreement requires restore or explicit audited re-anchor.
  This defends file deletion and casual rollback, not a compromised process
  running as the same Windows user. Non-Windows builds report the second slot
  as unsupported.
- Local logs are ACL-protected but not encrypted at rest; they deliberately
  avoid record contents, names, and amounts.
- The current key file is removed after migration, but an OS-level secure erase
  is not guaranteed.
- `keys.json` uses the inherited Windows ACL; an explicit current-user DACL is
  still to add.
- Retention/backup/scheduler jobs only run while unlocked.
- **Stay signed in is a deliberate weakening of the password gate.** When it  is on, the database key is DPAPI-sealed for the current Windows user, so
  anyone who can already use that Windows account can open HRAgents without
  the HR password for up to 90 days. It does not defend a compromised Windows
  session; OS login, a short Windows lock timeout, and full-disk encryption
  still matter. Off by default, password-gated, audited, and removed by
  sign-out, restore, recovery, key rotation, or expiry.

---

## 4. Gate status — honest

| Gate | Status |
|---|---|
| **G0** shell + encrypted DB + login | **Pass on the dev slice, stronger model.** Password unwraps the vault; lock closes the DB; reads fail closed. |
| **G1** employee/onboarding | **Pass on the dev slice.** Employee edit/exit and contracts are now present. |
| **G2** hiring case file | **Partial.** Job create/filter, encrypted extraction, batch consent + scoring, scheduling, offers, feedback, encrypted offer-letter PDF, typed acceptance attestation, offer→employee with compensation/contract, and override sign-off exist; a richer offer terms dialog and message templates remain. |
| **G3** payroll | **Closer.** Rate entry/verification, anomaly exceptions, company runs, per-line inputs, loans, duplicate-run guard, sign-off, payslip, export, THR cap, severance, annual review, and hash-bound accountant review gates exist. Mid-month hire/exit and unpaid leave prorate; the external accountant attestation for demo/operator tables remains. |
| **G4** docs/compliance | **Closer.** Consent/rejection gates propagate; erasure and retention remove blobs through queued effects; employee archive+anonymize is passphrase-protected, hash-recorded, and audited with residual-PII disclosure. |
| **G4** import | In-app legacy `hragents-export/1` import exists; employee/attendance CSV import does not. |
| **G5** no Python | Cut executed 2026-11-04. `parity/` is frozen. |
| **G6** installable free build + recovery | **Partial.** Installer, auto/manual backup, and in-app restore exist; pilot is open. |

**Threat model.** Encryption protects a stolen disk, a copied database, or a
backup without the password/recovery key. It does not defend a process already
running as the logged-in Windows user; OS login and full-disk encryption still
matter.

---

## 5. Documentation

- Current product/security/UI: `00`, `06`, `07`.
- Status: this file.
- Key-custody decision: [`../../adr/0017-password-bound-key-custody.md`](../../adr/0017-password-bound-key-custody.md).
- Pre-build drafts: `../../archive/desktop-plan/` — history only.

---

## 6. Reproducible evidence

```bash
cd rust
cargo test --workspace --exclude hragents-desktop
cargo clippy --workspace --exclude hragents-desktop --all-targets -- -D warnings
cargo fmt --all -- --check
cargo test -p hragents-store --features sqlcipher
cargo test -p hragents-ipc --features sqlcipher --test e2e_keyvault
cargo test -p hragents-ipc --features sqlcipher --test e2e_encrypted_hr_journey

cd apps/desktop/ui
npm run typecheck
npm run build
npm run check:tokens
npm test
npm run test:e2e
npm run a11y
# packaged WebView2 path: build embedded assets first, then point at the exe
cd ../.. && npx --yes @tauri-apps/cli build --no-bundle
cd ui && HRAGENTS_APP_EXE=<release>/hragents-desktop.exe npm run test:e2e:app
```

Tauri shell:

```bash
export PERL5LIB=/tmp/perllib MSYS2_ENV_CONV_EXCL=PERL5LIB PATH=/tmp/mkshim:$PATH
cargo check -p hragents-desktop
cargo clippy -p hragents-desktop --all-targets -- -D warnings
```

Docs:

```bash
.venv/Scripts/python.exe -m mkdocs build --strict
```

---

## 6a. Packaged installer drill (2026-11-25)

The NSIS installer (`HRAgents_0.1.0_x64-setup.exe`, SHA-256
`E301C3252E51554AE79E018C75FFEBA78C24AD121B4B001611226F60BFEAD23C`) installed
silently into `D:\hragents-drill-install` and ran against a real v10 fixture.
Login as `rina` upgraded the vault to schema 12 without losing the employee;
Settings wrote `backup.hrbackup` (manifest `schema_version: 12`,
`key_included: false`, `keys_included: true`, raw install key absent);
manual lock/unlock worked; the recovery screen restored the set, wrote a
pre-restore snapshot, and the app re-signed in after Reload. `inspect_vault`
then reported
`schema=12 employees=1 holidays=1 compensations=1 leave_balances=1 audit=6 integrity=ok`.

Screenshots and `DRILL_OK` output: `D:\hragents-drill\results\`. The host's own
app data was backed up before the drill and restored afterwards; the installer
uninstalled with exit 0 and its directory was removed. This is not the clean-VM
checklist in `14-release-drill.md` §2 — OS-image, second-instance, and elevation
checks remain open.

---

## 6b. Hardening pass (2026-11-27)

This pass closed the defects that made the packaged build differ from the test
harness:

- **Encrypted document extraction**: `extract_and_evaluate` now decrypts through
  the same helper as preview/verify. Three encrypted-DB tests upload a real PDF
  and TXT CV, extract/read/verify the bytes, and assert the evidence quote.
  A fourth test runs the full journey: batch CV → consent → score → stages →
  offer → employee/compensation/contract → verified rates → payroll sign-off.
- **Model boundary**: the provider prompt no longer asks for a score. It returns
  verbatim evidence only; the quote must be a substring of the document; code
  scores validated evidence (one quote 60%, each extra 20%, capped at 100%).
  A fabricated quote is an error.
- **Payroll double-pay**: service checks refuse a second approved run for a
  period, and migration 14 adds a partial unique index. Adjustment remains an
  advanced path; the UI now warns that it bypasses compensation/attendance.
- **Atomic receipts**: schedule, offer, message, feedback, shift, check-in,
  job/stage, salary/company, leave decision, evaluation, and document-request
  writes use one domain+audit transaction.
- **Hiring flow**: job creation/filter and one-stage-at-a-time transitions are
  reachable; offers require the offer stage and consent; accepted offers create
  the employee, a permanent contract, and compensation from the offer salary.
  Batch intake
  now has an explicit “grant consent & score” action that decodes the stored
  CVs and writes one audited evaluation per candidate.
- **Leave/attendance**: entitlement uses the leave type's quota; the UI can
  count working days through the calendar; overlaps are refused; decisions
  close their Today approval; attendance summary subtracts approved leave.
- **Persistence**: offer title/note and message kind/sent-at are stored and
  round-trip tested. Consent granted at import writes a record, so withdrawal
  works.
- **Operability**: company profile is editable; employee and attendance CSV
  import validate all rows before writing; document upload accepts an expiry
  date; the CSP allows blob previews; the rate-table editor is reachable after
  7/7; scheduler backups are pruned; rotation journals are resumed on
  login/unlock/recovery; setup validates before creating a database.
- **Honesty**: the static interface is fully translated; server messages and
  record data stay as entered. The false "5 documents indexed" and "counts and
  balances" claims were removed.

Evidence:

```bash
cd rust
cargo test --workspace --exclude hragents-desktop   # all pass
cargo clippy --workspace --exclude hragents-desktop --all-targets -- -D warnings
cargo fmt --all -- --check
cargo test -p hragents-ipc --features sqlcipher --test e2e_encrypted_documents
cargo test -p hragents-ipc --features sqlcipher --test e2e_encrypted_hr_journey
cargo test -p hragents-store --features sqlcipher
cd apps/desktop/ui
npm run typecheck && npm run build && npm run test:e2e
```

Phase A evidence: `statutory_review_gate_blocks_compute_but_preview_stays_available`,
`editing_a_reviewed_rate_table_invalidates_the_review`,
`final_run_review_is_bound_to_the_computed_run_hash`,
`annual_report_export_requires_a_current_named_review`, and
`statutory_packet_exports_hash_and_signature_block` pass; the encrypted HR
journey records fixture reviews before sign-off. Phase B evidence:
`verification_distinguishes_missing_partial_and_mismatch`,
`partial_slots_are_detected_and_repaired`, the real Credential Manager
round-trip, and `audit_anchor_partial_and_mismatch_require_explicit_repair`
pass; restore and key-rotation tests re-establish both slots. Phase C evidence:
`offboarding_and_policy_seed_roll_back_when_the_receipt_fails`,
`offer_decline_and_expiry_sweep_are_atomic`,
`retention_purge_rolls_back_rows_and_queues_blob_deletion_after_commit`,
`employee_retention_blocks_holds_and_unresolved_payroll`, and
`archive_and_anonymize_preserves_payroll_audit_and_encrypted_evidence` pass.
Phase D evidence: `i18n:verify` passes 1,318 keys with placeholder parity and
an untranslated allowlist; `i18n:export` writes the review CSV; the UI unit
test maps statuses and error codes into Bahasa; reminder/briefing DTOs carry
codes and parameters round-trip tested through notification persistence.
Phase F evidence: clean Windows run
[46250847982](https://github.com/davinakmalyasha/HRAgents/actions/runs/46250847982)
at `67f145a` passes Rust, SQLCipher, UI, parity, encrypted HR journey, and
packaged launch/log smoke. The clean-built MSVC binary also passed the expanded
packaged CDP journey on this host: review gate, packet export, table verify,
named review, Bahasa switch, and lock/unlock. The preview E2E records an
accountant review through the real modal, and the employee retention modal is
exercised for blockers and residual-PII disclosure.

## 6c. Audit hardening pass (2026-11-30)

Two read-only audits (payroll gates; session/lock/audit) reported 4 blockers.
All four were verified against the code and fixed in the same tree:

- **Search bypassed the 12h absolute expiry.** `with_read_store` checked only
  the mode flag; an expired-but-unpolled session kept serving PII through
  `search`. It now fails closed through the service session check and drops
  to the login gate, mirroring `current_session`.
- **Restore had crash windows that bricked login.** The snapshot/install
  sequences moved files one rename at a time with rollback only on returned
  errors. The restore now writes a journal before moving anything; startup
  flags a leftover journal and blocks login with the snapshot path; a new
  `repair_interrupted_restore` command (recovery-key gated) rolls the
  snapshot back via a tested `backup_set::rollback_snapshot` helper, which
  refuses an incomplete snapshot instead of destroying evidence.
- **Duplicate guard keyed on exact day.** Monthly/THR runs for different days
  of one month could both be approved and pay twice. Monthly/THR periods are
  now normalized to month-start at the single compute choke point; the
  service guard and the partial unique index agree again.
- **Direct `compute_payroll` bypassed every per-line gate.** Loan deductions
  reduced net pay without ever posting a ledger repayment; severance and
  leave payout were silently dropped on monthly runs; THR ran on unconfirmed
  policy. The direct path now rejects off-ledger loan deductions, enforces
  the same kind/input rules and THR confirmations as the preview path, and
  aligns per-input THR flags with the confirmed policy.

Also fixed in the same pass: per-employee anomaly resolve scoping
(`E_ANOMALY_AMBIGUOUS` instead of silently clearing other employees, with the
UI passing the row's employee), database-first password-change ordering (the
vault-first order deadlocked when the DB update failed), private ACL on the
audit export, zeroized in-memory DB keys on lock, and an honest duplicate-run
message (adjustments can never be approved, so it no longer prescribes one).

New regression tests: mid-month duplicate refusal (compute + approve paths),
direct-path loan/severance/negative/THR rejections, per-employee resolve
scoping through to sign-off, and snapshot rollback (complete + incomplete).

Remaining high-priority work is listed in §7 and §3.

## 6d. Big-company UI/UX pass (2026-12-06)

Three read-only audits (People/Hire, Pay/Attendance/Reports/Documents,
shell/Today/Settings/Compliance) ranked defects against a busy-HR,
500–5,000-record scale bar. Findings and fixes:

- **Trust and destructive actions.** There was no toast or confirm
  primitive; erasure approve/reject, hold release, breach contain/close,
  holiday removal, and policy deletion were single clicks, several with
  hardcoded reasons ("not eligible for erasure", "Device locked and
  credentials rotated"), and `window.prompt` carried passwords
  (operator disable, message queue, consent) and reject reasons with silent
  no-ops below the length floor. Now: `ToastProvider`, `ConfirmDialog`,
  `ReasonDialog` (visible reason, inline validation, optional password),
  and `QueryState` (loading/error/empty, never "empty" on failure) live in
  `components/ui.tsx`; all listed actions require an explicit dialog and a
  real operator reason.
- **Separaton of duties.** Approvals never recorded their requester, so the
  rejection-override flow let the same person request and sign off. The
  requester is now stored; with a second active operator, sign-off by the
  requester fails with `E_SELF_APPROVAL`. Single-operator installs still
  work but the audit payload carries
  `self_sign_off_single_operator: true`.
- **Offboarding bypass.** The employee edit form could set `exited` directly,
  skipping reauth and the approved-final-run gate. `update_employee` now
  refuses the transition (`E_EXIT_VIA_OFFBOARDING`); exits go only through
  the offboarding tab. Regression test:
  `employee_edit_cannot_mark_exited_bypassing_offboarding`.
- **Fake data in production paths.** The CV evaluation dialog pre-filled an
  invented Rust-engineer CV that one click would score as the candidate's;
  the live-model fallback notice closed before it could be read; job status
  could never change; demo rate seeding stacked duplicates. The CV box is
  empty with guidance, the fallback keeps the dialog open, job status is a
  real control, and demo seeding is confirmed, deduplicated, and audited.
- **Scale.** Payroll runs listed by hydrating every line of every run
  (N+1); a `payroll_run_summaries` projection now returns picker fields and
  detail loads for the selected run only. The preview editor rendered every
  employee with ~12 inputs each and stopped at the first invalid row; it now
  searches, pages 25 rows, bulk-fills, validates every row inline, names
  offenders, and jumps to the first one. Payslips had no print/download/bulk
  path; they now print, download HTML, and export the whole run as one
  bundle. Attendance was a single-employee form with no register, no
  correction path, and first-shift-only math; it is now a month register
  with shift selection, weekday-accurate shift creation, findings, audited
  check-in edits/deletes (reauth), and CSV preview + template. Reports
  silently truncated at 50/200 rows and had no export; caps are gone and
  every section exports CSV and drills through. Documents had no global
  vault; `search_documents` (FTS) is wired to a new surface with filters,
  full hashes, modal preview, and owner deep links. People gained directory
  search/status filter/CSV export and compensation resolved as of today.
- **Navigation and feedback.** Today's approvals dropped their subject ids
  for every kind except payroll/rejection and reminders had no action at
  all; rows now deep-link by subject type, reminders/outbox are clickable,
  and the leave snapshot has an employee picker. Global search is a real
  combobox (arrows/Enter, ARIA active option); notifications deep-link,
  mark-all-read, and no longer swallow failures. Hire header buttons open
  their dialogs instead of scrolling. Settings has a sticky section
  jump-nav.
- **Ask.** The hook claimed to share state but kept per-instance chat, and
  clicking history re-sent the question to the LLM (double billing). The
  thread is now module-shared across page and bubble, hydrates from
  persisted history, restores turns locally, clears with confirmation, and
  the working indicator is an `aria-live` region.
- **Review/growth forms.** The review response flow was two
  `window.prompt`s that hardcoded answer keys; it now renders the
  assignment's actual questions (rating/text/yes-no) with required
  validation. Goal progress uses a slider plus exact percent dialog, cycle
  dates validate, and the offboarding final-pay select no longer calls the
  command with an empty run id.

Evidence: UI typecheck, token check, 1,620-string i18n verify, 11 unit
tests, and the 13-test preview suite (9 surfaces, light/dark a11y, zero
serious axe issues) pass. Rust: `hragents-store` 53 tests, `hragents-ipc`
96 tests (including the new self-approval, exit-bypass, and check-in
correction regressions), clippy `-D warnings`, fmt clean. Preview
screenshots for the new Pay/Attendance/Documents/Reports surfaces were
produced during the pass.

**Live install verification (2026-12-06).** The host install updated
0.1.24 → 0.1.31 → 0.1.32 through the signed auto-updater without losing
the company, provider key, or session. On 0.1.32: Pay listed the two real
runs from header summaries with net Rp21,877,500 for the signed November
run; its payslip dialog showed Andi's real earnings and Print/Download
controls. Attendance's searchable picker found "Sari Wulandari · E-002 ·
Staff Keuangan · Keuangan", the month register rendered workdays/findings,
and the November check-in row (2026-11-28, 08:05–18:15, manual) opened the
audited edit dialog. Reports exposed three CSV exports; Settings showed
the jump-nav and the four provider presets with the saved key. The pass
also found a real defect on the live build: the employee picker called
`search_employees`, which existed in the IPC service but was never
registered as a Tauri command, so searches silently returned nothing;
`8f43cd7` registers it and a scripted audit now confirms all 215 commands
invoked by the UI are present in the handler.

## 7. Next, in order

1. Record the external accountant's named review of the operator/demo TER,
   annual, severance, THR, final-settlement, and 1721-A1 packet. The software
   gate and review packet exist; the human attestation is still pending.
2. Native-speaker review of the 1,340-key Bahasa catalog using the exported
   CSV and hash-bound review record; unknown server text falls back to English.
3. Payroll correction flow: cancelling or superseding an approved run. The
   duplicate guard now refuses a second approval with an honest message, but
   no void/supersede command exists yet, and Adjustment runs stay blocked.
4. Message templates and the richer offer-terms dialog.
5. UI follow-ups from the 2026-12-06 pass: document delete/replace (needs a
   backend command and an audit design), archived-employee list/verify and
   import-batch history surfaces for the commands that already exist,
   Settings split into tabs with lazy queries (the jump-nav is a stopgap),
   and a report date-range parameter on `company_report`.
