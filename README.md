# paseka-side-hustle

A personal product plugin for [Paseka](https://github.com/pasekahq/paseka), the personal assistant
harness. It keeps **one feed of side gigs** from a few platforms. Each gig is found, scored and
given a draft reply. Then one of three things happens:

- the assistant sends the reply itself, where the platform's terms allow it;
- the gig waits for you with its link and draft;
- the gig is skipped.

Nothing is sent without your tap until you switch sending to immediate.

Status: **0.3.2.** The package speaks C12 1.1.0 (sub-tabs and the `cards` component), so it needs a
Paseka whose host speaks 1.1.0. Thirteen
tools: the feed (ingest, draft, outbox, mark, feed, day, waiting), the platform rules, the
owner's **platform cards** (status, profile, checks, blockers with due dates, rating, link;
urgent first, refusals in an archive), the program's **own fetch** every hour (the Himalayas
feed by cursor and the Freelancer.com and Nibwright (Upwork) alert mails, each gig with its
original text), a cheap **Nibwright source** for a 1-2 minute poll of Upwork alerts, the word
lists (keywords, banned words a draft may not hold, places), the EUR->USD rate and the owner's
Nibwright session that links Upwork gigs straight to upwork.com. The spec is
[docs/spec.md](docs/spec.md).

| Platform | Mode | Why |
|---|---|---|
| Himalayas | send after your tap (draft and link until its account is connected) | Its terms allow a Personal Agent (clause 30A); it has an apply-link tool in its MCP server |
| Freelancer.com, Upwork, PeoplePerHour, Truelancer | draft and link | Their terms forbid automated access; you apply by hand with the draft |
| Contra, Mercor, micro1, Proxify, Lemon.io, YunoJuno, Fiverr, Alignerr, Kaggle, Outlier, MentorCruise | notices only | No job feed to apply to, or the terms forbid any automated access |

Upwork jobs come from [Nibwright](https://nibwright.com) alert mails. The host's hourly job reads
them with the other mail; for minutes instead of an hour, a caller on the owner's host (not the
plugin: the host refuses a schedule under 15 minutes) sends every 1-2 minutes on the host's client
socket `plugins.sock` the line

```json
{"op":"call","plugin":"side_hustle","tool":"side_hustle_fetch","args":{"sources":["nibwright"]}}
```

A run with nothing new is one Google token refresh and one Gmail list. A run that adds gigs at or
above `min_score` wakes the assistant with one notify that lists the best of them.

Nibwright's mails link only to Nibwright's match pages. To link each new Upwork gig straight to its
job on upwork.com, the plugin opens the owner's match page with the owner's Nibwright session
(never Upwork itself). The owner's host seeds that session once: copy the value of the cookie
`__Secure-authjs.session-token` from a browser logged in to app.nibwright.com and send on
`plugins.sock` the line

```json
{"op":"call","plugin":"side_hustle","tool":"side_hustle_nibwright_session","args":{"token":"<cookie value>"}}
```

The tool is on the `client` face only, so the assistant never sees the token, and it answers only
`{"saved": true}`. Each page Nibwright serves rolls the session, and the plugin keeps the newest.
When Nibwright signs the session out, the plugin clears it, the fetch names the trouble
`nibwright_session`, and the gigs link to Nibwright until the session is seeded again;
`{"token": ""}` clears it by hand.

[docs/platforms.md](docs/platforms.md) has the clauses, and
[docs/plugin-dx-notes.md](docs/plugin-dx-notes.md) records what building a Paseka plugin outside
the Paseka repository was like.

## Layout

- `package/` is the C12 plugin package. It holds:
  - `plugin.toml`;
  - `schema/` (migrations and tool shapes);
  - `seed/` (the platform table and keywords);
  - `views/`, `skills/` and `evals/`.
- `src/` is the program `paseka-plugin-side-hustle`. It reads one C12 `Request` line on stdin and
  writes one `Response` line on stdout.
- `contracts/c12-plugin.schema.json` is the C12 1.1.0 schema, vendored from `pasekahq/paseka` at
  `555ff536` (pasekahq/paseka#772).
- `ci/check_package.py` checks the package against that schema and the host's conventions.
- `ci/assemble_package.sh` assembles the install archive from `package/` and the built program.
- `tools/digest_to_ingest.py` turns the job-pipeline digest's `items.jsonl` after a cursor into
  `side_hustle_ingest` calls; the assistant runs it after each digest run.

## Check

```sh
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
python3 ci/check_package.py
python3 -m unittest discover -s tools -p "test_*.py"
```

## Install

Paseka installs a plugin from a folder or an archive with `paseka plugin install <folder|archive>`
(pasekahq/paseka#658). Every CI run on `main` and on a pull request builds the package: the job
`release` uploads the artifact `side_hustle-package`, which holds

- `side_hustle-<version>.tar.gz`: one top directory `side_hustle/` with the files of `package/`
  and the program, built static for `x86_64-unknown-linux-musl`, at
  `side_hustle/bin/paseka-plugin-side-hustle`;
- `SHA256SUMS` for it.

On the Paseka host (x86_64 Linux):

```sh
gh run download <run-id> --repo vladmesh/paseka-side-hustle --name side_hustle-package
sha256sum -c SHA256SUMS
paseka plugin install side_hustle-0.3.2.tar.gz
paseka plugin enable side_hustle
```

The plugin is off until it is enabled. Its line in the evening summary appears once the core
setting `summary_time` is set.

## License

AGPL-3.0-only, the same as Paseka. See [LICENSE](LICENSE).
