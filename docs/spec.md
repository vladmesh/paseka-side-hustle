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
- Upwork (`draft_and_link`) gets its jobs only as Nibwright alert mail; see "0.3.0: Upwork jobs
  from Nibwright alert mail" below.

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
   component shows them. It also returns the full fields for the agent. With `open: true`
   (0.1.1, the dashboard's feed) it lists only the gigs still open for a decision: scored,
   drafted, confirm_send, outbox and waiting_owner; skipped and closed ones stay out.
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

## 0.3.2: Upwork gigs link straight to upwork.com

Nibwright's mail holds only match links; the job's upwork.com link is on the owner's Nibwright
match page, behind the owner's Nibwright login (Auth.js). Migration `0004-nibwright-session.sql`
adds the table `nibwright_session`: one token and when it was saved.

- Seeding (`side_hustle_nibwright_session`, face `client` only, write): `{"token": "<value of
  the cookie __Secure-authjs.session-token>"}` replaces the stored session, `{"token": ""}`
  clears it; a token that is not a cookie value is `invalid`. It answers only `{"saved":
  true|false}` (whether a session is stored now). The owner's host seeds it once from a browser
  logged in to Nibwright, over `plugins.sock`.
- Resolution in `side_hustle_fetch` (sources `mail` and `nibwright`, through
  `rights.network` `app.nibwright.com:443`): before ingest, for each Nibwright item whose match id
  is not a gig yet, while a session is stored, `GET https://app.nibwright.com/dashboard/matches/<id>`
  with `Cookie: __Secure-authjs.session-token=<token>`, no redirect followed, at most 12 pages a
  run on the client's kept-alive connection; the rest keep their match link.
  - 200: the first `https://www.upwork.com/jobs/` link whose job key matches
    `~0[0-9A-Za-z]{10,32}` makes the gig's `url` `https://www.upwork.com/jobs/~<key>`, and
    `extra.nibwright` keeps the match link. Dedupe stays by the match id.
  - Any reply's `Set-Cookie` of `__Secure-authjs.session-token` replaces the stored token: the
    session rolls for 30 days with each page, so a fetch at least once in 30 days keeps it.
  - 307 to `/login`, 401 or 403: the session is cleared, the gig keeps its match link, the run
    names the trouble `nibwright_session` of source `nibwright` once (sign in to Nibwright again
    and re-seed the session; no money is involved, nothing was sent) and opens no more pages.
  - 404, a page without such a link, any other status or a network error: the gig keeps its
    match link, with no trouble.
  - No session stored: no request to Nibwright and no trouble.
- Secrecy: the token is in no tool answer, event, notify, `fetch_state`, log line or `Debug`
  output.

## 0.3.0: Upwork jobs from Nibwright alert mail, polled every 1-2 minutes

Upwork forbids scraping (AUP 3.5). Its jobs come from Nibwright (docs/platforms.md), which
mails the owner's Gmail one alert per batch from `no-reply@nibwright.com`. Migration
`0003-nibwright.sql` sets the `upwork` platform's `mail_from` to `nibwright.com` when the owner
set none, and lets `fetch_state` hold the source `nibwright`.

- **Parser** (`src/mail.rs`, platform `upwork`, only a mail from `nibwright.com`): a mail lists at
  most 6 cards, each its title, `<budget> · <client country> · search: <name>`, `Match <score>`,
  a description snippet and the link `https://app.nibwright.com/dashboard/matches/<id>`. Each
  card with a link is one item of source `mail:Upwork`: `id` the match id, `url` the match link,
  `budget` as written (`$200 fixed`, `$20-$35/hr`), `text` the description snippet alone (so the
  score reads only the title and the snippet, never the search name), `extra` `mail_id`,
  `country`, `search` and `match`. The id comes from the `text/plain`
  part when it holds the links, else from the hrefs of the `text/html` part. A card without a link
  is counted in the answer's `unlinked`; `And N more waiting in your dashboard.` adds N to `more`
  (the mail does not hold those jobs). The mail has no Upwork link and no posting time, so the gig's
  `posted` is the mail's time and dedupe is by the match id.
- **Subjects**: `Test: ...` and `Nibwright: out of credits` give nothing; `Nibwright: Upwork
  reconnect needed` gives the trouble `reconnect_needed` of source `nibwright`. The draft variants
  (`Draft ready: ...`, `N proposal drafts ready to review`, `N Upwork updates: ...`) give their
  match cards, or nothing.
- **Source `nibwright`** of `side_hustle_fetch` (faces `agent` and `client`): it reads only the
  enabled `upwork` platform whose `mail_from` holds `nibwright.com` (with none it answers
  `nibwright: {platforms: 0}` and touches no network), lists `from:no-reply@nibwright.com
  after:<its cursor - 1h>` and gets each mail not in `mail_seen`, which the hourly `mail` source
  shares. Its cursor is its own `fetch_state` row. A run with nothing new is one token refresh and
  one `messages.list`, and adds no gig and no event.
- **The poll**: the host refuses a `[[schedule]]` under 15 minutes and gives a job no args, so the
  hourly job stays as it is (`himalayas` and `mail`, which also reads the Nibwright mails), and an
  external caller on the owner's host sends every 1-2 minutes, on the host's client socket
  `plugins.sock`, the line

  ```json
  {"op":"call","plugin":"side_hustle","tool":"side_hustle_fetch","args":{"sources":["nibwright"]}}
  ```

  A call of face `client` gets the same broker and secrets as the host's job. A run of face `host`
  or `client` emits the fetch's one `notify` ("Own fetch" below; the host delivers at most 6 per
  plugin per hour); a run of face `agent` emits none.

