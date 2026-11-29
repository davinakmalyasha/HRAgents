# Archive: desktop migration design drafts

These documents were written before the desktop build existed. They are **not
as-built**: counts, crate names, test totals, backup cadence, signing, and
several UX/architecture claims describe an intended design, not the current
tree.

They are kept for archaeology and for the reasoning behind decisions that are
still current. The only status source is
[`../../plan/desktop-migration/13-implementation-status.md`](../../plan/desktop-migration/13-implementation-status.md).

| File | What it was |
|---|---|
| `01-python-current-features.md` | Inventory of the deleted Python/FastAPI product |
| `02-architecture.md` | Pre-build target runtime |
| `03-rust-backend.md` | Pre-build crate/domain/agent design |
| `04-sqlite-data.md` | Pre-build schema, migration, backup design |
| `05-tauri-desktop.md` | Pre-build shell/packaging/UX design |
| `08-feature-parity.md` | Python → Rust parity matrix |
| `09-sequence.md` | Pre-build phases, branches, gates |
| `10-quality.md` | Target test pyramid, CI, benchmarks |
| `11-risks.md` | Pre-build risk register |
| `12-impact.md` | Pre-build pilot/impact plan |

Do not follow operational instructions from this folder on the desktop edition.
The frozen parity corpus remains at `parity/`.
