# 22 — Postgres/Supabase migration: one `career-web/` folder, phased desktop trait extraction

**Status:** proposed (P0 in flight by C1–C3) · **Date:** 2026-12-17
**Amends:** ADR 0016 (server-edition boundary), ADR 0009 (SQLite desktop), ADR 0010
(one company per install) — none of them is repealed; this plan sequences the
server/Postgres edition they already allow for. ADR 0006 (`tenant_id` + forced
RLS) remains the tenancy decision if a multi-company edition is ever built.

## Context

- The desktop edition is and stays SQLite/SQLCipher, schema **v31**
  (`SCHEMA_VERSION = 31`, `rust/crates/hragents-store/src/lib.rs:71`),
  314 Tauri commands
  ([13-implementation-status.md](13-implementation-status.md) §1), one company
  per install file ([ADR 0010](../../adr/0010-one-company-per-install.md)).
  ADR 0016 created the bounded LAN-portal exception and kept "a future
  Axum/Postgres edition reuses the core" as the server path
  ([ADR 0016](../../adr/0016-server-edition-boundary.md)).
- Persistence today is one concrete type. `Store` (`conn: Connection, path,
  key`, `hragents-store/src/lib.rs:1298ff`) is a 14,614-line `lib.rs`;
  `StoreTx` (`lib.rs:292`) is a second 86-method write-only surface used inside
  `Store::transact` (`lib.rs:1302`). `AppService` holds the concrete type
  (`hragents-ipc/src/lib.rs:913`, accessors at `:1283`), so every service file
  couples to SQLite types. Measured 2026-12-17: `.store()` 524× and
  `.store_mut()` 106× in `hragents-ipc/src` (17 of 23 files each), plus
  `transact_audit` closures typed `&mut StoreTx` (`hragents-ipc/src/lib.rs:2181`).
- Career intake today is a **file contract**, and it works: the Node harness
  (`tools/career-web/server.mjs:1`) exports `hragents-web-applications/1`
  (`server.mjs:29`; format const `hragents-core/src/hiring.rs:1221`), the
  desktop imports it from a dialog-approved path, capped at 32 MB
  (`hragents-ipc/src/hiring_services.rs:3467`), resolves jobs by UUID then
  exact title (`:3085`), and dedups by email+job (`:3128`). Jobs flow the
  other way as job-board feeds (`hragents-job-boards/1`, `hiring.rs:1219`;
  `export_job_board_feed`, `hiring_services.rs:3517`). The Node server is a
  localhost harness (JSON files, in-memory sessions, no TLS —
  `tools/career-web/server.mjs:1`); it cannot be the company-facing intake.
- The new root `career-web/` (P0, C1–C3) already fixes the seams this ADR
  builds on: Postgres migrations (`career-web/migrations/0001_init.sql`:
  `jobs.id text PK` `:34`, `applications.external_id text UNIQUE` `:90`,
  `cv_documents` with `pg|fs|supabase` backends `:136`, RLS enabled with
  **no anon policy** `:183`), and config precedence
  `env > .env > config.toml > defaults` (`career-web/config.example.toml:2`).
- Desktop documents are already portable: payloads are ChaCha20-Poly1305
  encrypted **files** (`HRD1` magic, `hragents-store/src/document_crypto.rs:12`),
  the DB row carries only `storage_path` + `sha256`
  (`hragents-store/migrations/0001_init.sql:97`), and `sha256` is over the
  **plaintext** (`hragents-ipc/src/lib.rs:3904`). Moving rows to Postgres
  therefore moves no plaintext and needs no re-encryption.
- Money is integer sen in `i64` (`hragents-core/src/money.rs:5`); ids are
  `Uuid` newtypes stored as TEXT (`hragents-core/src/ids.rs:6`); compensation
  is effective-dated (`compensations_effective_on_or_before`,
  `hragents-store/src/lib.rs:4405`). All three survive a Postgres port as
  `bigint` / `text` PKs / `date`+`timestamptz` if chosen deliberately (P2).