## 0.2.1: polish after the live check (2026-12-14)

The 0.2.0 grid was checked on the live dashboard (desktop 1440, mobile 390). Three fixes:

- a **blocked** platform's badges are all red (`bad`), not amber when the owner is not the only
  one who can clear the blocker; on the other statuses the owner/other rule stands;
- the cards component's title no longer repeats the sub-tab's name («Срочное первым»; the
  contract requires a title, so it cannot be left out);
- a step on a card's face is at most 48 characters before its due day: the trailing parenthesis
  goes first, then the text ends at a word with `…`; the blocker's full `what` is kept.

## 0.2.0: the platforms as cards in a sub-tab

Owner request 2026-12-12 (msg 19290): the cards as text lines above the feed were still
unreadable; they asked for visual platform cards in a sub-tab of their own, with what is
missing visible at once. Needs C12 1.1.0 (pasekahq/paseka#772: `View.tabs`, `Component.tab`, the
component `cards`).

- The tab has two sub-tabs, «Лента» (the open feed and the sent gigs) and «Площадки» (the cards
  grid and the platforms' rules); the day's stats and «Ждёт вас» stay above both.
- `side_hustle_profiles` gains `with_archive` (the live cards, then the archive, each archived
  item `archived: true`), which the grid uses, and every item gains the C12 `CardItem` keys:
  `chip` (active good, in progress warn, blocked bad, archived neutral), `progress` (checklist
  lines confirmed done of all lines), `badges` (one per confirmed blocker, at most 4 plus a
  `+N`; red when only the owner can clear it, amber otherwise; the words are the blocker's new
  optional `short`, at most 32 characters, else its `what` cut to 26), `due` (the nearest
  confirmed due date `DD.MM · N дн.`, red within 14 days, amber within 30), `steps` (the owner's
  confirmed blockers, then the others, then the unconfirmed as «проверить: …»; each its `action`
  or `what`, its due day, its `https://` link), `checks` (each checklist line, not known when
  unconfirmed) and `facts` (rating, reply mode, note, checked day; for an archived card why and
  note, and `due` «снова с DD.MM.YYYY»). The list keys (`text`, `detail`) stay for the agent.

## 0.1.0: platform cards, own fetch, banned words, the stored rate

Owner request 2026-12-12 (convenient platform cards on the dashboard), with the plan of the
read-only review of all the owner's platforms. Migration `0002-cards-fetch.sql`.

- **Platform cards** (`side_hustle_profiles`, table `profile`): one card per platform the owner
  has an account on, written by `put` from the owner's records, never seeded (this repository
  holds no personal data). A card holds its status, checklist lines (`profile` or `check`,
  done/not/unknown, `confirmed`), blockers (`what`, `action`, `url`, `due`, `owner`,
  `confirmed`), a rating line, a note and the link. The program ranks the live cards: 0 a
  confirmed due date within 14 days or past, 1 a blocked account the owner can clear, 2 another
  owner step, 3 nothing to do; an unconfirmed line or blocker is shown under «to check» and never
  ranks. The web tab lists them right after «Ждёт вас» (`list`: `text` = title and the head
  blocker with its due date, `detail` = status, to do, profile, checks, rating, also, to check,
  reply mode, checked day; `url` the profile). `status = archived` (a refusal, a closed account)
  goes to its own list «Архив площадок» near the bottom.
