# HRAgents Desktop — current plan and evidence

**Status:** implemented desktop free edition, in polish · **Snapshot:** 2026-11-23

The product is a desktop-first, single-company HR cockpit built with Tauri 2.12,
Rust 2024, encrypted SQLite, and React. The old Python/FastAPI server was deleted
at the Gate 5 cut; only its frozen parity corpus and archive remain.

**Read in this order:**

| Document | What it answers |
|---|---|
| [`00-product-scope.md`](00-product-scope.md) | Who it is for, what is in and out, the local login model |
| [`06-auth-security.md`](06-auth-security.md) | Current key/session model and the accepted target |
| [`07-ui-ux.md`](07-ui-ux.md) | The eight surfaces as built |
| [`13-implementation-status.md`](13-implementation-status.md) | The only status source: reachable, tested, missing |
| [`14-release-drill.md`](14-release-drill.md) | Unsigned free-edition install/recovery rehearsal |
| [`15-pilot.md`](15-pilot.md) | Pilot entry/exit criteria and support runbook |
| [`16-restore-drill.md`](16-restore-drill.md) | Backup/restore drill and failure injection |

The pre-build design drafts (`01`–`05`, `08`–`12`) are archived under
[`../../archive/desktop-plan/`](../../archive/desktop-plan/). They describe an
intended runtime, not the current tree; do not use them as status evidence.

The top-level direction is [`../master-build-plan.md`](../master-build-plan.md).
The security decision for key custody is
[`../../adr/0017-password-bound-key-custody.md`](../../adr/0017-password-bound-key-custody.md).
