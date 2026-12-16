# Pilot evidence kit — E1–E6 fillable log

Source of truth: [`../15-pilot.md`](../15-pilot.md) §1 (entry criteria),
§4 (metrics), §5–6 (data/support rules). **No pilot starts until E1–E6 are
all green** (`15-pilot.md` header). Unsigned smoke builds from
`release-desktop.yml` are never pilot builds. Every command below was
verified in-repo at pack writing (2026-12-16); counts are re-derived by
`node tools/external-gates/preflight.mjs`.

## E1 — Installable free build (Windows first)

| Field | Entry |
|---|---|
| Exact action | Download the published release installer (`HRAgents_<version>_x64-setup.exe` + `SHA256SUMS.txt` from the GitHub release); on a clean Windows VM, install per-user (NSIS `currentUser`, no admin — `../14-release-drill.md` §1/§2 checklist); first run offline: company → first operator → password → recovery key (printed once) |
| Expected output | Install exits 0; data lands only under `%LOCALAPPDATA%\com.hragents.desktop`; second launch focuses the running instance; cold start ≤1.5 s (14-drill §2 targets) |
| Evidence to paste | Installer SHA-256 (`sha256sum -c SHA256SUMS.txt` output or `Get-FileHash`), OS build + WebView2 version, §2 checklist ticks |
| Result / initials / date | ☐ PASS ☐ FAIL — ______ |

## E2 — Backup/restore drill evidence

Run [`../16-restore-drill.md`](../16-restore-drill.md) green on the release
build (verify → backup → restore → re-verify, failure injection, rollback
rehearsal, signed-off table in 16 §7). Verified CLI surface
(`rust/crates/hragents-cli/src/main.rs` usage):

```bash
cargo run -p hragents-cli -- demo <db>                                  # seed demo DB (16 §4 P1)
cargo run -p hragents-cli -- verify <db>                                # "ok: N audit entries, head <hash>" + "integrity: ok"
cargo run -p hragents-cli -- backup <db> <out>                          # "backup: <bytes> at <out>"
cargo run -p hragents-cli -- restore <backup> <db> [--force]            # verify-first, refuse-overwrite-newer, snapshot, atomic swap, re-verify
cargo run -p hragents-cli -- backup-set <db> <out.hrbackup> --key <recovery-key>   # full DB+docs+vault set (16 vault-era note)
cargo run -p hragents-cli -- restore-set <archive.hrbackup> <data-dir> --key <recovery-key>
cargo run -p hragents-cli -- restore-snapshot <snapshot.db> <data-dir> --key <recovery-key> [--force]
```

Expected: P1–P5 hashes recorded; S4 restored DB audit head == P5 head;
F1–F4 corrupt copy fails closed, live DB head unchanged; rollback =
reinstall previous build + restore verified backup (no in-place downgrade).
Note: 16 §4 paths use `/tmp/drill/...` — substitute a Windows drill dir.
Evidence to paste: completed 16 §7 sign-off table (both machines) + drill
log hashes. Result: ☐ PASS ☐ FAIL — ______

## E3 — Support channel live

| Field | Entry |
|---|---|
| Exact action | Create the office-hours channel (WhatsApp group **or** email) with a named support contact; post hours + first-response promise (next business day at latest, `15-pilot.md` §6); agree weekly backup-verification cadence (operator runs `verify` weekly, posts the one-line result) |
| Expected output | Channel exists; contact + escalation name named; cadence agreed in writing |
| Evidence to paste | Channel identifier (group name / support address — never credentials), named contact, promise text, cadence agreement |
| Result / initials / date | ☐ PASS ☐ FAIL — ______ |

## E4 — Demo company + first-run wizard with a non-technical user

| Field | Entry |
|---|---|
| Exact action | Non-technical user (the pilot HR operator) performs install → first record on the HR laptop, observed, stopwatch running, **zero terminal use** |
| Expected output | Install → first record **< 5 min**; no terminal opened; no support intervention |
| Evidence to paste | Observer name, measured time, steps completed, any friction points verbatim |
| Result / initials / date | ☐ PASS ☐ FAIL — ______ |

## E5 — Accountant-reviewed payroll packet

| Field | Entry |
|---|---|
| Exact action | Operator exports one statutory review packet from demo data (see [`accountant-pack.md`](accountant-pack.md) §1); named external accountant reviews and signs the attestation template (accountant-pack §3) |
| Expected output | Signed statement with every subject `content_hash`; packet XLSX + JSON retained |
| Evidence to paste | Signed statement scan + packet hash; in-app readiness panel showing reviewer name after recording (accountant-pack §4) |
| Result / initials / date | ☐ PASS ☐ FAIL — ______ |

## E6 — Diagnostic-bundle PII check

Fixture test `diagnostic_bundle_carries_no_pii`
(`rust/crates/hragents-ipc/src/lib.rs` tests) asserts the bundle contains
none of the fixture PII (name, email, account number, operator, company)
and that `schema_version`/`integrity` fields are present. Run it, then run
the real bundle against the pilot-path DB:

```bash
cargo test -p hragents-ipc diagnostic_bundle_carries_no_pii
cargo run -p hragents-cli -- diag <db-path> [--key <key> | --key-file <path>]
# bundle = app version, schema_version, encrypted, integrity,
# audit {entries, head, verified_through_seq, incremental}, table row counts only
```

Expected: test passes; `diag` JSON contains versions/counts/hashes only —
no names, emails, account numbers, company, payloads, or keys. Evidence to
paste: test output line + the `diag` JSON from a **demo** DB (never paste a
real pilot bundle into evidence shared beyond support). Result: ☐ PASS ☐ FAIL — ______

## §4 metrics sheet (copy as CSV, one row per metric)

Targets are `15-pilot.md` §4 (from `12-impact.md` §4). Record the tool/command
used for each "after" value; a target with no recorded evidence counts as missed.

```csv
metric,before_week0,after_week6,target,evidence_tool_or_command,met
Install -> first record,n/a,,< 5 min,stopwatch / observer log,
Install -> first evaluated candidate,n/a,,< 10 min,stopwatch / observer log,
Monthly payroll assembly (50 employees),1-2 days,,< 15 min,payroll run timestamps,
Shortlist per candidate,hours across tabs,,< 10 min,stopwatch,
Policy question answer,minutes of searching,,< 30 s with citation,Ask timing + citation shown,
Decision reconstruction,email archaeology,,< 1 min,stopwatch,
Forgotten follow-ups per hire,several,,0,Today inbox count,
Rejections above merit floor without reason,unknown,,0,audit / sign-off records,
Users needing a terminal,n/a,,0,observation log,
"Where do I click?" tickets,n/a,,0 in pilot,support channel count,
Cold start / idle memory / installer,n/a,,<= 1.5 s / < 150 MB / <= 35 MB,measured on HR laptop,
Backup verification,n/a,,100%,weekly verify outputs,
Audit verify after restart,n/a,,always passes,verify output after restart,
```

## Pointers

- Restore drill executable steps + sign-off table: [`../16-restore-drill.md`](../16-restore-drill.md) §4–§7.
- Clean-machine install checklist: [`../14-release-drill.md`](../14-release-drill.md) §2.
- Diag PII fixture: `diagnostic_bundle_carries_no_pii` in
  `rust/crates/hragents-ipc/src/lib.rs`; bundle shape in
  `AppService::diagnostic_bundle` (same file) and CLI `diag` in
  `rust/crates/hragents-cli/src/main.rs`.
- Exit go/no-go template: `15-pilot.md` §7. Pilot data exit choice: §5.