## Decision

1. **One new folder, `career-web/` (repo root), is the company connect kit:**
   Rust axum server reusing `hragents-core`/`hragents-agents`, React/Vite
   frontend (existing stack, PWA), Postgres/Supabase migrations, company
   config (`.env` / `config.toml`, never committed). Onboarding = clone, set
   `DATABASE_URL` etc., run migrations, start one binary.
   Career DB is modular behind three seams: `JsonStore` (dev),
   `PostgresStore` (local PG or Supabase pooler); `AuthProvider`
   `Local | Supabase`; `CvStorage` `Fs | Pg | Supabase`
   (`career-web/config.example.toml:13`).
2. **The desktop migration is phased (P0→P3), never big-bang.** SQLite
   single-company embedded remains the desktop default throughout; Postgres
   arrives per-domain behind traits, with a rollback at every phase.
3. **Traits first, second store second.** P1 extracts domain sub-traits in
   `hragents-store` implemented by today's SQLite `Store` via forwarding;
   P2 adds `PostgresStore` behind the same traits; P3 is the Supabase
   deployment profile of the same code.
4. **File sync is the P1 bridge; direct PG sync is a P2 consequence**, under
   the contract below. Jobs publish desktop→PG carrying the **desktop
   `JobId` verbatim** as `jobs.id` (text PK already allows this); applications
   import PG→desktop keyed by `external_id`, not by title or email guesses.
5. **Topology recommendation:** Supabase (if used) hosts the **career-web**
   database. The desktop `PostgresStore` profile targets a **LAN/company
   Postgres**. Desktop-over-internet-Postgres is explicitly not the default
   path (latency, §Performance).

### Folder layout (target contract; server layout owned by C1–C3)

```
career-web/
  config.example.toml        # committed template; config.toml + .env ignored
  migrations/0001_init.sql   # PG/Supabase schema (7 tables, RLS on, no anon)
  migrations/0002_seed_jobs.sql
  server/                    # Rust axum binary (hragents-core/-agents reused)
    JsonStore | PostgresStore · AuthProvider · CvStorage
  frontend/                  # React/Vite PWA (existing desktop UI stack)
  data/                      # JsonStore dev data (git-ignored)
```

### Config precedence (mirrors `career-web/config.example.toml:2`)

Process env > `.env` > `config.toml` > built-in defaults. Career keys:
`BIND`, `DATA_DIR`, `FRONTEND_DIST`, `SESSION_SECRET`, `CAREER_WEB_STORE`
(`json|postgres`), `DATABASE_URL`, `AUTH_PROVIDER` (`local|supabase`),
`SUPABASE_URL`, `SUPABASE_ANON_KEY`, `SUPABASE_SERVICE_KEY` (server only),
`CV_STORAGE` (`pg|fs|supabase`), `SUPABASE_STORAGE_BUCKET`
(`config.example.toml:6`). Desktop P2/P3 mirrors this with its own prefix
(`HRAGENTS_DB_URL`, `HRAGENTS_PG_*`) so one machine can run desktop + server
without env collisions; unset ⇒ SQLite file, exactly as today.

## The Store trait plan (P1 detail)

**Inventory method (measured, reproducible):** every `pub fn` name in both
`impl Store` blocks (`hragents-store/src/lib.rs:1298` and `:12036`, before
`#[cfg(test)]` at `:12242`) = 277 raw, **275 unique** names (2 cfg duplicate
pairs: `open_encrypted`, `open_read_only_encrypted`). Classified by
priority-ordered substring rules on the method name, with 7 named overrides
(`document_is_offer_letter`→Documents, `save_retention_policy` and
`save_employee_archive`/`list_employee_archives`→Compliance,
`import_audit`→Audit, `save_balance_and_request`→Attendance,
`sum_provider_tokens_since`→Ask). `StoreTx` adds 86 unique names: 78 overlap
`Store`, 8 are Tx-only (`anonymize_employee`, `delete_document`,
`mark_document_replaced`, `enqueue_effect`, `save_ask_proposal`,
`set/delete_ask_proposal_status*`, `delete_ask_proposals_containing`).

