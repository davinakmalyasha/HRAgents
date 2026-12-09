# 14 — Release drill (Gate 6 preparation)

**Status:** draft · **Gate:** 6 candidate · **Date:** 2026-11-02

Gate 6 (per `09-sequence.md`) is the installable free-edition release candidate.
This document is the rehearsal script: clean-machine install, backup/restore
drill, rollback rehearsal, and the honest signing status. The free-edition pass
is recorded in `13-implementation-status.md`; this checklist is what a clean
machine still has to prove.

## 1. Signing status — free edition: none, by design

This edition is deliberately free and self-contained. There is **no code-signing
certificate, no paid developer account, and no hosted update server**, and none is
required to build, install, or run the app.

| Item | Status |
|---|---|
| Windows Authenticode / Azure Trusted Signing | **Not used.** Installer is unsigned; the first run shows "unknown publisher" once and the user chooses *Run anyway*. |
| Apple Developer ID / notarization | **Not used.** macOS build is unsigned for local/team use. |
| Updater minisign keypair / hosted `latest.json` | **Used for the signed auto-update channel.** `tauri-plugin-updater` reads `latest.json` from the latest GitHub release; the private key lives only in Actions secrets. See [`17-updates.md`](17-updates.md). |
| Installer elevation | **None.** NSIS `installMode` is `currentUser`, so no admin password is needed. |

What this costs the product: no one-click trusted install for strangers. The
installer is still unsigned, but update *payloads* are minisign-verified by the
updater. For one HR team on its own laptop — the edition's whole use case — the
unsigned first install is acceptable; every later upgrade arrives automatically
and is verified before it runs. If the product is ever distributed widely,
Authenticode signing becomes a paid distribution decision, not a technical
blocker.

## 1b. Earlier paid-distribution notes (not part of this free edition)

The following were drafted for a future paid-distribution track and are **not
required** for this build: Authenticode enrollment, Apple notarization, and a
staged update rollout. The minisign keypair and `latest.json` are now real parts
of the free channel. The notes below are kept only as a reference for a future
paid-distribution decision.

## 2. Clean-VM install checklist

Run on a fresh VM snapshot per OS (Windows 11 / 10 22H2, macOS 13+, Ubuntu
22.04+). Record OS build, WebView2/WebKit version, installer SHA-256.

