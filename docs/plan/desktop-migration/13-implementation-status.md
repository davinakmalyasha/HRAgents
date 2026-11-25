# 13 — Implementation status

**Snapshot:** 2026-11-25 · **Edition:** free desktop (unsigned, no account, no telemetry)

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
| Database schema | **v12** — `pending_effects`, `holidays`, `import_batches/items`; the duplicate `public_holidays` table is gone |
| Tauri commands | 187 registered in `apps/desktop/src/` |
| UI surfaces | 8 — Today, Hire, People, Pay, Attendance, Reports, Ask, Settings |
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
| Deterministic scoring, evidence, policy outcome | **Yes** | `core/hiring.rs`, `Hire` |
| Offline extraction TXT/PDF/DOCX | **Yes** | `agents/documents_text.rs` |
| Provider extraction + recorded replay | **Yes**; live test ignored | `agents/provider.rs` |
| Rejection over the merit floor needs a signed override | **Yes** | `request_rejection_override`, `decide_approval`, Reject dialog |
| Candidate consent: pending default, grant, withdraw propagation | **Yes** | `grant_consent`/`withdraw_consent`, Hire/Compliance |
| Scheduling, offers, messages, feedback | **Partial** — offer→employee, mailto, and ICS buttons exist; batch CV intake remains | `hiring_services.rs`, `HireWorkflow.tsx` |
| Employee edit/exit + payroll profile | **Yes** | `update_employee`, People edit modal |
| Contracts create/list/terminate | **Yes** | `create_contract`, People Overview |
| Effective-dated compensation | **Yes** | `set_compensation`, People Overview |
| Leave types + entitlements + decisions | **Yes** | `create_leave_type`, `People` Leave tab |
| Attendance shifts + check-ins + summary | **Yes**; summary key now includes month/shift | `Attendance.tsx` |
| Payroll monthly/THR/final arithmetic + parity | **Yes** in core | `core/payroll.rs`, `parity/` |
| Statutory rate table entry + reauth verification | **Yes**; demo rows are unverified | `RateTablesModal`, `upsert_rate_table`, `verify_rate_table` |
| Blocking anomaly resolution with named reason | **Yes** | `resolve_payroll_anomaly`, Pay modal |
| Company payroll from preview | **Yes** — server-rebuilt preview, explicit attendance decisions, explicit THR policy | `compute_payroll_from_preview` |
| Payroll sign-off, payslip, XLSX packet | **Yes** | `approve_payroll`, `payslip`, `export_payroll` |
| Today approvals from payroll/leave/document/rejection | **Yes** | `open_approval`/`close_approval` in the owning flows |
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
| Frontend bundle | **289.70 kB / 89.71 kB gzip** initial; Hire route 83.78 kB virtualized; preview mock lazy 50.87 kB | `npm run build` |
| Ask with citations | **Yes** — persisted history, atomic clear, 90-day retention default | `agent_helpers.rs`, `Ask.tsx` |
| Multi-operator add/disable UI | **Yes** — 1–3 accounts, reauth, last-operator guard | `Settings`, `create_operator`, `keyvault.rs` |
| Rate-table editor UX | **Advanced JSON editor** — usable, not yet a per-field form | `RateTables.tsx` |
| i18n / dark theme | **Yes** — root providers, Settings controls, both themes pass axe | `i18n.tsx`, Settings, `index.html` |
| Batch CV intake / offer→employee / mailto-ICS buttons | **Partial** — chunked resumable intake is in; offer→employee remains manual | `batch_stream.rs`, `Hire.tsx` |
| In-app import of legacy JSON | **Yes** — Rust file picker, pre-import backup, preview/commit | `legacy_import_*`, Settings |
| Provider settings UI | **Yes** — server-side, reauth, connection test, no renderer endpoint | `Settings.tsx`, `provider.rs` |
| Retention purge execution | **No** | — |
| Audit write + domain write in one transaction | **Yes** — employees, compensation, contracts, jobs/rubrics, policies, onboarding, leave, documents, evaluations, approvals, payroll, consent, rates, offers, and erasure use `StoreTx`; outbox for blobs. Auth/export receipts are standalone by design | `Store::transact`, `StoreTx` |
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

- Retention purges due candidates only; employee anonymization/archive policies are still a review list.
- Erasure is not one SQL transaction; a crash between statements can leave a
  partial purge (the receipt and status are written after the deletes).
- Audit append is still a separate transaction from the domain write; a crash
  can lose the receipt for a committed row.
- Final-pay link accepts any payroll run, not necessarily a FINAL run for the
  same employee.
- The current key file is removed after migration, but an OS-level secure erase
  is not guaranteed.
- `keys.json` uses the inherited Windows ACL; an explicit current-user DACL is
  still to add.
- Retention/backup/scheduler jobs only run while unlocked.

---

## 4. Gate status — honest

| Gate | Status |
|---|---|
| **G0** shell + encrypted DB + login | **Pass on the dev slice, stronger model.** Password unwraps the vault; lock closes the DB; reads fail closed. |
| **G1** employee/onboarding | **Pass on the dev slice.** Employee edit/exit and contracts are now present. |
| **G2** hiring case file | **Partial.** Extraction, scoring, evidence, replay, scheduling, offers, feedback, override sign-off exist; batch CV intake and offer→employee are open. |
| **G3** payroll | **Closer.** Rate entry/verification, anomaly exceptions, company runs from compensation, sign-off, payslip, and export exist. THR still needs an explicit anomaly exception; mid-month proration is not modeled. |
| **G4** docs/compliance | **Partial.** Consent and rejection gates propagate; erasure removes blobs and records executor; candidate retention purge is built, employee anonymization/archive is review-only. |
| **G4** import | Pass for CLI slices 1–4; no in-app import. |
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

cd apps/desktop/ui
npm run typecheck
npm run build
npm run check:tokens
npm test
npm run test:e2e
npm run a11y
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

## 7. Next, in order

1. Offer→employee conversion and mailto/ICS workflow polish.
2. ~~Packaged installer, real v10 upgrade fixture, and restore drill.~~ Done
   2026-11-25, see §6a.
3. A packaged UI smoke test on a clean Windows profile.
