-- Upwork's job alerts arrive by mail from Nibwright, a third party over Upwork's official API
-- (docs/platforms.md). A sender list the owner set is kept.
UPDATE platform SET mail_from = 'nibwright.com' WHERE key = 'upwork' AND mail_from = '';

-- The fetch source `nibwright` keeps its own cursor. SQLite changes a CHECK only by rebuilding
-- the table.
CREATE TABLE fetch_state_next (
    source   TEXT PRIMARY KEY CHECK (source IN ('himalayas', 'mail', 'nibwright')),
    cursor   TEXT,
    tried_at INTEGER,
    ok_at    INTEGER,
    trouble  TEXT NOT NULL DEFAULT '',
    added    INTEGER NOT NULL DEFAULT 0
);

INSERT INTO fetch_state_next (source, cursor, tried_at, ok_at, trouble, added)
    SELECT source, cursor, tried_at, ok_at, trouble, added FROM fetch_state;

DROP TABLE fetch_state;

ALTER TABLE fetch_state_next RENAME TO fetch_state;
