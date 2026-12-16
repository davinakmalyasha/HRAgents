# HRAgents Desktop

The HR department of one, in a box. One HR operator runs hiring, onboarding,
people records, leave, payroll preparation, growth, offboarding, attendance, and
compliance from a single local application — no server, no account, no telemetry.

[Quickstart](quickstart.md){ .md-button .md-button--primary }
[Implementation status](plan/desktop-migration/13-implementation-status.md){ .md-button }
[Decisions](adr/README.md){ .md-button }

## What it actually does

- **Evaluates candidates with a deterministic scorer.** When configured, a model
  selects verbatim evidence; pure Rust code validates the quotes and scores the
  evidence. The same input scores the same, every time. An offline keyword
  extractor is the default; DeepSeek V4.1 Flash through OpenCode Go is the only
  configured live model.
- **Bounds automation in code.** The policy never auto-rejects. A rejection
  needs a named operator, a fresh password, and a reason. The rubric’s merit
  floor is the sign-off boundary.
- **Keeps one company on one machine.** A desktop install is a single-company
  SQLite database, encrypted with SQLCipher under a per-install key. Employees
  sign in only to the embedded LAN attendance portal (per-employee PIN, HTTPS,
  while the app is open); there are no manager or candidate logins in this
  edition.
- **Keeps a real record.** Every consequential action is an entry in a SHA-256
  hash-chained audit log, verifiable after every restart.
- **Prepares payroll, never pays it.** Monthly, THR, and final runs with BPJS,
  PPh 21, and overtime are parity-tested against the frozen Python oracle. Rate
  tables are operator-maintained and verified — never hardcoded. Payment stays
  in the company’s existing payroll process.

## The free edition, plainly

- Per-user Windows installer, no admin required.
- Unsigned build, no signing certificate, no hosted update server, no
  phone-home. Signed updates arrive through GitHub Releases, verify before
  installation, and install before sign-in or while locked — never mid-session.
  Your encrypted database stays local.
- Encrypted `.hrbackup` sets (database + documents + wrapped key vault +
  SHA-256 manifest). Automatic backups run on setup/unlock when the newest set
  is older than 24 hours and keep seven; restore is available from the
  lock/recovery screen.
- A printed recovery key unlocks the installation when the OS key wrapper is
  lost. Support never asks for the password or the key; the `diag` bundle is
  versions, counts, and hashes only.

## What is not finished

The [implementation status](plan/desktop-migration/13-implementation-status.md)
is the honest list. It currently records, among others:

- domain writes and audit receipts are transactional; filesystem exports and post-commit blob deletion are acknowledged separately;
- batch CV intake, consent, scoring, encrypted offer-letter PDF, and typed acceptance attestation are built; qualified third-party e-sign is not;
- retention purges candidates and supports passphrase-protected employee archive+anonymize with residual-PII disclosure;
- the rate-table editor is now a per-field table with bracket/overlap validation;
- PPh 21 supports keyed TER, annual 1721-A1 review, and hash-bound accountant
  review gates with XLSX + JSON packets; the external accountant attestation
  for the demo/operator tables is still pending;
- the static UI is fully translated into Bahasa Indonesia, with centralized
  status labels, mapped error summaries, structured reminders/briefings, and
  CSV/hash review tooling; unknown server text and record data stay as entered,
  and a native-speaker review is pending;
- CSV employee/attendance import, leave calendar, deadline notifications,
  two-slot audit anchoring (sidecar + Windows Credential Manager), and
  logs/diagnostics are built; the clean `windows-latest` CI job passes the
  encrypted HR journey and packaged launch/log smoke. Full WebView2 CDP E2E
  passes on this host, including against the installed signed release; a
  second interactive clean VM was explicitly waived 2026-11-30.

Do not read the design documents under `plan/desktop-migration/` as shipped
features. `13` is the only status source.

## Where to go next

- [Quickstart](quickstart.md) — install, first run, recovery key, first backup.
- [Product scope](plan/desktop-migration/00-product-scope.md) — who it serves
  and what it deliberately does not do.
- [Implementation status](plan/desktop-migration/13-implementation-status.md) —
  what is built, what the gates prove, what is still open.
- [Pilot plan](plan/desktop-migration/15-pilot.md) — the pilot with entry
  criteria and the go/no-go template.
- [Restore drill](plan/desktop-migration/16-restore-drill.md) — verify, backup,
  restore, re-verify, including failure injection.
- [Automatic updates](plan/desktop-migration/17-updates.md) — signed releases,
  the push-to-main pipeline, and what the operator sees.
