-- 0.1.0: the owner's platform cards, the program's own fetch (Himalayas feed and job-alert
-- mail), banned words for drafts, the stored EUR->USD rate, and the rules of every platform the
-- owner has an account on, each mode no stronger than its terms allow (docs/platforms.md).

-- The sender domains whose job-alert mails the fetch reads for a platform, comma-separated; ''
-- reads none. Only a platform with a mail parser in the program (src/mail.rs) has one.
ALTER TABLE platform ADD COLUMN mail_from TEXT NOT NULL DEFAULT '';

UPDATE platform SET mail_from = 'freelancer.com' WHERE key = 'freelancer_com';

-- Himalayas allows a personal agent to apply (30A), but the assistant has no connected Himalayas
-- account yet: until the owner connects it, its gigs wait for the owner with link and draft.
UPDATE platform SET mode = 'draft_and_link' WHERE key = 'himalayas' AND mode = 'auto_send';

-- Every other platform of the owner. A platform whose terms forbid automated access to it, or
-- that has no job feed to apply to, is notify_only at most; a marketplace where the owner
-- applies by hand with the assistant's draft is draft_and_link at most (the assistant does not
-- touch the site).
INSERT INTO platform (key, title, mode, max_mode, channel, sources, tos_url, tos_clause, enabled, origin)
VALUES
    ('upwork', 'Upwork', 'draft_and_link', 'draft_and_link', 'none', '["mail:Upwork"]',
     'https://www.upwork.com/legal',
     'Acceptable Use Policy 3.5: no "robot, spider, scraper, or similar mechanisms on our site without written permission". The owner applies by hand.',
     1, 'seed'),
    ('peopleperhour', 'PeoplePerHour', 'draft_and_link', 'draft_and_link', 'none', '["mail:PeoplePerHour"]',
     'https://www.peopleperhour.com/static/terms-of-website-use',
     'Acceptable use: no auto-responder, no crawling, scraping or harvesting. The owner applies by hand.',
     1, 'seed'),
    ('truelancer', 'Truelancer', 'draft_and_link', 'draft_and_link', 'none', '["mail:Truelancer"]',
     'https://www.truelancer.com/legal/terms-service',
     '10.A: no device, software or routine (robots) that interferes with the Website. The owner applies by hand.',
     1, 'seed'),
    ('contra', 'Contra', 'notify_only', 'notify_only', 'none', '["mail:Contra"]',
     'https://contra.com/policies/terms',
     'General prohibitions: no engine, software, tool or agent (spiders, robots, crawlers) to access or search the Platform.',
     1, 'seed'),
    ('mercor', 'Mercor', 'notify_only', 'notify_only', 'none', '["mail:Mercor"]',
     'https://www.mercor.com/terms-of-service/',
     '2.2(b): no robot, scraper or other automated means beyond what a human produces in a browser. Offers come after the assessment.',
     1, 'seed'),
    ('micro1', 'micro1', 'notify_only', 'notify_only', 'none', '["mail:micro1"]',
     'https://www.micro1.ai/legal/terms-candidates',
     '5: no automated scripts, no crawling or scraping of the Platform.',
     1, 'seed'),
    ('proxify', 'Proxify', 'notify_only', 'notify_only', 'none', '["mail:Proxify"]',
     'https://proxify.io/',
     'No public terms found; the member agreement is signed at onboarding. Vetted placement, no job feed.',
     1, 'seed'),
    ('lemon_io', 'Lemon.io', 'notify_only', 'notify_only', 'none', '["mail:Lemon.io"]',
     'https://lemon.io/terms-of-use/',
     '20(K): no automated access "including use of AI agents, LLM-based tools, or automated decision-making systems".',
     1, 'seed'),
    ('yunojuno', 'YunoJuno', 'notify_only', 'notify_only', 'none', '["mail:YunoJuno"]',
     'https://app.yunojuno.com/terms-and-conditions/',
     '(e): no automated tool, robot, scraper or data mining tool to access the site.',
     1, 'seed'),
    ('fiverr', 'Fiverr', 'notify_only', 'notify_only', 'none', '["mail:Fiverr"]',
     'https://www.fiverr.com/legal-portal/legal-terms/terms-of-service',
     '8.8 (v), (viii): no bots, robots, spiders or crawlers. A gig marketplace: buyers come to the gig.',
     1, 'seed'),
    ('alignerr', 'Alignerr', 'notify_only', 'notify_only', 'none', '["mail:Alignerr"]',
     'https://www.alignerr.com/privacy',
     'Terms of Use: no auto-responder, no processes running while not logged in, no crawling or scraping.',
     1, 'seed'),
    ('kaggle', 'Kaggle', 'notify_only', 'notify_only', 'none', '["mail:Kaggle"]',
     'https://www.kaggle.com/terms',
     '4.3: no crawling, scraping or spidering. Competitions only through the official API; not a gig platform.',
     1, 'seed'),
    ('outlier', 'Outlier', 'notify_only', 'notify_only', 'none', '["mail:Outlier"]',
     'https://outlier.ai/legal/terms-of-use',
     'Community Guidelines: complete tasks yourself, without bots or scripts.',
     1, 'seed'),
    ('mentorcruise', 'MentorCruise', 'notify_only', 'notify_only', 'none', '["mail:MentorCruise"]',
     'https://mentorcruise.com/terms/',
     'Terms not readable (Cloudflare); a mentor marketplace without a job feed.',
     1, 'seed')
