# Quickstart

Fifteen minutes, one Windows laptop, no cloud keys, no admin rights.

## 1. Install

Run the per-user installer (`HRAgents_0.1.0_x64-setup.exe`). It installs for
the current Windows user only — no administrator prompt, no system-wide
changes. Data survives uninstall; the installer never touches it.

## 2. First run

The first-run wizard asks for:

1. The company name.
2. The HR operator’s name and username.
3. A password (at least 12 characters, typed twice).

There is no email reset and no server account. The password unwraps the
encrypted database; the recovery key is the break-glass secret.

## 3. File the recovery key

The setup wizard shows the 64-hex recovery key once, with copy and download
actions. File it where the company keeps important documents. If the password
or key vault is lost, the pre-login recovery screen re-opens the installation
with this key — and nothing else will. Settings can reveal it again with the
password. Support never asks for it.

## 4. Backups

The app writes a full `.hrbackup` on setup and at the first unlock each day,
keeping seven. Signed updates arrive through GitHub Releases: the app checks on
launch and every six hours, downloads in the background, and installs at the
sign-in or lock screen. It never updates during an open HR session. The first
updater-enabled build must be installed manually once. The archive contains the encrypted database, encrypted documents,
the wrapped key vault, and a SHA-256 manifest. Create a manual set from
**Settings → backup** and store it off the machine; a backup set is verified
against its manifest at creation. To verify a database file — the live
`hragents.db`, or a DB-only backup made with the CLI `backup` command (the
`verify` subcommand does not open a `.hrbackup` set) — run:

```bash
cd rust
cargo run -p hragents-cli --features sqlcipher -- verify <db-path> --key <recovery-key>
```

A green integrity result plus a passing audit chain is the definition of “it
works”. Restore is available from the lock/recovery screen (it verifies the archive,
snapshots the current files, and rebases document paths). The CLI path is:

```bash
cargo run -p hragents-cli --features sqlcipher -- restore <backup-path> <db-path> --key <recovery-key>
cargo run -p hragents-cli --features sqlcipher -- restore-set <archive.hrbackup> <data-dir> --key <recovery-key>
```

See the [implementation status](plan/desktop-migration/13-implementation-status.md)
for the current limits.

## 5. Bring existing data (optional)

If you have an `hragents-export/1` JSON file produced by the legacy bridge
before the Gate 5 cut, dry-run first, then commit on the HR laptop:

```bash
cd rust
HRAGENTS_DB=<data-dir>/hragents.db cargo run -p hragents-cli -- import hragents-export.json
HRAGENTS_DB=<data-dir>/hragents.db cargo run -p hragents-cli -- import hragents-export.json --commit
```

Org units, employees, leave, approved payroll runs, and audit history import
slice by slice; each slice is idempotent, and a re-run is a no-op. Tables outside
those slices are reported with their row counts, never silently dropped. No new
legacy export files can be produced after the cut, but files generated earlier
still import.

Encrypted databases need the SQLCipher feature for CLI commands:

```bash
cargo run -p hragents-cli --features sqlcipher -- verify <db> --key-file <key>
```

## 6. Live provider key (optional)

Extraction works offline out of the box. To use a live provider (for example
DeepSeek V4.1 Flash through OpenCode Go), paste the key in
**Settings → Provider** in the desktop app. The pasted key is sealed on this
PC (DPAPI-sealed on Windows) and never shown again — do not put it in a shell
environment variable or a `.env` file; the desktop app does not read either
for provider configuration.

Get the key from the provider console (for OpenCode Go, the Go page); enable
the Global region for DeepSeek models.

## 7. Agent helpers

Every screen has a helper that reads and explains — never decides:

- **Today** opens with a morning briefing: approvals, queued messages,
  payroll awaiting sign-off, expiring documents.
- **Reports** ranks applicants per job with scores and flags.
- **Pay** shows a plain-words readiness checklist per run.
- **People** shows attendance findings and document attention items.
- **Ask** answers policy questions with citations, offline by default.

Draft, preview, then **you** check with your password and send, approve, or
lock. Nothing sends, approves, or pays on its own.

## Next

- [Product scope](plan/desktop-migration/00-product-scope.md) — who it serves
  and what it deliberately does not do.
- [Implementation status](plan/desktop-migration/13-implementation-status.md) —
  the honest build inventory.
- [Pilot plan](plan/desktop-migration/15-pilot.md) — entry criteria and the
  pilot schedule.
- [Restore drill](plan/desktop-migration/16-restore-drill.md) — the rehearsal
  that makes backups trustworthy.
