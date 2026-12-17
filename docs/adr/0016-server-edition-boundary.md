# ADR 0016 — The desktop edition does not grow a server; a future Axum/Postgres edition reuses the core

**Status:** accepted · **Date:** 2026-11-01

> **Amendment (2026-12-17):** the separate edition this ADR anticipated now
> exists as the repo-root one-folder `career-web/` connect kit — a Rust axum
> server reusing `hragents-core`/`hragents-agents` with PostgreSQL/Supabase
> migrations (verified on real PostgreSQL 18), company config, and a
> React/Vite frontend in the current milestone. Sequencing and the phased
> desktop→Postgres trait plan are in
> [`22-postgres-supabase-migration.md`](../plan/desktop-migration/22-postgres-supabase-migration.md),
> which amends this ADR without repealing it: the desktop edition still adds
> no server, public API, or candidate/manager login, and `axum` still never
> enters the default desktop build. `tools/career-web/` (Node) is the legacy
> test harness for the import contract, not this edition.

## Context

Real customer needs will push toward employee self-service, manager logins, inbound
WhatsApp/email webhooks, a candidate portal, multi-company operation and SSO. Each is cheap to
describe and expensive to carry: a public endpoint needs always-on hosting, identity for many
users, tenancy and a different security model. The desktop app has no public URL, one writer and
one company. `11-risks.md` §4 lists the triggers that justify a separate edition rather than
stretching this one.


> **Amendment (2026-12-16, §6z):** the desktop edition now embeds a LAN-only
> employee attendance portal (HTTPS, per-employee PIN, served only while the
> app is open and unlocked; no public URL, no candidate/manager login, no
> webhooks). This is a deliberate, bounded exception for office-LAN
> self-service punches/complaints; the no-public-API / no-SSO / no-multi-company
> scope rule above otherwise stands, and a future server edition remains the
> place for always-on, multi-user operation.

## Decision

- The desktop edition adds no multi-user webhooks, no portals, no public API, no SSO, no
  multi-company operation and no horizontal scaling. This is a scope rule, not a backlog item.
- The reusable asset is `hragents-core` (pure, no I/O, no Tauri) plus the `hragents-app` use
  cases. A server edition is an Axum adapter in `hragents-api` behind `--features server`, with
  Postgres and multi-user authentication.
- `axum` never enters the default build: CI asserts `cargo tree --no-default-features` contains
  no `axum`, and the packaged bundle contains no listener.
- ADR 0006 (`tenant_id` with forced RLS) remains the tenancy decision for that edition; the
  desktop schema (ADR 0010) deliberately does not carry it.

## Consequences

Easier: the desktop keeps one writer, a small attack surface and the ≤35 MB installer; the core
stays portable because it has no infrastructure dependency, so both editions can share it.

Harder: saying no to a paying customer whose need is legitimate; the server edition needs its
own auth, tenancy, migration lineage and operations story; core APIs must stay
transport-agnostic, which forbids Tauri or SQLite types leaking into `hragents-core` and
`hragents-app`.

Out of scope for desktop: inbound webhooks, a public API, candidate or employee portals, SSO,
multi-tenant isolation, high availability, server-side retention administration.

Guards: the `cargo tree --no-default-features` axum check; `hragents-parity::boundaries`
asserting crate edges; the G0 test that no port is listening; and the installer size gate, which
bounds what can be linked in unnoticed.