| Sub-trait | Unique `Store` fns | Scope |
|---|---:|---|
| HiringStore | 45 | job/candidate/application/evaluation/assessment/rubric/offer/schedule/interview/message/feedback/consent |
| PeopleStore | 32 | employee/compensation/contract/onboarding/offboarding/growth/org_tree |
| PortalStore | 28 | portal punches/credentials, complaints, email+messaging outbox, candidate interviews |
| LifecycleStore | 26 | open/migrate/backup/integrity/checkpoint/transact/effects queue |
| AttendanceStore | 26 | shifts/check-ins/leave types, balances, requests/holidays |
| PayrollStore | 23 | rate tables/statutory reviews, payroll runs, loans |
| DocumentsStore | 22 | document rows/lineage/requests, policy documents, document search |
| AskStore | 19 | conversations/chat/ask proposals/notifications/provider tokens |
| AuditStore | 17 | append/verify/list/hash-chain reads |
| ComplianceStore | 14 | retention policies/holds, erasure, breaches, employee archives, approvals |
| AdminStore | 13 | company/operator/settings |
| ImportStore | 10 | import batches/items/previews (`import_*` batch machinery) |
| **Total** | **275** | + 86 `StoreTx` names (Tx companion traits, below) |

Extraction rules:

- The seam already half-exists: 63 free `*_on(conn)` helpers in `lib.rs`
  serve both `Store` and `StoreTx`. Traits are implemented by forwarding to
  those helpers; the SQLite implementation must stay **behavior-identical**
  (no SQL edits in P1a).
- Every write trait gets a `*Tx` companion (the 86 names above) so
  `transact_audit` domain+audit atomicity (`hragents-ipc/src/lib.rs:2181`)
  survives unchanged. P1 does not redesign transactions.
- `AppService` becomes generic incrementally, file by file:
  `AppService<S = Store>` with per-module bounds added as each file converts.
  Pilot = the web-import slice of `hiring_services.rs` only (job resolution
  `:3085`, dedup `:3128`, CV doc `:3198`, tx `:3260`) — proven against a
  fake in-memory `HiringStore` in tests while the desktop default stays
  SQLite. Hardest files, by measured `.store()`/`.store_mut()` count plus
  cross-domain reach: `hragents-ipc/src/lib.rs` (93/28, 17,677 lines, owns
  `AppService`, `&Store` free fns, audit/session), `agent_loop.rs` (105/6 —
  54 read tools × 60 proposal kinds all read through `store()`,
  [13](13-implementation-status.md) §2), `hiring_services.rs` (83/11 —
  offer→employee crosses into People/Documents). These convert **last**,
  after the pilot pattern is boring.
- Sync contract (P1b server-side, P2 direct): publish = upsert into PG
  `jobs` with `id` = desktop `JobId`, `status` mapped `Open↔open` (only
  Open+unexpired is ever published — same gate as feeds,
  `hiring_services.rs:3517`), `requirements` = FAD criteria JSON. Import =
  rows with `consent=true`, not-yet-imported `external_id`, `job_id`
  resolvable in desktop; store `external_id` on the desktop application
  (new unique column, schema v32 candidate) so re-imports are idempotent
  *by external id* — today dedup is email+job only (`:3128`), which misses
  no-email and changed-email resubmits. Cursor `(submitted_at, external_id)`
  persisted per company. Title fallback stays only for seed/legacy jobs
  (`job-seed-001`, `career-web/migrations/0002_seed_jobs.sql:11`) and must
  fail closed on ambiguity instead of preferring a match silently.
