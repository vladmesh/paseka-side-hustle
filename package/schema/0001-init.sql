-- The store of the side_hustle plugin (store.sqlite in the plugin's state directory).
-- One feed: a gig moves found -> scored -> drafted -> (confirm_send | outbox | waiting_owner)
-- -> sent | applied_by_owner | skipped | failed. Every change is a row of gig_event.

CREATE TABLE platform (
    key          TEXT PRIMARY KEY,                -- such as 'himalayas', 'freelancer_com'
    title        TEXT NOT NULL,
    mode         TEXT NOT NULL CHECK (mode IN ('auto_send', 'draft_and_link', 'notify_only')),
    max_mode     TEXT NOT NULL CHECK (max_mode IN ('auto_send', 'draft_and_link', 'notify_only')),
    channel      TEXT NOT NULL CHECK (channel IN ('himalayas_apply_link', 'email', 'none')),
    sources      TEXT NOT NULL,                   -- JSON array of digest `source` values
    tos_url      TEXT NOT NULL,
    tos_clause   TEXT NOT NULL,
    enabled      INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    origin       TEXT NOT NULL CHECK (origin IN ('seed', 'owner'))
);

CREATE TABLE gig (
    id            INTEGER PRIMARY KEY,
    platform      TEXT NOT NULL REFERENCES platform(key),
    external_id   TEXT NOT NULL,                  -- the digest item's `id`
    url           TEXT NOT NULL,
    title         TEXT NOT NULL,
    body          TEXT NOT NULL,
    budget_text   TEXT NOT NULL DEFAULT '',
    pay_kind      TEXT NOT NULL DEFAULT 'unknown' CHECK (pay_kind IN ('hourly', 'fixed', 'unknown')),
    pay_min_cents INTEGER,                        -- USD cents; NULL when unknown
    pay_max_cents INTEGER,
    posted_at     INTEGER,                        -- Unix seconds; NULL when unknown
    extra         TEXT NOT NULL DEFAULT '{}',     -- the digest item's `extra` object as given
    found_at      INTEGER NOT NULL,
    score         INTEGER,
    score_reasons TEXT NOT NULL DEFAULT '[]',     -- JSON array of short reasons
    state         TEXT NOT NULL CHECK (state IN ('found', 'scored', 'drafted', 'confirm_send',
                      'outbox', 'waiting_owner', 'sent', 'applied_by_owner', 'skipped', 'failed')),
    state_reason  TEXT NOT NULL DEFAULT '',
    sent_ref      TEXT,                           -- the channel's reference of the sent reply
    sent_day      TEXT,                           -- the logical day YYYY-MM-DD of the send
    UNIQUE (platform, external_id)
);

CREATE INDEX gig_state ON gig (state, found_at);
CREATE INDEX gig_sent_day ON gig (sent_day);

CREATE TABLE draft (
    gig_id     INTEGER NOT NULL REFERENCES gig(id),
    version    INTEGER NOT NULL,
    text       TEXT NOT NULL,
    author     TEXT NOT NULL CHECK (author IN ('agent', 'owner')),
    created_at INTEGER NOT NULL,
    PRIMARY KEY (gig_id, version)
);

CREATE TABLE gig_event (
    id         INTEGER PRIMARY KEY,
    gig_id     INTEGER NOT NULL REFERENCES gig(id),
    at         INTEGER NOT NULL,
    day        TEXT NOT NULL,                     -- the logical day YYYY-MM-DD of the change
    from_state TEXT,
    to_state   TEXT NOT NULL,
    why        TEXT NOT NULL DEFAULT ''
);

CREATE INDEX gig_event_day ON gig_event (day, to_state);

-- One row per side_hustle_ingest call: a day before the first one has no record of the feed.
CREATE TABLE ingest_run (
    id  INTEGER PRIMARY KEY,
    day TEXT NOT NULL,                            -- the logical day YYYY-MM-DD of the call
    at  INTEGER NOT NULL
);

CREATE TABLE waiting (
    id          INTEGER PRIMARY KEY,
    gig_id      INTEGER NOT NULL REFERENCES gig(id),
    -- The question and its options are written from the kind and the gig in the asked language.
    kind        TEXT NOT NULL CHECK (kind IN ('confirm_send', 'apply_by_hand')),
    created_at  INTEGER NOT NULL,
    answered_at INTEGER,
    answer      TEXT
);

CREATE INDEX waiting_open ON waiting (answered_at, created_at);

-- The owner's scoring words: a hit adds its weight. Seeded from seed/keywords.json once; C12 has
-- no free-text setting, so they live here and change through a tool, not Settings.
CREATE TABLE keyword (
    word   TEXT PRIMARY KEY,
    weight INTEGER NOT NULL
);
