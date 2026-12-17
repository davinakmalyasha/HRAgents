# HRAgents — the audit-grade HR cockpit for the department of one

> One HR generalist, ten jobs, no time. HRAgents gives them a virtual team:
> agents read, extract, calculate, and draft — while a named human keeps every
> decision that matters and every outcome lands on a hash-chained record.

**Free and open source (Apache-2.0).** Self-host it, inspect it, modify it.

[![CI](https://github.com/davinakmalyasha/HRAgents/actions/workflows/ci.yml/badge.svg)](https://github.com/davinakmalyasha/HRAgents/actions/workflows/ci.yml)
[![Docs](https://github.com/davinakmalyasha/HRAgents/actions/workflows/docs.yml/badge.svg)](https://davinakmalyasha.github.io/HRAgents/)
[![CodeQL](https://github.com/davinakmalyasha/HRAgents/actions/workflows/codeql.yml/badge.svg)](https://github.com/davinakmalyasha/HRAgents/actions/workflows/codeql.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

**Status (2026-12-17):** desktop edition at schema **v31** with **314 Tauri
commands** (parity-guarded: registered = invoked = mocked) and **2,761**
i18n keys (CI workflows above) — a local, single-company HR cockpit built with Tauri 2.13, Rust 2024,
encrypted SQLite, and React, with an embedded HTTPS employee portal on the office
LAN while the app is open and no telemetry. The one-folder production
`career-web/` connect kit at the repo root is the current milestone: its
PostgreSQL/Supabase migrations and company-configuration templates are in place
and were verified applied on a real PostgreSQL 18; its Rust axum server and
React frontend are in the current milestone and are not claimed finished until
the final gate confirms them. The earlier Python/FastAPI product was deleted at
the Gate 5 cut; its frozen parity corpus is `parity/`.

The honest, current desktop inventory is
[`13-implementation-status.md`](docs/plan/desktop-migration/13-implementation-status.md).
It is deliberately stricter than this page: a feature is “done” there only when
the UI reaches it and the tests prove it. Genuine future work lives in exactly
one roadmap — the [docs roadmap](docs/index.md#roadmap), which links the phased
desktop→Postgres plan in
[`22-postgres-supabase-migration.md`](docs/plan/desktop-migration/22-postgres-supabase-migration.md)
and the external-gates packs; this page keeps no separate task list.

## The concept in one paragraph

Agents extract and communicate; **deterministic code decides**; a **named human
gates** every consequential outcome. A language model may transcribe a CV or
select verbatim evidence, but pure Rust code scores it, policy code bounds what
may happen next (no auto-rejection, merit-floor sign-off, maker–checker), and
payroll is prepare → verify → export only — never payment execution. Every
consequential action is written to a SHA-256 hash-chained audit log that can be
re-verified after restart.

## The three deliverables

| Deliverable | Path | What it is | Status |
|---|---|---|---|
| **Desktop app** | `rust/apps/desktop/` | Tauri 2.13 shell + Rust backend + React UI; one company per install, encrypted SQLite/SQLCipher (schema v31), 314 commands, embedded LAN employee attendance portal while the app is open | Shipped edition; inventory in [`13-implementation-status.md`](docs/plan/desktop-migration/13-implementation-status.md) |
| **Career-web connect kit** | `career-web/` | The folder a company connects for candidate-facing hiring: PostgreSQL/Supabase migrations, company config templates (`.env`/`config.toml`, gitignored), seed jobs; Rust axum server reusing `hragents-core`/`hragents-agents` and a React/Vite/TypeScript PWA frontend in the current milestone | Migrations + connect-kit README done and verified on real PostgreSQL 18; server + frontend in the current milestone — see [`career-web/README.md`](career-web/README.md) and the [roadmap](docs/index.md#roadmap) |
| **Legacy test harness** | `tools/career-web/` | Zero-dependency Node harness (`eval.mjs` fixture + live-export generator) used to prove the desktop import contract end-to-end, including its candidate accounts/dashboard flow for local testing | Test fixture, **not** the production career web and not a product server |

Modular seams designed for `career-web/`: `CareerStore` Json | Postgres,
`AuthProvider` Local | Supabase, and `CvStorage` Fs | Pg | Supabase.
The desktop→Postgres migration after P0 is phased **P0→P3** in
[`22-postgres-supabase-migration.md`](docs/plan/desktop-migration/22-postgres-supabase-migration.md);
the desktop SQLite default does not change in P0.

## Tech stack

| Layer | Technology |
|---|---|
| Desktop shell | Tauri 2.13 (Rust 2024) |
| Rust workspace | `hragents-core` (pure domain), `hragents-store` (SQLite/SQLCipher store), `hragents-ipc` (services/portal), `hragents-agents` (extractors/providers), `hragents-cli` |
| Desktop UI | React 19 + Vite + TypeScript |
| Career-web server (current milestone) | Rust axum + sqlx, reusing `hragents-core`/`hragents-agents` |
| Career-web frontend (current milestone) | React + Vite + TypeScript, PWA shell |
| Career-web database | PostgreSQL / Supabase (migrations under `career-web/migrations/`) |
| Test harness only | Node (zero-dependency) under `tools/career-web/` — no product code depends on it |
| Docs | MkDocs Material (`mkdocs build --strict`) |

---

## Quickstart

### Desktop app (end users)

One Windows laptop, no cloud key, no admin rights. Full guide:
[docs/quickstart.md](docs/quickstart.md).

1. Run the per-user installer (`HRAgents_<version>_x64-setup.exe` from the latest release).
2. First run: company name, HR operator, password + confirmation.
3. File the 64-hex recovery key shown once at setup. Losing both the password
   and this key means the database cannot be opened; Settings can reveal it
   again with the password.
4. The app writes a full backup set on setup and at the first unlock each day,
   keeping seven. Create a manual set from **Settings → backup** and store it
   off the machine. Restore is available from the lock/recovery screen.

Extraction works offline. For the optional live model (for example DeepSeek
V4.1 Flash through the OpenCode Go gateway), paste the key in
**Settings → Provider**: the desktop app seals it on this PC (DPAPI-sealed on
Windows) and never shows it again. Do not use a shell environment variable or
a `.env` file for the desktop provider key — the app does not read either for
provider configuration. The offline keyword extractor is the default and the
CI path.

### Career-web connect kit (companies)

Start at [`career-web/README.md`](career-web/README.md): copy the config
template, choose JSON dev / local PostgreSQL / Supabase, apply
`migrations/0001_init.sql` then `0002_seed_jobs.sql`, build, and connect.
Company `.env`/`config.toml` files are gitignored and must never be committed.

### Hiring self-test (the harness fixture path)

[`21-hiring-self-test.md`](docs/plan/desktop-migration/21-hiring-self-test.md)
walks the whole hire flow on your own machine using the legacy Node harness as
the test fixture. The production intake path is the `career-web/` folder above;
the walkthrough labels its harness steps as fixture steps.

---

## What the cockpit actually does

Ten flat surfaces, one window:

| Surface | Purpose |
|---|---|
| **Today** | Decisions, reminders, onboarding progress, expiring documents, recent audit receipts |
| **Hire** | Jobs, candidate case file, CV import, deterministic scoring, evidence, scheduling, offers, messages, feedback |
| **People** | Directory, employee record, onboarding, leave, growth, offboarding, document vault |
| **Pay** | Payroll runs, anomalies, sign-off, payslips, XLSX review packet, statutory rate tables |
| **Attendance** | Shifts, daily check-ins, monthly summaries that feed overtime |
| **Complaints** | Employee complaints from the portal, answered by HR (anonymous complaints stay masked) |
| **Documents** | Global document vault: upload, search, inline preview, verify, expiry tracking |
| **Reports** | Headcount, hiring funnel, leave recap, payroll cost, org tree |
| **Ask** | Local policy answers with citations; optional DeepSeek paraphrase that cannot change citations |
| **Settings** | Company, operators, audit chain, backup, recovery key, compliance, rate tables |

The safety thesis is enforced in code:

- **Agents extract and communicate only.** A deterministic Rust scorer produces
  the four-dimension score; language models never judge a candidate.
- **No auto-rejection.** A rejection needs a named operator, a fresh password,
  and a reason. Rejections above the rubric’s merit floor are a sign-off, not a
  convenience.
- **No payment execution.** Payroll is prepare → verify → export. The app never
  writes a bank file or talks to a payment gateway.
- **No shell tools.** There is no `run_command` surface anywhere in product code.
- **No hardcoded statutory rates.** The operator enters and verifies BPJS,
  PPh 21, PTKP, and overtime tables; payroll refuses to compute without them.
- **Every consequential action is audited.** The audit log is SHA-256
  hash-chained and verifiable after restart.

## What is proven, and what is not

Proof lives in [implementation status](docs/plan/desktop-migration/13-implementation-status.md).
At a glance:

- **Proven:** deterministic scoring and payroll parity against the frozen Python
  oracle, encrypted database open/rekey/recovery, document encryption, audit
  chain, import slices, 1,000-line payroll computation, service-level E2E, and
  a packaged HR role-play from setup through signed payroll. Signed automatic
  updates were exercised live from v0.1.5 to v0.1.6 at the sign-in screen, with
  the database and company data intact.
- **Partial:** the external accountant attestation for demo/operator statutory
  tables and final-tax treatment, native-speaker review, full CDP E2E on an
  interactive clean VM, and some growth/report polish remain incomplete.
  Hash-bound review gates, atomic domain receipts, employee archive/anonymize,
  and two-slot audit anchoring exist.
  Encrypted CV extraction, batch consent/scoring, CSV employee/attendance
  import, offer-letter attestation, per-line payroll inputs, loans, annual
  1721-A1 review, leave calendar, notifications,
  audit anchoring, and the core hiring/leave/payroll receipts are covered by
  tests.
- **Absent by design (desktop app):** manager logins, a candidate portal inside
  the desktop edition, bank-file payment execution, qualified/third-party e-sign,
  and any phone-home. Candidate accounts and applications belong to the
  candidate-facing side: the production `career-web/` folder (in the current
  milestone, above) and, for local fixture testing only, the legacy harness in
  `tools/career-web/` — neither is part of the desktop product. Signed automatic
  updates are delivered from GitHub Releases; the app never uploads company data.
  The offer acceptance is a local typed attestation, not a qualified e-signature.

The repo does not claim live-model fairness, cost-per-application, or a signed
installer. Those are open decisions, not shipped features.

## How a hire moves

```
CV / portfolio
  → offline or provider extractor (structured evidence + citations)
  → deterministic scorer (score, σ, flags)
  → policy gate (consent · review · gated rejection)
  → named human (reason + password)
  → audit receipt (SHA-256 chain)
```

The same pattern applies to leave, documents, payroll, growth, and offboarding:
extract or calculate, show the evidence, let a human decide, write the receipt.

## Repository layout

```
career-web/         company connect kit: PG/Supabase migrations, config templates,
                    Rust server + React frontend (current milestone), seed jobs
tools/career-web/   legacy Node test harness: eval fixture + live-export generator
rust/
  crates/           hragents-core, -store, -ipc, -agents, -cli
  apps/desktop/     Tauri 2.13 shell + React UI (schema v31, 314 commands)
docs/               current docs, ADRs, archive, research
parity/             frozen Python-oracle fixtures + FROZEN.md
landing/            public Next.js marketing site
skills/             HR runbook content (not loaded by the desktop runtime)
ops/                server-edition observability assets
docker/             server-edition database bootstrap assets
CHANGELOG.md        release history (Keep a Changelog; Unreleased = current round)
```

The deleted Python product left only `parity/` and the archive under
`docs/archive/python-server/`.

## Development

```bash
cd rust
cargo test --workspace --exclude hragents-desktop
cargo clippy --workspace --exclude hragents-desktop --all-targets -- -D warnings
cargo fmt --all -- --check

cd apps/desktop/ui
npm install
npm run dev        # browser preview, demo data
npm run typecheck
npm run build
```

The Tauri shell is checked separately because its vendored OpenSSL build needs a
working perl:

```bash
export PERL5LIB=/tmp/perllib MSYS2_ENV_CONV_EXCL=PERL5LIB PATH=/tmp/mkshim:$PATH
cargo check -p hragents-desktop
```

## Documentation

- [Docs home + roadmap](docs/index.md) — reading path: Overview → Desktop app →
  Career-web connect kit → Hiring self-test → Migration ADR → External gates → Archive
- [Quickstart](docs/quickstart.md)
- [Implementation status](docs/plan/desktop-migration/13-implementation-status.md)
- [Career-web connect kit](career-web/README.md) (company configuration; outside the MkDocs site)
- [PostgreSQL/Supabase migration ADR — phases P0→P3](docs/plan/desktop-migration/22-postgres-supabase-migration.md)
- [Hiring self-test](docs/plan/desktop-migration/21-hiring-self-test.md) (legacy harness fixture path, labelled)
- [External gates programme](docs/plan/desktop-migration/20-external-gates-programme.md)
- [Master build plan](docs/plan/master-build-plan.md)
- [Architecture decisions](docs/adr/README.md)
- [Product scope](docs/plan/desktop-migration/00-product-scope.md)
- [HR domain guide](docs/plan/hr-domain-guide.md)
- [Problem statement](docs/plan/problem-statement.md)
- [Literature review](docs/research/literature-review.md)
- [Changelog](CHANGELOG.md)
- [Archive: Python server](docs/archive/python-server/README.md) (history only)

## License

Apache-2.0. See [LICENSE](LICENSE).
