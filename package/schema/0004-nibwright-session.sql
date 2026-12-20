-- The owner's Nibwright session: one token the owner's client seeds and each match page the fetch
-- opens rolls (docs/spec.md). It is never shown back.
CREATE TABLE nibwright_session (
    id       INTEGER PRIMARY KEY CHECK (id = 1),
    token    TEXT NOT NULL CHECK (token != ''),
    saved_at INTEGER NOT NULL
);
