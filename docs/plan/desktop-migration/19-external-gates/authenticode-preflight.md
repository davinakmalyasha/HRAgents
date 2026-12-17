# Authenticode preflight — certificate procurement + readiness check

**Owner:** publishing-entity owner (buy + hold the certificate).
**Not pilot-blocking:** the free pilot build is unsigned by design
(`../15-pilot.md` §Authenticode, `../14-release-drill.md` §1). This pack is
for paid/wide distribution.

## 1. Run the preflight (names only, never values)

```bash
node tools/external-gates/preflight.mjs
node tools/external-gates/preflight.mjs --strict-secrets   # exit 1 if signing secrets absent
```

`tools/external-gates/preflight.mjs` (Node stdlib only) reports **presence or
absence by NAME** of `WINDOWS_CERTIFICATE_BASE64` /
`WINDOWS_CERTIFICATE_PASSWORD` in the environment — it never prints values
or lengths. It also reports: store `SCHEMA_VERSION` found in
`rust/crates/hragents-store/src/lib.rs` (31 current; it reports what it
finds), i18n
count + catalog hash from `rust/apps/desktop/ui/src/i18n.status.json`,
Tauri handler presence in `rust/apps/desktop/src/lib.rs`, and the signing
branch markers in `.github/workflows/release-desktop.yml`. Exit 0 when all
informational checks pass (missing secrets = WARN); `--strict-secrets`
makes missing secrets exit 1.

Recorded run at pack writing (2026-12-16, secrets absent on this host;
counts superseded 2026-12-17 — 2,761 keys, hash
`19d6746b28552875c311f9cb03f7d6d6446e4707d44f464701566c4de73b0330`,
314 Tauri commands; re-run preflight for current output):

```text
WARN env WINDOWS_CERTIFICATE_BASE64: absent ...
WARN env WINDOWS_CERTIFICATE_PASSWORD: absent ...
PASS schema: SCHEMA_VERSION = 31 ...
PASS i18n: 2757 keys, catalog SHA-256 772f271a7d4496fa73a16b83c4980e9af12f42d743d412efdb0f5fcec0728722 ...
PASS tauri-commands: ... 313 registration entries parsed
PASS release-workflow: signing branch present ...
RESULT PASS (warnings above: 2 signing secret(s) absent; unsigned build path)   # exit 0
# --strict-secrets on the same host: RESULT FAIL ... exit 1
```

## 2. Procurement steps (the runbook, `15-pilot.md` §Authenticode)

1. Procure an **OV or EV** code-signing certificate for the publishing entity
   (DigiCert/GlobalSign/Sectigo OV suffices; EV adds instant SmartScreen
   reputation but costs more and usually ships on a hardware token — prefer
   a cloud/HSM-backed OV **PFX you can export**).
2. Export certificate + private key as one password-protected `.pfx`
   (PKCS#12). Keep file and password offline; neither enters the repo.
3. Store as GitHub repository secrets (on the publish path only):
   `WINDOWS_CERTIFICATE_BASE64` = base64 of the `.pfx` bytes
   (e.g. `base64 -w0 codesign.pfx`), and `WINDOWS_CERTIFICATE_PASSWORD`.
   The workflow maps both by name
   (`.github/workflows/release-desktop.yml`, step "Import Authenticode
   certificate (publish path, when configured)").
4. Dispatch `release-desktop` with `publish: true` on `main`. Confirm log
   line `Authenticode signing enabled in release config` and the
   post-build verification step ("Verify Authenticode signature (when
   configured)", `signtool verify /pa /v` → `Successfully verified`).
   Signing happens **inside** Tauri bundling via `certificateThumbprint`
   (+ `timestampUrl`, `digestAlgorithm: sha256`) so the updater `.sig` is
   generated over the already-signed installer — do not sign post-hoc.
5. Verify the published installer on a clean Windows machine:
   `Get-AuthenticodeSignature .\HRAgents_*-setup.exe` must report
   `Status: Valid` with the expected signer and a timestamp countersignature.
6. Expect SmartScreen reputation to build over downloads (OV): first-run
   "unknown publisher" is expected, not a defect. Calendar expiry —
   renewal = replace the two secrets + re-dispatch; already-timestamped
   releases keep verifying after expiry.

## 3. Acceptance criteria

- [ ] Preflight `--strict-secrets` green in the secret-holding environment
      (names present; values never shown).
- [ ] Release log contains `Authenticode signing enabled in release config`
      and `Authenticode signature verifies: ...HRAgents_<version>_x64-setup.exe`.
- [ ] `Get-AuthenticodeSignature` on a clean machine: `Status: Valid`,
      expected signer, timestamp countersignature present.
- [ ] Certificate expiry calendared; renewal owner named.
