# HRAgents — the audit-grade HR cockpit for the department of one

> One HR generalist, ten jobs, no time. HRAgents gives them a virtual team:
> agents read, extract, calculate, and draft — while a named human keeps every
> decision that matters and every outcome lands on a hash-chained record.

**Free and open source (Apache-2.0).** Self-host it, inspect it, modify it.

[![CI](https://github.com/davinakmalyasha/HRAgents/actions/workflows/ci.yml/badge.svg)](https://github.com/davinakmalyasha/HRAgents/actions/workflows/ci.yml)
[![Docs](https://github.com/davinakmalyasha/HRAgents/actions/workflows/docs.yml/badge.svg)](https://davinakmalyasha.github.io/HRAgents/)
[![CodeQL](https://github.com/davinakmalyasha/HRAgents/actions/workflows/codeql.yml/badge.svg)](https://github.com/davinakmalyasha/HRAgents/actions/workflows/codeql.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

**Status:** desktop free edition — a local, single-company HR cockpit built with
Tauri 2.13, Rust 2024, encrypted SQLite, and React. No cloud server, no account, no
telemetry (an embedded HTTPS employee portal runs on the office LAN while the app is open). The Python/FastAPI product was deleted at the Gate 5 cut; its frozen
parity corpus is `parity/`.

The honest, current inventory is
[`13-implementation-status.md`](docs/plan/desktop-migration/13-implementation-status.md).
It is deliberately stricter than this page: a feature is “done” there only when
the UI reaches it and the tests prove it.

---

## Quickstart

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
- **Absent by design:** manager logins, candidate portal, bank-file payment execution,
  bank files, qualified/third-party e-sign, and any phone-home. Signed automatic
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
docs/               current docs, ADRs, archive, research
parity/             frozen Python-oracle fixtures + FROZEN.md
rust/
  crates/           hragents-core, store, ipc, agents, cli
  apps/desktop/     Tauri 2.13 shell + React UI
landing/            public Next.js marketing site
skills/             HR runbook content (not loaded by the desktop runtime)
ops/                future server-edition observability assets
docker/             future server-edition database bootstrap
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

- [Quickstart](docs/quickstart.md)
- [Implementation status](docs/plan/desktop-migration/13-implementation-status.md)
- [Master build plan](docs/plan/master-build-plan.md)
- [Architecture decisions](docs/adr/README.md)
- [Product scope](docs/plan/desktop-migration/00-product-scope.md)
- [HR domain guide](docs/plan/hr-domain-guide.md)
- [Problem statement](docs/plan/problem-statement.md)
- [Literature review](docs/research/literature-review.md)
- [Archive: Python server](docs/archive/python-server/README.md) (history only)

## License

Apache-2.0. See [LICENSE](LICENSE).
