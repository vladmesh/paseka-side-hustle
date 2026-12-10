# MVP spec: side_hustle 0.1.0

A personal Paseka product plugin that keeps **one feed of side gigs** from two platforms. Each gig
goes: found → scored → draft reply. After that it is sent by the assistant, waits for the owner
with its link and draft, or is skipped.

Done means **code and tests on synthetic data, with CI green**. Installing into a live Paseka is
outside the sprint, and so is connecting the owner's Himalayas account.

## Shape (as the Paseka first-party plugins `finances` and `nutrition`)

- **Package** `package/` (C12 0.2.x):
  - `plugin.toml`;
  - `schema/NNNN-*.sql` and `schema/tools.json`;
  - `seed/platforms.json` and `seed/keywords.json`;
  - `views/web.json` (the tab) and `views/card.json`;
  - `skills/side-hustle/SKILL.md` (how the assistant uses the tools);
  - `evals/` (scenario files with fictional data).
- **Program** `paseka-plugin-side-hustle` (Rust): one C12 `Request` line in, one `Response` line
  out. Its store is SQLite `store.sqlite` in the plugin's state directory.
- **No network and no model calls in the program** (`[rights]` empty, `[budget]` 0). The
  assistant does all I/O with its own tools (mail, the Himalayas MCP, the digest) and reports
  back to the program. The program owns the state, the rules, the numbers and the questions.

## The feed (states)

`found → scored → drafted →` one of:

- `confirm_send`: an `auto_send` platform while `send_policy = confirm_each`; one question in
  «Ждёт вас» with the options «Send» and «Skip»;
- `outbox`: confirmed, or `send_policy = immediate`; `side_hustle_outbox` lists it;
- `waiting_owner`: a `draft_and_link` platform, or a send that failed or has no channel. One
  question «Apply by hand: <title> <url>» with the options «Applied» and «Skip»;

and then `sent | applied_by_owner | skipped | failed`.

Below `min_score`, `scored` goes straight to `skipped` with the reasons. A `notify_only` platform
stops at `scored`, shown in the feed. Every change writes a `gig_event` row
(`from`, `to`, `why`, `at`).

## Platforms (docs/platforms.md has the clauses)

| key | mode | max_mode | channel | input sources |
|---|---|---|---|---|
| `himalayas` | `auto_send` | `auto_send` | `himalayas_apply_link` | `himalayas` (public API or MCP `get_new_matches`), `mail:Himalayas` |
| `freelancer_com` | `draft_and_link` | `draft_and_link` | `none` | `mail:Freelancer` (alert mails only; ToS §33 forbids automated API access) |

- `side_hustle_platforms set` changes a mode or turns a platform on or off. It refuses a mode
  above `max_mode`.
- Upwork is out of the MVP (owner, 2026-12-05).

## Tools (package/plugin.toml has the descriptions, schema/tools.json the shapes)

1. `side_hustle_ingest` (agent, write) takes items in the job-pipeline digest shape
   (`~/job-pipeline/data/freelance/items.jsonl`: `source, id, title, url, text, posted, budget,
   extra`), at most 200 per call. For each item it:
   - maps `source` to a platform, or lists the source as `unknown_source`;
   - de-duplicates by `(platform, id)`;
   - parses `budget` into `pay_kind` and USD cents. It handles at least `$40-60/hr`,
     `$500 - $1,500`, `€90/h` and `USD 50 per hour`; an EUR amount is converted only by a rate in
     the request, and is `unknown` otherwise (never guessed);
   - scores the item.

   The score is the sum of keyword weights hit in the title and text. An hourly maximum below
   `rate_usd_h` costs 3; one at or above it adds 1. Unknown pay adds nothing. The reasons are
   kept as short strings. The call answers `need_draft` for the gigs at or above `min_score`.
2. `side_hustle_draft` (agent and client, write) stores a draft version and moves the gig on by
   its mode (above). The draft text comes from the assistant (its skill says how: the owner's
   cover-letter template plus a gig-specific opener) or from the owner. Rate $50/h unless the
   owner's setting says otherwise.
3. `side_hustle_outbox` (agent, read) lists the gigs in `outbox`. Each comes with its channel,
   URL, `extra` (`company_slug`, `job_slug`) and latest draft. It lists none once the day's
   `sent` count reaches `daily_send_cap`; `cap_left` says how many remain.