ON CONFLICT(key) DO NOTHING;

-- One card per platform the owner has an account on, written by the tool side_hustle_profiles
-- from the owner's own records (never seeded: the package holds no personal data). `checklist`
-- is a JSON array of {label, kind: profile|check, done: true|false|null, confirmed}; `blockers`
-- a JSON array of {what, action, url, due: YYYY-MM-DD|null, owner, confirmed}; `rating` one line.
CREATE TABLE profile (
    key            TEXT PRIMARY KEY,
    title          TEXT NOT NULL,
    url            TEXT NOT NULL DEFAULT '',
    status         TEXT NOT NULL CHECK (status IN ('active', 'in_progress', 'blocked', 'archived')),
    note           TEXT NOT NULL DEFAULT '',
    checklist      TEXT NOT NULL DEFAULT '[]',
    blockers       TEXT NOT NULL DEFAULT '[]',
    rating         TEXT NOT NULL DEFAULT '',
    archived_why   TEXT NOT NULL DEFAULT '',
    archived_until TEXT,                          -- YYYY-MM-DD the owner may apply again
    checked_at     TEXT NOT NULL DEFAULT '',      -- when the owner's records were checked
    updated_at     INTEGER NOT NULL
);

-- Words and phrases a draft must not hold (whole words, any case); a draft with one is refused.
CREATE TABLE banned (
    word TEXT PRIMARY KEY
);

INSERT INTO banned (word) VALUES ('author of'), ('merged pr'), ('merged prs'), ('merged pull requests');

-- The EUR->USD reference rate by day (USD per 1 EUR), as the owner's finances keep it (ECB).
CREATE TABLE rate (
    day       TEXT PRIMARY KEY,
    eur_usd   REAL NOT NULL CHECK (eur_usd > 0),
    source    TEXT NOT NULL,
    stored_at INTEGER NOT NULL
);

-- Where each fetch source stands: its cursor (Himalayas: the newest pubDate taken; mail: the
-- newest message time taken, Unix seconds), the last try and success, and the last trouble.
CREATE TABLE fetch_state (
    source   TEXT PRIMARY KEY CHECK (source IN ('himalayas', 'mail')),
    cursor   TEXT,
    tried_at INTEGER,
    ok_at    INTEGER,
    trouble  TEXT NOT NULL DEFAULT '',
    added    INTEGER NOT NULL DEFAULT 0
);

-- The mails already read, by Gmail message id.
CREATE TABLE mail_seen (
    id    TEXT PRIMARY KEY,
    at    INTEGER NOT NULL,
    items INTEGER NOT NULL
);

-- Places a Himalayas job may be restricted to and still be kept (any case, part of a name); none
-- keeps every job. A job with no restriction is always kept.
CREATE TABLE place (
    name TEXT PRIMARY KEY
);

INSERT INTO keyword (word, weight) VALUES
    ('chatbot', 2), ('ai integration', 3), ('ai automation', 2), ('llm integration', 3),
    ('ai agents', 3), ('gpt', 2), ('prompt engineering', 1), ('workflow automation', 1)
ON CONFLICT(word) DO NOTHING;
