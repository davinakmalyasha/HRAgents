# 06 — Authentication and security

**Status:** current build + accepted target · **Scope:** HRAgents Desktop, one company per install

This page separates what the app does **today** from the accepted target in
[ADR 0017](../../adr/0017-password-bound-key-custody.md). The target is being
implemented; do not read it as shipped.

> **Currency note (2026-12-17):** §1's single-role table predates the RBAC
> and multi-operator lanes that later shipped (1–3 local operators, four
> seats). For the current operator/role inventory, `13-implementation-status.md`
> §1–§2 is the status source; this page remains the key-custody/session model
> reference.

Security has three jobs: keep HR data confidential at rest, bind every
consequential action to a named human, and leave tamper-evident evidence.

## 1. Product auth model

| Property | Decision |
|---|---|
| Roles | exactly one: `hr_operator` |
| Accounts | one local operator in the current build; the target supports 1–3 |
| Tenant | none — one company per installation |
| Employee/manager/finance login | none, ever |
| Identity source | local only; no directory, SSO, or email reset |
| Session | local; manual lock, 5-minute reauth freshness, 12-hour absolute cap |

Every operator can do everything; there is no RBAC matrix. Authorization is
“unlocked session + fresh re-auth for consequential acts”. Gates and the audit
chain compensate for the absence of segregation of duties.

## 2. What is built today (password-bound vault)

- First run creates the company and the first operator with an Argon2id PHC
  hash; the password minimum is 12 characters and the wizard asks for
  confirmation.
- A random 32-byte data key (DK) is generated and wrapped by a stable random
  vault key (VK). The operator password derives a KEK with Argon2id and wraps
  VK. `keys.json` holds only salts, nonces, wrapped keys, KDF parameters,
  company metadata, and lockout counters.
- The database is **not opened at launch**. Login unwraps VK then DK, opens
  SQLCipher, and verifies the operator row. The 64-hex recovery key is the DK:
  it opens the database directly and rebuilds `keys.json` if that file is lost.
- Legacy installs are migrated on the first successful password login: the
  existing 32-byte key becomes DK, a new VK is generated, `keys.json` is written
  and verified, then `hragents.key` is removed. A crash before the vault write
  leaves the legacy path intact.
- `lock` audits, drops the service (closing SQLCipher and clearing the in-memory
  keys), and keeps only a session view for the lock screen. `unlock` reopens the
  database and preserves the original 12-hour start time.
- Reads require an active session; a locked or expired session cannot read
  payroll, documents, the directory, search, or the audit log.
- Password change rewraps VK; data-key rotation generates a new DK, rekeys the
  database, re-encrypts documents, and issues a new recovery key.
- Recovery-key entry opens the database, resets the local password, writes a new
  VK/vault, and audits `security.recovered`.
- Failed unlocks are persisted in `keys.json` with 30s/5m/15m/60m backoff and
  survive a restart. Unknown usernames still run Argon2 against a dummy salt.
- Backup sets include `keys.json` and never a plaintext key; automatic backups
  run on setup/unlock when the newest set is older than 24 hours, keep seven,
  and include documents. Restore verifies the archive with the recovery key,
  snapshots the current data, rebases document paths, and writes a receipt.
