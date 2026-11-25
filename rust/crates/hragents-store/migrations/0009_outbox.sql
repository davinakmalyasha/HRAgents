-- Post-commit effects that cannot share a SQLite transaction with the domain
-- write: deleting encrypted document blobs, writing backup receipts, and
-- finishing an erasure. The domain transaction enqueues the effect and its
-- audit row together; the drain completes the effect and records the outcome.
CREATE TABLE IF NOT EXISTS pending_effects (
    id           TEXT PRIMARY KEY,
    kind         TEXT NOT NULL,
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
    created_at   INTEGER NOT NULL,
    attempts     INTEGER NOT NULL DEFAULT 0,
    last_error   TEXT,
    completed_at INTEGER
) STRICT;

CREATE INDEX IF NOT EXISTS pending_effects_open_idx
    ON pending_effects(completed_at, created_at)
    WHERE completed_at IS NULL;