- **P1 sync option decision:** direct PG reads inside the desktop now would
  drag a PG driver, async runtime and network credentials into an
  offline-first app before any `PostgresStore` exists. P1 therefore keeps
  the proven file contract — generated **server-side from Postgres** by
  `career-web` — and direct reads land in P2 as a by-product of
  `PostgresStore` (same PG, same traits). File export remains the fallback
  in every phase.

## Phases

| Phase | Scope | Entry | Exit criteria | Main risk | Rollback |
|---|---|---|---|---|---|
| P0 | `career-web/` Rust server + PG migrations, desktop untouched | C1–C3 landed | Runs on JsonStore (dev) and Postgres/Supabase (`DATABASE_URL`); `AuthProvider`/`CvStorage` switches work; file export still importable by today's desktop | Two career servers (Node vs Rust) diverge | Delete `career-web/` server; Node harness + file contract unchanged |
| P1a | Store sub-traits + SQLite forwarding impls; `AppService` generic pilot (web-import slice) | P0 exit | Desktop default builds/tests green on SQLite (`cargo test/clippy/fmt` gate); pilot slice passes vs fake store; zero SQL changes | Trait shape fights `StoreTx`/audit closures | Traits are additive; drop pilot bounds, keep concrete `Store` |
| P1b | Server-side PG→file export (`hragents-web-applications/1`); jobs publish to PG | P1a exit; sync contract above | Export from PG imports through unmodified desktop path (`:3467`); seed-title fallback still works; external-id idempotency designed (v32 column staged) | Title ambiguity, duplicate candidates | Stop publishing; resume manual file export from Node harness |
| P2 | `PostgresStore` (sqlx) behind P1 traits; PG migrations from v31; dual-run parity | P1a exit; async spike decision (below) | Same suites pass on SQLite **and** PG (factory-selected); payroll/audit parity vs fixtures; backup/restore drill from PG | Async/sync seam; FTS5→PG search; 38 ALTERs of drift | Config flag off ⇒ SQLite file is source of truth; PG treated as disposable replica |
| P3 | Supabase profile: pooler `DATABASE_URL`, candidate Supabase Auth, storage option | P2 exit | Career-web on Supabase with RLS posture below; desktop on LAN PG unchanged; secrets only in env/OS keychain | Pooler prepared-statement/lock behaviour; service-role key handling | Point `DATABASE_URL` back to local PG; Supabase project is disposable |
| P4 | Hosted multi-company control plane | — | **Out of scope now** (see Consequences) | — | — |

### P2 specifics

- **Migrations 1:1 from v31.** Today: 11 files `0001`–`0011`
  (`hragents-store/migrations/`, 54 `CREATE TABLE` occurrences / 52 distinct)
  + inline blocks in `migrate_to` for v12–v31 (`lib.rs:1745`), 38
  `ALTER TABLE` total. P2 task 0 is ground truth, not grep: dump
  `sqlite_master` from a fresh v31 DB (≈70 tables incl. `schema_migrations`;
  reconcile the two known non-tables — `public_holidays` created then merged
  and dropped at v12, `lib.rs:1764`; `operator_v19` temp rename at `:2224`).
  PG files `0001..0031` mirror versions; mapping: `TEXT` PKs stay `text`
  (ids are UUID-valued strings, `ids.rs:22`), sen `INTEGER`→`bigint`,
  `0/1`→`boolean`, ISO `TEXT` dates→`date`, millis `INTEGER`→`timestamptz`,
  `*_json TEXT`→`jsonb`, FTS5 (`MATCH` at `lib.rs:4359,5738,5771`)→
  `tsvector`/`pg_trgm` spike, append-only audit triggers (`0007`)→PG trigger
  raising on UPDATE/DELETE + app role without those grants.
