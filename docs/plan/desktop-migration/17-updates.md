# 17 — Automatic updates

**Status:** implemented · **Channel:** GitHub Releases · **Platform:** Windows x64

The desktop app updates itself from signed GitHub releases. A merge to `main`
runs the full desktop gate; when that gate is green, a second workflow builds a
signed NSIS installer, publishes it as the latest release, and the installed app
picks it up on its next check.

## How it works

| Piece | Choice |
|---|---|
| Updater | `tauri-plugin-updater` 2.14 |
| Endpoint | `https://github.com/davinakmalyasha/HRAgents/releases/latest/download/latest.json` |
| Signature | Tauri/minisign; public key in `tauri.conf.json`, private key only in GitHub Actions secrets |
| Version | `0.1.<github.run_number>` — monotonic, no source version-bump commits |
| Bundle | NSIS, `currentUser`, updater `installMode: passive` |
| Check cadence | On launch (30-minute throttle) and once every six hours while open; downloads a new release once and then stops |
| Install policy | Automatically before sign-in or while locked; never during an unlocked HR session |

### Why this shape

- **A push does not ship until CI is green.** The release workflow is triggered
  by the successful completion of the `desktop` workflow on `main`, not by the
  raw push. A failing test or packaged smoke run means no release.
- **The updater endpoint is static.** GitHub serves `latest.json` from the
  latest published release. There is no always-on update server to operate,
  pay for, or secure.
- **Signing is mandatory.** The plugin refuses an unsigned or wrongly signed
  installer. Losing the private key or its password means future updates cannot
  be signed, so both live in the repository's Actions secrets and a local
  backup under `.secrets/` (git-ignored).
- **No mid-session swap.** An unlocked session may download an update, but the
  install waits for the operator to lock or restart. The sign-in and lock
  screens are safe because the SQLCipher connection is closed.
- **A failed update never destroys local state.** The installer replaces the
  binary and restarts; it never touches the database, documents, backups, or
  the audit anchor. Schema migrations remain transactional, and a pre-upgrade
  backup can be made from Settings before locking.

## Release flow

```
push to main
  → desktop.yml: Rust, SQLCipher, UI, a11y, packaged smoke, encrypted HR journey
  → release-desktop.yml (workflow_run, success only)
      → version = 0.1.<run_number>
      → build embedded UI + signed NSIS
      → publish GitHub release + latest.json + .sig
  → installed app: check → download → verify → install before sign-in
```

Manual dispatch of `release-desktop` builds the signed installer without
publishing unless `publish` is checked and the ref is `main`.

## First install is manual

Builds before this change (including the initial `0.1.0` development package)
have no updater plugin. Install the first updater-enabled release once from the
GitHub release page; every release after that is automatic.

## What the operator sees

- **Settings → Updates** shows the running version, the last check, a manual
  **Check for updates** button, the signing guarantee, and the auto-install
  preference.
- **At the sign-in or lock screen**, a small card shows download progress. With
  auto-install enabled (the default) it installs after eight seconds; **Not now**
  snoozes that version for 24 hours.
- **During an unlocked session**, the card appears but never installs itself.
  **Restart and install** locks the database first.

## Security notes

- The update manifest is fetched over HTTPS; TLS is enforced by the plugin in
  production.
- The manifest and installer are validated against the embedded minisign public
  key before anything runs.
- No company data, database key, or telemetry is sent during check or download.
- Update checks can be disabled by unchecking auto-install; manual checks remain
  available. The app is fully usable offline.

## Verification

- The packaged app's Settings → Updates panel is exercised by the HR acceptance
  walkthrough: it shows the running version, a manual check, the signing
  guarantee, and the auto-install preference. With no release yet, a manual
  check resolves to "up to date" rather than an error.
- The release workflow builds the NSIS installer with the minisign key from
  Actions secrets and uploads the `.exe`, `.sig`, and `latest.json`.
- **Live cross-version drill (2026-11-29/30):**
  - Installed the signed `0.1.2` NSIS build on this host.
  - A green push to `main` published `0.1.3` through `desktop` → `release-desktop`.
    The installed `0.1.2` showed "Downloading v0.1.3"; the manual install
    restarted into `0.1.3` with the same company and payroll data.
  - `0.1.3` → `0.1.4` and `0.1.4` → `0.1.5` were exercised through the real
    GitHub release channel, including signature verification and restart.
  - `0.1.5` → `0.1.6` was left to the **automatic** path: at the sign-in screen
    the app downloaded the release, displayed "Installing v0.1.6", restarted
    itself, and reported `app_info.version = 0.1.6` with the Nusantara Kopi
    Sejahtera data intact.
  - The final chain was push-only: a normal push to `main` published `0.1.8`;
    the installed `0.1.6` checked, downloaded, and auto-installed it on the next
    launch without a click, then reported `app_info.version = 0.1.8` with the
    same company data.
  - **Repeat drill on demand (2026-11-30):** a comment-only Rust push
    (`d1df6ef`) passed the desktop gate and published `0.1.9`. The installed
    `0.1.8` (locked at the sign-in screen) showed "Downloading v0.1.9"
    31%→98%, "v0.1.9 is downloaded and ready to install", then "Installing
    v0.1.9" with automatic restart. After restart: installer reports `0.1.9`,
    `app_info.version = 0.1.9`, login as Rina works, and all 3 employees
    (Ayu, Budi, Citra) are intact.
  - **Drill on the hardened build (2026-11-30):** the audit-fix push
    (`10ea491` + fmt `94eb446`) passed the desktop gate and published
    `0.1.11`. The installed `0.1.9` updated to `0.1.11` on launch with no
    click. After restart: `app_info.version = 0.1.11` (including the new
    `restore_interrupted` field), login works, and the 3-employee company is
    intact — proving the fixed code delivers itself through the channel.
- The release version is stamped into `rust/Cargo.toml` and merged into
  the Tauri config via a generated `release-config.json` (`--config`).
  The workflow then asserts `latest.json` carries the stamped version and
  verifies the updater signature against the pubkey embedded in
  `tauri.conf.json` before publishing.
- The first updater-enabled build still needs one manual install; after that the
  channel is hands-off.
