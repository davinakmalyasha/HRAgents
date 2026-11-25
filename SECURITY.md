# Security Policy

## Reporting a vulnerability

Use GitHub's private advisory flow:
<https://github.com/davinakmalyasha/HRAgents/security/advisories/new>

Do not open a public issue for a vulnerability. Include the affected version or
commit, impact, reproduction steps, and any suggested fix. You can expect an
acknowledgement within 72 hours and a status update within 7 days. Please allow a
fix to be published before public disclosure (we aim for 90 days) — reporters are
credited on request.

## Supported versions

Pre-1.0, only the latest `main` and the latest tagged release receive security
fixes. There are no backports before 1.0.

## Scope

In scope: the Tauri desktop shell, the Rust core/store/IPC crates, the React UI,
the local SQLCipher database, document encryption, import, backup/restore,
recovery, and the audit chain in this repository.

Out of scope: third-party model providers (DeepSeek/OpenCode Go), OS-level
malware or an attacker already running as the same Windows user, and deployments
altered by the operator. The desktop edition has no server, no webhooks, and no
remote account system.

## What matters most here

HRAgents processes personal data and can influence high-impact decisions, so
these areas get extra scrutiny:

- **Prompt injection** — CV text is untrusted input. Bypasses that let document
  content change scoring, gates, or tool behavior are critical.
- **Human-in-the-loop bypass** — any path that rejects, signs off payroll,
  erases, purges, or completes a consequential action without the coded human
  gate is critical.
- **Key custody** — password/key wrapping, recovery, rotation, backup key
  handling, lock/unlock, and key material in memory or logs.
- **Auth and sessions** — lockout, reauth, absolute caps, read paths after lock,
  operator management, and recovery.
- **Audit integrity** — breaking, truncating, or silently rewriting the hash
  chain; audit rows written outside the domain transaction.
- **Data protection** — erasure, retention, consent propagation, document blob
  deletion, and PII leakage in diagnostics or exports.

## Secret handling for contributors

- Never commit real credentials; `.env` stays local and is git-ignored.
- CI scans the full git history with gitleaks, and GitHub push protection is
  enabled.
- If a secret does leak, rotate it immediately and report it via the advisory
  flow so history can be cleaned.