- **Async seam (decision gate, not a detail).** Traits are synchronous;
  sqlx is async. Options: (a) `PostgresStore` owns a Tokio runtime and
  `block_on`s per op — safe only because desktop store calls already run
  serialized/off the UI thread ([13](13-implementation-status.md) §2
  "async/spawn_blocking"); (b) async traits — infects 524+ call sites;
  (c) sync `postgres` crate — forfeits sqlx reuse with `career-web`.
  Recommend (a) behind a spike exit criterion: packaged-app smoke with no
  nested-runtime panic and no deadlock under payroll compute; fallback (c).
- **Encryption posture.** SQLCipher whole-file encryption has no PG
  equivalent and none is pretended: P2 relies on volume/disk encryption +
  TLS + least-privilege roles. Document blobs stay app-encrypted files
  (above) — the `CvStorage`/`BlobStore` seam changes *where bytes live*,
  never their encryption. Columns that were plaintext-under-SQLCipher
  (bank account, NPWP, BPJS numbers — `0001_init.sql` employees) get an
  explicit P2 decision record: pgcrypto column encryption vs documented
  reliance on PG access control. Default for parity: **no pgcrypto in P2**
  (key management would swamp the parity programme); revisit as P3 hardening.
- **Dual-run parity.** Existing suites parameterized by store factory
  (SQLite in-memory today per the `AGENTS.md` test conventions);
  same operations → compare domain outcomes (rows, audit hash-chain verify,
  payroll totals) the way `payroll_parity.rs` compares against frozen
  fixtures (`parity/fixtures/payroll_*.json`). Negative tests first for
  approvals, gates, retention/purge (AGENTS.md).
- **Backup/retention equivalence.** SQLite backup-set (DB copy + documents +
  vault manifest) becomes `pg_dump` custom format + blob inventory +
  manifest with schema version; retention/erasure logic is in services/core
  and unchanged, but `VACUUM` and post-commit blob deletion
  (`pending_effects`) must be re-proven on PG, and a restore drill is a P2
  exit criterion, not a follow-up.

### P3 specifics (Supabase profile)

- Companies point `DATABASE_URL` at the Supabase **pooler**; migrations run
  over a session-mode/direct connection (pooler transaction mode breaks
  prepared statements and advisory locks — configure sqlx accordingly).
- **Auth:** desktop keeps **local operator accounts** (password-bound vault,
  [ADR 0017](../../adr/0017-password-bound-key-custody.md)) — offline-first
  is a product property, not an accident. Supabase Auth is only for
  `career-web` candidates (`AUTH_PROVIDER=supabase`,
  `config.example.toml:18`). A hosted-sync identity is a later programme.
- **Storage:** `CvStorage=supabase` puts opaque encrypted blobs/extracted CVs
  in a bucket; keys are `storage_path` values, `sha256` still verifies
  plaintext after decrypt (gate at `hragents-ipc/src/lib.rs:3894`).
- **RLS posture:** RLS enabled, **no anon/authenticated policies** (the
  `career-web/migrations/0001_init.sql:183` pattern); only the Rust server
  (service role / owner role) reads data. The desktop **never** receives an
  anon key; its PG role is a scoped app role over TLS, DDL by a separate
  migrator role. Service-role keys are root credentials (bypass RLS,
  [ADR 0006](../../adr/0006-tenancy-rls.md)) and live only in company-server
  env/OS keychain — never in git, never in the desktop binary.

## Security (cross-cutting)

Hard rules unchanged (`AGENTS.md`): deterministic code
decides (this migration changes persistence only — scoring, merit floor,
payroll gates untouched); named human gates every consequential outcome;
no payment execution; no auto-rejection; no hardcoded statutory rates
(`verified` rate-table gate carries over as data, `payroll_runs`/
`rate_tables` rows migrate verbatim). Secrets: `.env`/`config.toml` never
committed (root `.gitignore:35`, `career-web/.env` at `:114`); DPAPI-sealed
key files stay the desktop seam (`hragents-store/src/keyfile.rs:70`
`seal_file` — a future `SecretSealer` trait wraps `protect`/`unprotect`
without touching callers; provider keys keep today's split of non-secret
config in DB settings + sealed key file, e.g. Resend
`hragents-ipc/src/email_services.rs:28`). Non-loopback PG requires TLS,
fail-closed. `career-web/config.toml` is in `.gitignore` alongside
`career-web/.env` (root `.gitignore` career-web block), so company config
cannot be committed by accident.

