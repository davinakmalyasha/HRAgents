-- Import batches and chat history hardening.
--
-- Import batches track bulk CV intake with per-file outcomes so a crash can
-- resume and a partial failure is reported, not rolled back.
CREATE TABLE IF NOT EXISTS import_batches (
    id           TEXT PRIMARY KEY,
    kind         TEXT NOT NULL,
    source       TEXT NOT NULL,
    status       TEXT NOT NULL,
    created_by   TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    completed_at INTEGER,
    summary_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(summary_json))
) STRICT;

CREATE TABLE IF NOT EXISTS import_batch_items (
    id            TEXT PRIMARY KEY,
    batch_id      TEXT NOT NULL REFERENCES import_batches(id) ON DELETE CASCADE,
    filename      TEXT NOT NULL,
    sha256        TEXT,
    status        TEXT NOT NULL,
    error_code    TEXT,
    error_detail  TEXT,
    document_id   TEXT,
    candidate_id  TEXT,
    application_id TEXT,
    position      INTEGER NOT NULL
) STRICT;

CREATE INDEX IF NOT EXISTS import_batch_items_batch_idx
    ON import_batch_items(batch_id, position);

-- Ask history: scope conversations to the operator that asked.
--
-- Copy both tables before dropping either one. Dropping the old
-- `chat_conversations` first cascades through `chat_messages` and destroys
-- every message, so the child table is renamed and copied first, then the old
-- child is dropped before the old parent.
DROP INDEX IF EXISTS chat_messages_conversation_idx;

ALTER TABLE chat_conversations RENAME TO chat_conversations_old;
ALTER TABLE chat_messages RENAME TO chat_messages_old;

CREATE TABLE chat_conversations (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    scope       TEXT NOT NULL,
    operator_id TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT;

INSERT OR IGNORE INTO chat_conversations (id, title, scope, operator_id, created_at, updated_at)
    SELECT id, title, scope, '', created_at, updated_at FROM chat_conversations_old;

CREATE TABLE chat_messages (
    id              TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES chat_conversations(id) ON DELETE CASCADE,
    role            TEXT NOT NULL CHECK (role IN ('operator','assistant','system')),
    body            TEXT NOT NULL,
    citations_json  TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(citations_json)),
    provider_used   TEXT,
    model_used      TEXT,
    created_at      INTEGER NOT NULL
) STRICT;

INSERT OR IGNORE INTO chat_messages
    (id, conversation_id, role, body, citations_json, provider_used, model_used, created_at)
    SELECT id, conversation_id, role, body, COALESCE(citations_json, '[]'), NULL, NULL, created_at
    FROM chat_messages_old;

DROP TABLE chat_messages_old;
DROP TABLE chat_conversations_old;

CREATE INDEX IF NOT EXISTS chat_messages_conversation_idx
    ON chat_messages(conversation_id, created_at);
CREATE INDEX IF NOT EXISTS chat_conversations_operator_idx
    ON chat_conversations(operator_id, updated_at);