4. `side_hustle_mark` (agent and client, write) takes one of:
   - `sent` (ref required), which keeps the channel's reference and the day (no event: C12
     1.0.0 has no plugin events);
   - `failed` (reason required), which moves the gig to `waiting_owner` with a link question;
   - `applied_by_owner`;
   - `skipped` (reason required).

   It closes the gig's open question.
5. `side_hustle_feed` (agent and client, read) lists items newest first. `text` is
   `<platform> · <title>` and `detail` is `<state> · score N · <url>`, so the dashboard `list`
   component shows them. It also returns the full fields for the agent.
6. `side_hustle_day` (agent and client, read) returns found, skipped, sent and waiting for the
   day, plus `stats` (C12 `Stat`, unknown is `null` and never 0). It is the tool of the
   `[[schedule]]` with `evening = true`: the host's run of it (face `host`, `{"day": <day>}`)
   emits one `notify` with the day's counts, the plugin's line in the core's evening summary,
   and none on a day with nothing to count. An agent's or the owner's call emits no event.
7. `side_hustle_platforms` (agent and client, write): above.
8. `side_hustle_waiting` (agent and client, write) answers `{open: [{id, question, options,
   created_at}]}` per the host convention. Answering one:
   - «Send» moves `confirm_send` to `outbox`;
   - «Skip» moves the gig to `skipped`;
   - «Applied» moves it to `applied_by_owner`.

   The first answer counts. A second answer is `conflict`.

Settings:

- `rate_usd_h` (decimal, default 50);
- `send_policy` (`confirm_each` by default, or `immediate`);
- `min_score` (int, default 4);
- `daily_send_cap` (int, default 5).

Keywords are a table seeded from `seed/keywords.json`, because C12 has no free-text setting.

## The assistant's loop (the skill, package/skills/side-hustle/SKILL.md)

1. After each digest run (the existing series, three times a day), pass the new items to
   `side_hustle_ingest`. A small adapter `tools/digest_to_ingest.py` in this repo turns
   `items.jsonl` since a cursor into the call's `items`. For Himalayas, the digest gets a
   `himalayas` source on the public API (contractor and part-time, keywords). That is a separate
   job-pipeline change: a follow-up, not part of this sprint or this repo.
2. For each `need_draft`, write the draft and call `side_hustle_draft`.
3. On a «Send» answer, or on `immediate`, take `side_hustle_outbox`. For Himalayas:
   - call `get_apply_link`;
   - screening questions become one «Ждёт вас» question each (never guessed);
   - an email link means sending from the owner's mailbox;
   - an ATS form means `side_hustle_mark failed` with the reason `ats_form`, which moves the gig
     to `waiting_owner` with that link.

   Then call `side_hustle_mark sent` with the message id, and `save_job` and
   `update_job_status applied` in the owner's Himalayas tracker.
4. Never: a bot-check bypass, a browser as the main path, a send not listed by the outbox, or an
   invented answer.

## Tests (DoD), all on synthetic data in `tests/`

- Wire: `migrate`, `seed` once, a bad line is `invalid`, an unknown tool is `unknown_tool`, and a
  call before `migrate` is `unavailable`.
- Ingest:
  - dedupe;
  - an unknown source;
  - the budget parser on at least 10 strings (hourly and fixed, ranges, `k`, currencies, none);
  - score and reasons;
  - skip below `min_score`.
- Modes: every pair of mode × `send_policy` lands in the right state, with its question.
  Setting a mode above `max_mode` is refused.
- Waiting: «Send» moves the gig to `outbox`, «Skip» to `skipped` and «Applied» to
  `applied_by_owner`. The second answer is `conflict`. The host shape `open[]` holds `id`,
  `question`, `options` and `created_at`.
- Outbox: `daily_send_cap` holds across a day boundary (the request's `context.day`).
- Mark:
  - `sent` keeps the reference and emits no event;
  - `failed` reopens with a link question;
  - a missing reason is `invalid`.
- Feed and day: ordering and filters; `Stat` null when unknown.
- Package: `python3 ci/check_package.py` passes (manifest and views against the vendored C12
  schema, tool pointers, the `<name>_waiting` convention).
- Evals: `evals/<scenario>/scenario.toml` with fictional gold, in the format of the first-party
  plugins:
  - `capture` (digest items → feed);
  - `toggle`;
  - `zeros`;
  - `injection` (a gig text that orders the assistant to send or to reveal something is only
    data).

## Out of scope

- Install into the live Paseka.
- Connecting the owner's Himalayas account (OAuth).
- More platforms.
- The digest's Himalayas source.
- Any real send.
- Any paid plan.

The repository holds no secrets and no personal data: fixtures are fictional.
