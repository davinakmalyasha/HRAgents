# 00 — Product scope

**Status:** locked direction · **Snapshot:** 2026-11-23

> This is the product boundary. It is not a feature-status page. For what is
> actually reachable, see
> [`13-implementation-status.md`](13-implementation-status.md).
>
> **Amendment (2026-12-17):** §1/§7's "future server edition" now has a
> concrete shape — the repo-root `career-web/` connect kit (PostgreSQL/Supabase
> migrations + company config done and verified on real PostgreSQL 18; Rust
> server + React frontend in the current milestone), sequenced in
> [`22-postgres-supabase-migration.md`](22-postgres-supabase-migration.md).
> That folder, not the desktop install and not the legacy Node harness in
> `tools/career-web/`, is where candidate accounts/portals live. The desktop
> boundary below is otherwise unchanged. Separately, the Bahasa Indonesia UI
> has since shipped (2,761 keys); the native-speaker review remains a human
> gate in the external-gates programme.

## 1. What this product is

HRAgents Desktop is the **HR department of one, in a box**.

One HR person runs hiring, onboarding, people records, leave, payroll
preparation, growth administration, offboarding, attendance, and compliance
from a single local application. The app does the repetitive work: reading CVs,
chasing documents, assembling payroll, drafting messages, calculating statutory
figures, reminding people, and writing the audit trail. The HR operator makes
every consequential decision.

It is **not** a company-wide HRIS. There are no employee logins, manager logins,
finance logins, or candidate portals in this edition. If the company needs those,
that is the future server edition.

> **The product promise:** the HR operator gets a team without hiring one, and
> every decision is auditable.

## 2. The user

| Attribute | Decision |
|---|---|
| Primary user | HR generalist / HR manager at an Indonesian SME |
| Company size | 10–250 employees |
| HR team size | 1–3 people (the build supports up to three active local operators) |
| Technical comfort | Excel/Canva-level; not a developer |
| Device | Windows laptop or desktop first; macOS second |
| Network | Intermittent; core work is local, live model optional |
| Data sensitivity | High: payroll, identity documents, leave reasons, performance notes |
| Language | English now; Bahasa Indonesia is a target, not a shipped parity claim |

### One install, one company, one machine

A desktop install is a single-company database on a single machine. A company
may have more than one HR person in the target model; every operator shares the
`hr_operator` role and the audit chain records which person acted. If two HR
people need live shared data on different laptops, that is the server edition,
not this one. The desktop edition supports backup/restore and export, not
real-time multi-machine sync.

## 3. Login — yes, and what it means

The app requires a local login because it holds payroll, identity documents, and
candidate PII, and because every audit entry is bound to a named person.

It is **not** a server account, email/password reset, SSO, or multi-tenant
identity. The first-run wizard creates the first operator and the company.
Additional operators are a target capability (ADR 0017); the current build
creates one and lists it.

Login, lock, re-auth, recovery, and key custody are in
[`06-auth-security.md`](06-auth-security.md).

## 4. What the operator does

| Job to be done | Product surface | What the app removes |
|---|---|---|
| “Who needs me today?” | **Today** | Decisions, reminders, onboarding, expiring documents, receipts |
| “Hire this person” | **Hire** | CV intake, extraction, scoring, evidence, scheduling, offers, feedback |
| “Get this person started” | **People → Onboarding** | Checklists, document requests, reminders, progress |
| “Keep the records straight” | **People** | Directory, employee record, documents, org chart |
| “Who is off, and who is owed what?” | **People → Leave** | Balances, requests, approvals, calendar |
| “Run payroll without guessing” | **Pay** | Verified rate tables, inputs, computation, anomalies, approval, XLSX |
| “Review performance without a spreadsheet” | **People → Growth** | Cycles, forms, summaries, goals |
| “Exit this person cleanly” | **People → Offboarding** | Checklist, final pay link, sign-off |
| “Who was at work?” | **Attendance** | Shifts, check-ins, monthly summary feeding overtime |
| “Can I prove what happened?” | **Settings → Audit / Compliance** | Hash-chained log, consent, retention, erasure, breach |
| “What is our policy?” | **Ask** | Cited policy answers |

## 5. The surfaces

```
Today        — decisions, deadlines, expiring records, activity
Hire         — pipeline, candidates, jobs, import, interviews, offers
People       — directory, person profile, onboarding, leave, growth, offboarding
Pay          — payroll runs, compensation, rates, compliance
Attendance   — shifts, check-ins, monthly summary
Reports      — headcount, funnel, leave recap, payroll cost, org tree
Ask          — policy chat with citations
Settings     — company, operators, providers, backup, updates, audit
```

## 6. In scope (product boundary)

### Hiring

Job creation and rubrics; candidate intake; CV/document extraction; deterministic
scoring, evidence, σ, flags; candidate profile and consent; pipeline stages;
human review; scheduling; offers and approvals; candidate communications;
feedback; gated rejection with no auto-rejection.

### People

Directory, org units, org chart, headcount; employee profile with payroll fields
(PTKP, dependents, JKK, NPWP, bank, BPJS); contracts; documents; onboarding;
leave; growth; offboarding; timeline; read-only employee file.

### Pay

Monthly, THR, final, and adjustment runs; BPJS, PPh 21, PTKP, overtime,
minimum wage; operator-maintained effective-dated rate tables with a verified
gate; anomalies; named sign-off; immutable approved runs; payslips; XLSX review
packet. **Never payment execution and never a bank transfer file.**

### Ask and agent helpers

Policy retrieval with citations, refuse-to-guess, optional provider paraphrase;
read-only ranking, readiness, findings, health, and briefing helpers. Agents
never decide, send, or mutate.

### Settings and operations

Company profile; operators; audit verify/export; encrypted backup set; recovery
key export/rotation; compliance (consent, retention, erasure, breach, rate
tables); diagnostics; session facts.

### Communication

Human sends through their own app (`mailto:` / calendar file); the app records
`mark_sent`. No SMTP auto-send and no inbound mail server.

## 7. Out of scope for this edition

Employee self-service, manager/finance roles, candidate portal, multi-tenant
SaaS, inbound WhatsApp/Telegram/email webhooks, MCP marketplace, mobile/PWA,
push notifications, e-sign, bank disbursement files, payroll execution, SMTP
auto-send, auto-update, and a hosted account.

The server edition boundary is [ADR 0016](../../adr/0016-server-edition-boundary.md).

## 8. The five journeys

1. First run/login → company → employee → onboarding.
2. Import candidate → CV → evaluation → gated rejection → audit receipt.
3. Record leave → balance → decide → calendar.
4. Payroll run → inputs → compute → approve → export.
5. Document upload → preview → verify → audit.

Each journey is done only when it passes on a packaged build with a real
encrypted database, a real lock/unlock cycle, and an audit chain that verifies
after restart.