- `keys.json` is written atomically and locked down with an explicit
  current-user DACL via `protect_path` on every vault save (see
  `13-implementation-status.md` §3). There is still no OS suspend hook, and
  no guaranteed OS-level secure erase of the retired legacy key file — that
  residual is recorded once in the [docs roadmap](../../index.md#roadmap).

**Threat model.** SQLCipher and the vault protect a stolen disk, a copied
database, or a backup without the password or recovery key. They do not defend
a process already running as the same Windows user after unlock; OS login and
full-disk encryption still matter.

## 3. Target details and residual hardening

```
operator password → Argon2id → KEK
  → wrap VK (vault key)
      → wrap DK (data key)
          → SQLCipher key
          → document key = SHA-256(hex DK)
```

- `keys.json` holds per-operator salt/nonce/wrapped VK, the wrapped DK, KDF
  parameters, company metadata, and persisted lockout counters. No plaintext
  secret.
- The recovery key remains the 64-hex **DK**. It opens the database directly
  and can rebuild `keys.json`; it is not stored.
- The DPAPI key file is removed after a verified migration. The database is not
  opened until a password or recovery key unwraps DK.
- Lock drops VK, DK, the document key, and closes SQLCipher. Unlock preserves
  the original session start time; the 12-hour cap cannot be reset by repeated
  unlocks.
- Password change rewraps VK. Data-key rotation generates a new DK, rekeys the
  database, re-encrypts documents, and issues a new recovery key without
  requiring every operator’s password.
- Backups include `keys.json` and never a plaintext key; a backup restored on
  another machine works with the same password.
- Add/disable operator, last-operator protection, and the first-run recovery
  acknowledgment are the remaining operator-management work.

## 4. First run and recovery

**Current build:** company name → operator name → username → password. There is
no password confirmation and no recovery-key step. The recovery key is exported
later from Settings. Demo values (“Nusantara Labs”, “Rina”, “rina”) are
prefilled.

**Target:** company → operator (name, username, password + confirmation +
strength) → recovery key shown once, printed/copied, confirmed → backup folder →
optional import/demo → ready receipt. Losing both the password and the recovery
key is permanent data loss and is stated in the wizard.

**Recovery target:** enter the 64-hex recovery key and username; open the
database; set a new password; create a new VK; rewrite `keys.json`; audit
`security.recovered`. If `keys.json` is lost, the recovery key rebuilds it.
Other operators must re-enroll because their old VK wraps are gone.

## 5. Named-human gate

Every consequential command derives the actor from the session, never from the
request body. The audit row records the operator id/name snapshot, role, action,
subject, canonical payload hash, previous hash, entry hash, timestamp, and
result.

The current build enforces re-auth for payroll sign-off, erasure
approve/execute, candidate rejection overrides, offer approval, message
queueing, recovery-key export, and key rotation. Export/rotation of the
master key and manual backup sets are administrator-lane
(`HrOperator`/`HrAdmin`); payroll seats are maker/checker separated at
the service layer (`require_role`).

- `export_payroll` requires an active mutating session and audits the
  export; `export_audit` is an audited read (the auditor seat may export
  the log it exists to review, leaving an `audit.exported` receipt).
- `reject_candidate` consults the merit-floor policy: above-floor
  rejection requires an approved signed override.
- Unsigned `accept_offer` is retired; acceptance requires
  `sign_and_accept_offer` against the stored letter hash (typed
  attestation, explicitly not a qualified e-signature).
- `seed_demo_rate_tables` is role-gated and saves rows **unverified**:
  demo figures can never satisfy the payroll gate.
- Automatic (scheduler/login) backups run as audited system sets;
  manual backup export is administrator-lane.

## 6. Data protection

- **SQLCipher:** AES-256-CBC + HMAC-SHA512 per page, 4096-byte pages, raw key
  `x'…'`. `secure_delete=ON` and `cipher_memory_security=ON` are set.
- **Documents:** ChaCha20-Poly1305 with a key derived from the database key.
  Read paths verify the `HRD1` magic + SHA-256 and fail closed on
  headerless/mismatched blobs; legacy plaintext documents are encrypted
  during the vault migration (`encrypt_legacy_documents`).
- **Backups:** the `.hrbackup` archive is a plain ZIP whose members are the
  encrypted DB, encrypted documents, the password-bound key vault, and a SHA-256
  manifest. The raw install key is never included; creating a backup requires the
  vault, and bootstrapping a different machine requires the recovery key.
- **Paths:** backups/exports/restore consume single-use paths approved by
  native file dialogs; renderer-supplied paths are refused.
- **Clipboard:** copying the recovery key schedules an automatic clear
  after 60 seconds.
- **Diagnostics:** the CLI bundle is PII-free (versions, counts, audit head,
  integrity).

## 7. Audit

Append-only is enforced by `BEFORE UPDATE/DELETE` triggers on `audit_log`
(migration `0007`); the chain is `SHA-256(prev_hash || canonical_row)` and
verification runs on demand. Consequential domain writes and their audit receipt
commit in one `StoreTx`, so an audit failure rolls the write back rather than
leaving a committed action without a receipt. Erasure overwrites the approver
field with a fresh random executor id and does not remove document blobs. The
backup manifest records the entry count but not the head hash.

The target adds explicit `executed_by`, blob deletion, `secure_delete`, and the
head hash in the manifest.

## 8. Acceptance criteria

- [x] Wrong password fails; failures back off and survive restart.
- [x] Manual lock closes the database; sign-out lands on login.
- [x] Locked or expired reads fail, not just mutations.
- [x] Unlock preserves the 12-hour absolute cap.
- [x] Payroll sign-off, erasure, rejection override, rate verification, and key
      rotation require a fresh reauth.
- [x] Audit chain verifies after restart; direct UPDATE/DELETE on audit rows is
      rejected by trigger.
- [x] The database has no `SQLite format 3` header; a wrong password or recovery
      key fails before opening.
- [x] A backup set restores on another path with the recovery key and the same
      password still opens the vault.
- [x] Erasure records approver and executor separately and removes document
      blobs.
- [x] Password change rewraps the vault; the recovery key is unchanged.
- [x] Multi-operator add/disable UI and last-operator protection.
- [x] Audit write and domain write are one transaction for domain writes
      (`Store::transact`/`StoreTx`; filesystem export receipts follow the
      completed export — `13-implementation-status.md` §2).
- [x] Retention purge execution (candidate purge and employee
      archive+anonymize, gated and audited — `13-implementation-status.md` §2).
- [x] Explicit current-user Windows DACL on `keys.json` (`protect_path` on
      every vault save). OS-level secure erase of the retired legacy key file
      is not guaranteed; that honest residual lives in the
      [docs roadmap](../../index.md#roadmap), not as an open checklist item.
