# HRAgents — Overview

The HR department of one, in a box — plus, in the current milestone, the
one-folder `career-web/` connect kit a company uses for candidate-facing hiring.
Agents extract and communicate; deterministic code decides; a named human gates
every consequential outcome.

[Quickstart](quickstart.md){ .md-button .md-button--primary }
[Implementation status](plan/desktop-migration/13-implementation-status.md){ .md-button }
[PostgreSQL/Supabase migration](plan/desktop-migration/22-postgres-supabase-migration.md){ .md-button }
[Decisions](adr/README.md){ .md-button }

## Reading path

Read in this order — this page is the overview, and every later page is evidence
for one leg of it:

1. **Overview** (this page) — what HRAgents is and the three deliverables.
2. **Desktop app** — [Quickstart](quickstart.md), then
   [Implementation status](plan/desktop-migration/13-implementation-status.md)
   (the only status source for what the desktop UI can actually reach).
3. **Career-web connect kit** — the repo-root `career-web/` folder: migrations
   and company config are in place (verified applied on real PostgreSQL 18 by
   the connect-kit round); the Rust axum server and React/Vite frontend are in
   the current milestone and are described under
   [Roadmap](#roadmap) until the final gate confirms them. The connect
   instructions live in that folder's README on GitHub:
   <https://github.com/davinakmalyasha/HRAgents/blob/main/career-web/README.md>.
4. **Hiring self-test** — [21-hiring-self-test.md](plan/desktop-migration/21-hiring-self-test.md):
   the hands-on walkthrough. Its candidate-intake steps run on the legacy Node
   harness in `tools/career-web/`, labelled there as a test fixture; the
   production intake path is the `career-web/` folder in step 3.
5. **Migration ADR** — [22-postgres-supabase-migration.md](plan/desktop-migration/22-postgres-supabase-migration.md):
   the phased P0→P3 plan for `career-web/` and for desktop→Postgres trait
   extraction. Phases are roadmap from that ADR; no other page reinvents them.
6. **External gates** — [20-external-gates-programme.md](plan/desktop-migration/20-external-gates-programme.md)
   and its evidence packs: every remaining human act (accountant attestation,
   native-speaker Bahasa review, Authenticode procurement, pilot) packaged as
   a single sign-off.
7. **Archive** — `archive/` holds the deleted Python server and the pre-build
   desktop drafts. History only; do not follow archived operational docs.

## The three deliverables

| Deliverable | Path | What it is |
|---|---|---|
| **Desktop app** | `rust/apps/desktop/` | Tauri 2.13, Rust backend, React UI; one company per install; encrypted SQLite/SQLCipher, schema **v31**; **314** Tauri commands (parity-guarded); embedded LAN employee attendance portal (HTTPS, per-employee PIN) while the app is open |
| **Career-web connect kit** | `career-web/` (repo root) | One folder a company connects: PostgreSQL/Supabase migrations, company config (`.env`/`config.toml`, gitignored), seed jobs, and — in the current milestone — a Rust axum server reusing `hragents-core`/`hragents-agents` plus a React/Vite/TypeScript PWA frontend. Modular seams: `CareerStore` Json \| Postgres, `AuthProvider` Local \| Supabase, `CvStorage` Fs \| Pg \| Supabase |
| **Legacy test harness** | `tools/career-web/` | Zero-dependency Node harness: the `eval.mjs` fixture and the live-export generator that prove the desktop import contract. Localhost only; its candidate accounts/dashboard flow exists for fixture testing. **Not the production career web, not a product server** |

Node appears in this repo only for that harness and for docs/tooling scripts.
The desktop→Postgres programme does not change the desktop SQLite default in
P0; see the [Migration ADR](plan/desktop-migration/22-postgres-supabase-migration.md).

## What the desktop app actually does

- **Evaluates candidates with a deterministic scorer.** When configured, a model
  selects verbatim evidence; pure Rust code validates the quotes and scores the
  evidence. The same input scores the same, every time. An offline keyword
  extractor is the default; DeepSeek V4.1 Flash through OpenCode Go is the only
  configured live model. Candidate packet export (`export_candidate_packet`,
  the 314th command) bundles a candidate's documents, FAD/DCK reports,
  assessments, and evaluation into a `.zip` with a SHA-256 manifest — evidence
  export only, nothing recomputed.
- **Bounds automation in code.** The policy never auto-rejects. A rejection
  needs a named operator, a fresh password, and a reason. The rubric’s merit
  floor is the sign-off boundary.
- **Keeps one company on one machine.** A desktop install is a single-company
  SQLite database, encrypted with SQLCipher under a per-install key. Employees
  sign in only to the embedded LAN attendance portal while the app is open;
  there are no manager logins in the desktop edition, and candidate accounts
  belong to the career-web side (step 3 above), not to the desktop install.
- **Prepares payroll, never pays it.** Monthly, THR, final, and chained
  adjustment runs with BPJS, PPh 21, and overtime are parity-tested against
  the frozen Python oracle. Rate tables are operator-maintained and verified —
  never hardcoded. Payment stays in the company’s existing payroll process.
- **Keeps a real record.** Every consequential action is an entry in a SHA-256
  hash-chained audit log, verifiable after every restart.

## The free edition, plainly

- Per-user Windows installer, no admin required.
- Unsigned build, no signing certificate, no hosted update server, no
  phone-home. Signed updates arrive through GitHub Releases, verify before
  installation, and install before sign-in or while locked — never mid-session.
  Your encrypted database stays local.
- Encrypted `.hrbackup` sets (database + documents + wrapped key vault +
  SHA-256 manifest). Automatic backups run on setup/unlock when the newest set
  is older than 24 hours and keep seven; restore is available from the
  lock/recovery screen.
- A printed recovery key unlocks the installation when the OS key wrapper is
  lost. Support never asks for the password or the key; the `diag` bundle is
  versions, counts, and hashes only.

## Current limits (honest residuals, not a task list)

The [implementation status](plan/desktop-migration/13-implementation-status.md)
is the honest list. In short, as of the 2026-12-17 snapshot:

- domain writes and audit receipts are transactional; filesystem exports and
  post-commit blob deletion are acknowledged separately;
- batch CV intake, consent, scoring, encrypted offer-letter PDF, and typed
  acceptance attestation are built; qualified third-party e-sign is not;
- retention purges due candidates (reauth-gated, audited) and supports
  passphrase-protected employee archive+anonymize with residual-PII
  disclosure;
- PPh 21 supports keyed TER, annual 1721-A1 review, and hash-bound accountant
  review gates with XLSX + JSON packets; the external accountant attestation
  for the demo/operator tables is a human gate (see External gates below);
- the static UI is translated into Bahasa Indonesia (2,761 keys, catalog
  SHA-256 `19d6746b28552875c311f9cb03f7d6d6446e4707d44f464701566c4de73b0330`);
  unknown server text and record data stay as entered, and the native-speaker
  review is a human gate;
- CSV employee/attendance import, leave calendar, deadline notifications,
  two-slot audit anchoring, and logs/diagnostics are built; the clean
  `windows-latest` CI job passes the encrypted HR journey and packaged
  launch/log smoke, and full WebView2 CDP E2E passes on this host including
  against the installed signed release; a second interactive clean VM was
  explicitly waived 2026-11-30.

Do not read the design documents under `plan/desktop-migration/` as shipped
features. `13` is the only status source for the desktop app; the
[Migration ADR](plan/desktop-migration/22-postgres-supabase-migration.md) is
the status source for the career-web/Postgres phases.

## Roadmap

This is the single roadmap section for these docs. Completed work is recorded
in past tense in the status page and changelog; genuine remaining work is linked
here once, not repeated as task lists in how-to pages.

- **Career-web server + frontend (current milestone).** The `career-web/`
  Rust axum server and React/Vite frontend sources are present in the tree;
  the migrations and connect-kit README are done and were verified on real
  PostgreSQL 18. Treat the server/frontend as in-progress until the final
  gate confirms them — the connect-kit README on GitHub is the company entry
  point (reading-path step 3).
- **Desktop→Postgres phases P1→P3.** Trait extraction, `PostgresStore`, and
  the Supabase deployment profile, phased with rollback at every phase:
  [22-postgres-supabase-migration.md](plan/desktop-migration/22-postgres-supabase-migration.md).
  P0 is the `career-web/` folder above; the desktop SQLite default is
  unchanged throughout.
- **Human gates.** Accountant attestation of statutory tables, native-speaker
  Bahasa review, Authenticode certificate procurement, and the real-company
  pilot remain named-human acts, each packaged in
  [19-external-gates/](plan/desktop-migration/19-external-gates/README.md)
  under the [external-gates programme](plan/desktop-migration/20-external-gates-programme.md).
  The software gates and review packets for them already exist.
- **Security residuals recorded in the status page.** Guaranteed OS-level
  secure erase of the retired legacy key file is not provided (the current-user
  DACL on `keys.json` via `protect_path` is built) — see
  [13-implementation-status.md §3](plan/desktop-migration/13-implementation-status.md).
- **Desktop build order.** The sequenced desktop remainder is the
  “Next, in order” list in
  [master-build-plan.md](plan/master-build-plan.md); it is linked here rather
  than duplicated.

Operational checklists that a person runs and ticks off during a drill, a
restore rehearsal, or a sign-off (release drill, restore drill, external-gates
packs, pilot worksheets) are executable scripts, not backlog items; they stay
in their pages by design.

## Where to go next

- [Quickstart](quickstart.md) — install, first run, recovery key, first backup.
- [Career-web connect kit](https://github.com/davinakmalyasha/HRAgents/blob/main/career-web/README.md) —
  company configuration for the production folder (GitHub).
- [Product scope](plan/desktop-migration/00-product-scope.md) — who the desktop
  edition serves and what it deliberately does not do.
- [Implementation status](plan/desktop-migration/13-implementation-status.md) —
  what is built, what the gates prove, what is still open.
- [Hiring self-test](plan/desktop-migration/21-hiring-self-test.md) — run the
  whole picture flow yourself (harness fixture path, labelled).
- [PostgreSQL/Supabase migration](plan/desktop-migration/22-postgres-supabase-migration.md) —
  phases P0→P3 and the `career-web/` folder contract.
- [External gates programme](plan/desktop-migration/20-external-gates-programme.md) —
  the human halves, one step each.
- [Pilot plan](plan/desktop-migration/15-pilot.md) — the pilot with entry
  criteria and the go/no-go template.
- [Restore drill](plan/desktop-migration/16-restore-drill.md) — verify, backup,
  restore, re-verify, including failure injection.
- [Automatic updates](plan/desktop-migration/17-updates.md) — signed releases,
  the push-to-main pipeline, and what the operator sees.
- [Changelog](https://github.com/davinakmalyasha/HRAgents/blob/main/CHANGELOG.md) —
  release history at the repo root (GitHub).
