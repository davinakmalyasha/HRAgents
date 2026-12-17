# HRAgents Desktop — current plan and evidence

**Status:** implemented desktop free edition, in polish · **Snapshot:** 2026-12-17

The product is a desktop-first, single-company HR cockpit built with Tauri 2.13,
Rust 2024, encrypted SQLite (schema v31, 314 commands), and React. The old
Python/FastAPI server was deleted at the Gate 5 cut; only its frozen parity
corpus and archive remain. The production candidate-facing intake is the
repo-root `career-web/` connect kit (its Rust server + React frontend are in the
current milestone); `tools/career-web/` is the legacy Node test harness that
proves the import contract. See the [docs home](../../index.md) for the full
reading path and the single roadmap.

**Read in this order:**

| Document | What it answers |
|---|---|
| [`00-product-scope.md`](00-product-scope.md) | Who the desktop edition is for, what is in and out, the local login model |
| [`06-auth-security.md`](06-auth-security.md) | Current key/session model and the accepted target |
| [`07-ui-ux.md`](07-ui-ux.md) | The surfaces as built |
| [`13-implementation-status.md`](13-implementation-status.md) | The only desktop status source: reachable, tested, missing |
| [`14-release-drill.md`](14-release-drill.md) | Unsigned free-edition install/recovery rehearsal |
| [`15-pilot.md`](15-pilot.md) | Pilot entry/exit criteria and support runbook |
| [`16-restore-drill.md`](16-restore-drill.md) | Backup/restore drill and failure injection |
| [`20-external-gates-programme.md`](20-external-gates-programme.md) | The human halves (accountant, Bahasa review, Authenticode, pilot), one step each |
| [`21-hiring-self-test.md`](21-hiring-self-test.md) | Hands-on hire-flow walkthrough (legacy harness fixture path, labelled; production intake is `career-web/`) |
| [`22-postgres-supabase-migration.md`](22-postgres-supabase-migration.md) | The `career-web/` folder contract and phased P0→P3 desktop→Postgres migration |

The pre-build design drafts (`01`–`05`, `08`–`12`) are archived under
[`../../archive/desktop-plan/`](../../archive/desktop-plan/). They describe an
intended runtime, not the current tree; do not use them as status evidence.

The top-level direction is [`../master-build-plan.md`](../master-build-plan.md).
The security decision for key custody is
[`../../adr/0017-password-bound-key-custody.md`](../../adr/0017-password-bound-key-custody.md).