## Performance (honest tradeoffs)

Embedded SQLite: ~0 ms/query, single writer by design, 10k-employee payroll
compute ≈0.16 s release ([13](13-implementation-status.md) §2). LAN Postgres
adds ~0.5–2 ms/query — painful precisely because today's store pattern is
chatty (full-list scans, e.g. import dedup `list_candidates()` at
`hiring_services.rs:3133`). Internet pooler (20–200 ms RTT) multiplies that
into seconds per screen. Consequences baked into the phases: P2 includes a
query-pattern pass on the hottest paths (paged APIs already exist,
`list_employees_paged` etc.); P3 puts Supabase under `career-web` only;
desktop-over-cloud remains a non-goal until batching proves otherwise.
Postgres buys concurrency, point-in-time recovery and multi-process access —
none of which the single-operator desktop needs today.

## Alternatives rejected

- **Big-bang desktop→Postgres rewrite.** 275 store methods + 86 Tx methods +
  314 commands in one leap, no rollback, parity unprovable. Rejected.
- **Next.js frontend for `career-web`.** Duplicates deterministic logic
  (FAD/scoring lives in `hragents-core`) in JS and adds a Node runtime to
  operations; the React/Vite stack already ships in the desktop. Rejected.
- **Keep the Node career server.** Harness-grade by its own header
  (`tools/career-web/server.mjs:1`): JSON files, in-memory sessions, no TLS,
  cannot reuse core logic. Retained only as the P1b fallback harness.
- **Desktop directly on Supabase as default.** Latency + offline loss +
  credentials on endpoints (§Performance, §P3). Rejected as default;
  LAN PG is the desktop profile.
- **pgcrypto everywhere now.** Key-management explosion before parity is
  proven; blobs already app-encrypted. Deferred option, decision in P2.
- **File sync forever.** Works, and stays the fallback — but manual file
  handling (32 MB cap, title ambiguity, email-only dedup) is the error-prone
  part. Phased PG sync replaces the transport, not the contract semantics.

## Consequences

Easier: one folder onboards a company; career intake becomes a real service
with Postgres/Supabase while the desktop keeps its proven SQLite default;
domain traits make the store testable with fakes (pilot) and portable (P2)
without touching deterministic core logic.

Harder: two schema lineages (SQLite v31 ↔ PG migrations) must be kept in
lockstep by parity tests forever; the async seam and FTS5 port are real
spikes; sync idempotency needs a v32 desktop column; operators now run
backups for a database server, not just a file.

Out of scope: **P4 hosted multi-company control plane** — ADR 0010's
one-company install and ADR 0016's server triggers (SSO, billing,
multi-tenant support liability) remain unmet needs with no demand evidence;
ADR 0006 is the standing design if that changes. Also out: desktop-over-
internet-DB as default, pgcrypto-by-default, retiring the file contract.

Guards: per-phase exit criteria above; AGENTS.md verified gate
(`cargo test/clippy/fmt`, SQLCipher feature tests, UI typecheck/build when
touched, `mkdocs build --strict`); dual-run parity suites must stay green on
**both** stores before any default flips; restore drill per phase.

Residuals: land the v32 `external_id` column design with P1b; confirm
vault-upload `sha256` semantics match the web-import path before P2 blob
migration. (Closed during the 2026-12-17 docs overhaul:
`career-web/config.toml` is gitignored, and this file is in the `mkdocs.yml`
nav under Project.)
