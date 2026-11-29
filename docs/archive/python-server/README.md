# Archive: the Python server product

These documents describe the **Python/FastAPI + Postgres server product**
(HRAgents ≤ 0.15.x). They are kept for the parity oracle and release
archaeology — **not** as instructions for the current edition.

The current edition is the desktop-first, HR-only cockpit
(Tauri 2.12 + Rust + SQLite, free per-user install). Its source of truth is
[`../../plan/desktop-migration/`](../../plan/desktop-migration/README.md); live status is
[`13-implementation-status.md`](../../plan/desktop-migration/13-implementation-status.md).

## What is here

- `architecture/` — pipeline, HITL bounds, Python provider layer, Postgres
  storage, board transitions, server-era benchmarks.
- `paper.md` — the 0.15.x design paper.

## Removed in the 2026-11-17 docs cleanup

Operational server docs were deleted, not archived, because they describe a
deleted runtime (`src/`, `Dockerfile`, Compose, Postgres/Redis/MinIO) and are
actively harmful if followed on desktop:

- `deployment.md`, `api.md`, `api/openapi.json`
- `mcp-server.md`, `mcp-catalog.md`
- `data-governance.md`, `fairness.md`, `regions.md`
- `runbooks/` (provider failure, incident response, upgrade)
- `plan/remaining-work.md`, `plan/polish-backlog.md`, `plan/release-process.md`

The Python master plan body was also retired; see
[`../../plan/master-build-plan.md`](../../plan/master-build-plan.md) for the
desktop pointer. The frozen parity corpus (`parity/`) remains the oracle.
