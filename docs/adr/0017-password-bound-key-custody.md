# ADR 0017 — Password-bound vault key with a recoverable data key

**Status:** implemented (1–3 operators, recovery, rotation) · **Date:** 2026-11-23 · **Updated:** 2026-11-24 · **Supersedes:** ADR 0012 for key custody

## Context

ADR 0012 described an Argon2id KEK/MK hierarchy, `keys.json`, BIP39 recovery,
OS keychain storage and zeroization. The shipped desktop build did none of
that: it generated a random 32-byte SQLCipher key, wrapped it with Windows
DPAPI, and opened the database before login. The operator password only gated
IPC. A copied key file plus database decrypted without the password, and a
backup restored on another machine could not use its bundled key.

The product needs the password to protect the data, while keeping the existing
64-hex recovery key usable and avoiding a mandatory database re-encryption for
every existing install.

## Decision

Use two random keys, both 32 bytes:

```
operator password
  └─ Argon2id (m=64 MiB, t=3, p=1) ──> KEK
        └─ ChaCha20-Poly1305 wrap ──> VK (vault key)
              └─ ChaCha20-Poly1305 wrap ──> DK (data key)
                    ├─ SQLCipher key (hex DK)
                    └─ document key = SHA-256(hex DK)   [unchanged]
```

- **VK** is stable for the installation. Each operator’s password wraps VK.
- **DK** is the SQLCipher key. It is wrapped by VK, so a data-key rotation does
  not require every operator to re-enter a password.
- **Recovery key = DK in 64 hexadecimal characters.** It remains a
  break-glass key that opens the database directly, exactly like the current
  key. It also rebuilds `keys.json` if that file is lost.
- `keys.json` beside the database stores the format, KDF parameters, company
  metadata, per-operator salt/nonce/wrapped VK, the wrapped DK, and persisted
  lockout counters. It contains no plaintext secret.
- The DPAPI `hragents.key` is removed after a verified migration. There is no
  automatic unlock at launch; `keys.json` cannot be opened without a password
  or the recovery key.
- A lock drops DK, VK, the derived document key, and closes the SQLCipher
  connection. Unlock re-authenticates and reopens.
- A backup set includes `keys.json` but never a plaintext key. A backup restored
  on another machine works with the same password.
- `secure_delete` and `cipher_memory_security` are enabled; key material is
  zeroized on lock/logout/quit.
- Windows protection is an explicit current-user DACL; Unix uses mode 0600.

## Migration

1. Open the legacy database with `hragents.key` as today.
2. On a successful password login, treat the existing 32-byte key as **DK**.
3. Generate **VK**, wrap it with the password KEK, and wrap DK with VK.
4. Write `keys.json` atomically, verify it by unwrapping with the entered
   password, then remove `hragents.key`.
5. Keep the same recovery key (the existing 64-hex DK), so filed paper keys
   continue to work.

A crash before step 4 leaves the legacy path intact. A crash after step 4 but
before key removal leaves both files; the next launch prefers `keys.json` and
removes the legacy file only after a successful unlock.

## Recovery and operators

- Forgot password, `keys.json` present: enter the 64-hex recovery key and
  username, open the database, set a new password, create a new VK, rewrite
  `keys.json`.
- `keys.json` lost: the recovery key opens the database; the app rebuilds a new
  VK and operator wrap. Other operators must re-enroll because their old VK
  wraps are gone.
- Add operator: reauth, derive KEK, wrap VK, insert the operator row, audit.
- Disable operator: reauth, remove the wrap, mark inactive, audit; the last
  active operator cannot be disabled.
- Change password: rewrap VK for that operator and update the DB Argon2 hash.
- Rotate data key: new DK, rekey SQLCipher, re-encrypt documents, wrap new DK
  under VK, show the new recovery key. Operator passwords and VK stay valid.

## Consequences

Easier: a stolen key file no longer decrypts the database; a backup is portable
with its password; locks are real; multi-operator wraps and data-key rotation
are possible without a re-encryption ceremony for every password change.

Harder: launch requires a password or recovery key; background jobs cannot run
while locked; losing both the password and recovery key is permanent data loss;
migration must be crash-safe and tested against legacy backups.

Out of scope for this ADR: BIP39 word encoding (the 64-hex key is kept for
compatibility and language neutrality), OS keychain “stay signed in”, hardware
tokens, and HSM/KMS.

## Guards

- Opening the database requires unwrapping VK and DK; wrong password fails
  before SQLCipher opens.
- A removed key file plus a copied database is unreadable without the password
  or recovery key.
- `keys.json` corruption fails closed with a recovery path.
- A backup created on machine A restores and logs in on machine B.
- Lock closes the database and every read command fails.
- Legacy migration is exercised for crash points before and after the
  `keys.json` write.