- [ ] Installer size ≤35 MB (target 22–30 MB); no full WebView2 runtime payload.
- [ ] Windows: WebView2 `embedBootstrapper` path — offline VM shows guidance, online VM downloads Evergreen.
- [ ] First run works offline: company → first operator → password → recovery key displayed once; providers are optional and configured later in Settings. There is no demo-data step yet.
- [ ] Data lands in the OS root only (`%LOCALAPPDATA%\com.hragents.desktop`, `~/Library/Application Support/com.hragents.desktop`, `~/.local/share/hragents`).
- [ ] Second launch focuses the running instance and exits 0 (single-instance; no second DB writer).
- [ ] Cold start ≤1.5 s, first paint ≤500 ms on 4-core/8 GB SSD reference.
- [ ] Uninstall keeps data by default and prints the path; destructive mode needs checkbox + typed confirmation + recovery key.
- [x] Host WebView2 CDP journey passes against the clean-Windows-built MSVC release and the installed signed release: setup → recovery key → Today → Hire → statutory review gate → packet export → table verify → named review → Bahasa switch → lock/unlock, with no dev server.
- [x] `packaged-smoke` job added to `.github/workflows/desktop.yml`: clean `windows-latest`, encrypted HR journey, embedded release build, packaged launch/log check, failure artifacts, and a fresh data directory.
- [x] First clean-runner result is green: [run 46250847982](https://github.com/davinakmalyasha/HRAgents/actions/runs/46250847982) at `67f145a`.
- [-] Full packaged WebView2 CDP E2E on an interactive clean VM — waived 2026-11-30. No VM is available; for single-company use the hosted-runner smoke plus the host installed-release journey are accepted. The hosted runner cannot expose CDP from its non-interactive session.

### 2a. Recorded packaged drill — 2026-11-25 (host, not a clean VM)

Run against the NSIS installer on this Windows host; the existing
`%LOCALAPPDATA%\com.hragents.desktop` was backed up first and restored after the
drill. The installed copy was removed afterwards.

| Item | Recorded |
|---|---|
| Installer | `HRAgents_0.1.0_x64-setup.exe`, 8,200,479 bytes (7.82 MiB) |
| Installer SHA-256 | `E301C3252E51554AE79E018C75FFEBA78C24AD121B4B001611226F60BFEAD23C` |
| Install | silent NSIS `/S` to `D:\hragents-drill-install`, exit 0 |
| Starting data | real v10 fixture: `user_version 10`, 10 `schema_migrations`, 1 employee (Ayu Lestari), 1 public holiday, 1 leave balance, 1 compensation |
| Login after upgrade | `rina` signed in; schema upgraded to 12; employee roster retained |
| Backup set | `D:\hragents-drill\backup.hrbackup`, 746 KiB, SHA-256 `32DAB0BAD8E2512FBE512F7DAA82E9D21292B65A3725F7144148B09819CA1F0F`; members `manifest.json`, `hragents.db`, `hragents.keys.json`; `key_included=false`, `keys_included=true` |
| Lock/unlock | manual `Ctrl+Shift+L`, password unlock |
| Restore | recovery-screen restore from the backup set, manifest hash check, pre-restore snapshot written, Reload, re-login as `rina` |
| Post-drill vault | `schema=12 employees=1 holidays=1 compensations=1 leave_balances=1 audit=6 integrity=ok` via `inspect_vault` |
| Uninstall | silent uninstall, exit 0, install directory removed; data directory left in place |
| Evidence | `D:\hragents-drill\results\01-after-v10-login.png` … `07-after-restore-login.png`, `result.txt` (`DRILL_OK`) |

This is host evidence for the upgrade/backup/restore path, not the clean-VM
checklist above; OS-image items, second-instance focus, and elevation checks
remain open.

## 3. Backup / restore drill

- [ ] Trigger each backup path: first run, before update/restore/rekey/erasure, manual `.hrbackup` export. Automatic backup is implemented (24h cadence, keep newest 7, prune after success; last outcome shown in Settings → Backup).
- [ ] Verify at creation: `rusqlite::backup` copy integrity; sealed `.hrbackup` manifest (schema, counts, audit head, SHA-256).
- [ ] Restore rehearsal (never merges): verify signature/hash/schema → password (+ recovery key if foreign) → snapshot current DB → restore to temp → verify audit → atomic swap → restart.
- [ ] Confirm accounts and audit history survive restore; audit verifies after restart.

## 4. Rollback rehearsal

Tauri cannot downgrade in place (§05). Rehearse the supported path:

1. Install build N−1, create data, back up.
2. Install build N (migration runs: backup first → migrate in one transaction → `quick_check` → audit verify).
3. Simulate a failed migration; confirm login is blocked with the pre-migration snapshot path (snapshots kept beside the DB, newest 5). There is no installer cache and no one-click snapshot restore UI yet — recovery is manual file surgery or a backup-set restore, which is exactly why this rehearsal matters.
4. Manual “Roll back”: reinstall N−1, restore the pre-update backup set, re-verify audit.
5. Confirm a newer-schema DB refuses to open on the older binary (no silent downgrade).

## 5. What blocks Gate 6

- [x] **Signing is not a blocker for the free edition.** No certificate, paid
  account, hosted update server, or telemetry is required. The future paid track
  is documented in §1b and is not part of this gate.
- [x] **Encryption at rest.** SQLCipher is enabled in the desktop build with a
  per-install key; Windows wraps it with DPAPI. A legacy plaintext database is
  converted in place, documents use ChaCha20-Poly1305, and database backups use
  SQLCipher export. A wrong key fails closed.
- [x] **Key recovery drill.** Settings exports the key after re-authentication
  (audited). On another machine:

  1. Recover the complete set: `hragents-cli restore-set <archive> <data-dir> --key <recovery-key>`
  2. Launch the app. With no usable key file it opens the **Recover this
     installation** screen.
  3. Enter the 64-hex key, operator username, and password. The app verifies the
     database and login, rewraps the key for that OS user, and writes
     `security.recovered` to the audit chain.
  4. `hragents-cli rewrap` remains the headless/fallback path.

  Losing the key means losing the data; the UI says so.
- [x] **Full key-rotation drill.** Rotate from Settings with a password and the
  confirmation checkbox. The old recovery key must stop opening the database, the
  new key must open it, documents must still read, and no `hragents.rotate`
  journal or `hragents.db.pre-rotate` file may remain. Repeat after killing the
  process mid-rotation: the next launch must resume and audit the recovery.
- [x] **Full backup set.** Settings/CLI produce a `.hrbackup` ZIP with the
  encrypted database, encrypted documents, the password-bound key vault, and a
  SHA-256 manifest. The raw install key is never included; a backup requires the
  vault and a recovery key. `restore-set` verifies every hash and the audit count
  before swapping.
- [ ] Run this drill green on a clean Windows 11 machine (install, first run,
  second-instance focus, backup/restore, uninstall-keeps-data).
- [x] Confirm diagnostic bundles contain no PII/secrets: `hragents-cli diag`
  output is versions, counts, and hashes only, covered by the
  `diagnostic_bundle_carries_no_pii` fixture test.
- [ ] Legal/licensing review (Phase 5 exit dependency per `09-sequence.md`).