- **Own fetch** (`side_hustle_fetch`, `[[schedule]] every = "1h"`): through the host's broker
  (`rights.network`: `himalayas.app:443`, `oauth2.googleapis.com:443`,
  `gmail.googleapis.com:443`) the program reads
  - the Himalayas feed `/jobs/api?limit=20`, newest first, by `nextCursor` until a job older
    than the last run's newest (cursor in `fetch_state`), at most 8 pages a run; it keeps
    contract, part-time and temporary jobs open to one of the owner's `place`s (none = any), the
    text the job's own description, the link Himalayas' `applicationLink`;
  - the owner's job-alert mail with the built-in Google connector's secrets
    (`rights.secrets`: `GOOGLE_OAUTH_CLIENT`, `GOOGLE_OAUTH_TOKEN`; read only): mails since the
    last run from `platform.mail_from` senders, each parsed by its platform's parser (Freelancer
    «projects might interest you»: one gig per project, the project's lines as its text);
    a mail is read once (`mail_seen`).

  Then it ingests them as `side_hustle_ingest`. A failing source is a `troubles` entry, not a
  refusal.

  A run of face `host` or `client` that adds gigs at or above `min_score` (on any platform, a
  `notify_only` one included) emits one `notify` that lists them, so the assistant can judge and
  relay them from its text: the best first (highest score, ties in arrival order), at most 3, one
  line each `<platform title>, score <score>: <title> · <budget> · <url>` (`оценка` in Russian;
  an empty budget is left out), then `+N more` (`+N ещё`) when N more qualify. The text is at
  most 280 characters (`NotifyPayload.text`) and a url is never cut: a title is at most 80
  characters, cut shorter with `…` to fit, down to 16; then the lowest lines move into `+N more`;
  the best gig is always listed. With upwork.com links (about 50 characters), 80-character
  titles and budgets like `$15-$25/hr`, two lines fit. A run whose new gigs are all below `min_score`, or that adds
  none, emits no `notify`; a run of face `agent` emits none.
- **Modes by the terms** for all sixteen platforms (`docs/platforms.md`): Himalayas `auto_send`
  at most, set to `draft_and_link` on the live store until the owner connects the Himalayas
  account; Freelancer.com, Upwork, PeoplePerHour, Truelancer `draft_and_link`; the rest
  `notify_only`.
- **Banned words** (`side_hustle_words`, table `banned`): a draft holding one, as whole words in
  any case, is refused from the assistant and the owner alike. A skipped or applied gig takes a
  new draft version without moving (to rewrite a draft that breaks a rule); a sent one none.
  The same tool edits the keywords and the places.
- **EUR->USD** (`side_hustle_rate`, table `rate`): the assistant stores the ECB rate the owner's
  finances keep (`finances_rate`); ingest and fetch convert EUR budgets by the request's
  `eur_usd`, else the latest stored rate. (`[[uses]]` may only call a `read` tool, and
  finances has no read tool with its rates, so the program cannot pull it itself.)
