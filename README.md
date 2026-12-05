# paseka-side-hustle

A personal product plugin for [Paseka](https://github.com/pasekahq/paseka), the personal assistant
harness. It keeps **one feed of side gigs** from a few platforms. Each gig is found, scored and
given a draft reply. Then one of three things happens:

- the assistant sends the reply itself, where the platform's terms allow it;
- the gig waits for you with its link and draft;
- the gig is skipped.

Nothing is sent without your tap until you switch sending to immediate.

Status: **0.0.1, in progress.** The package, the store's schema and seed, the program's `migrate`
and `seed`, all eight tools, the assistant's skill and the evals are in place. The spec is
[docs/spec.md](docs/spec.md).

| Platform | Mode | Why |
|---|---|---|
| Himalayas | send after your tap | Its terms allow a Personal Agent (clause 30A); it has an apply-link tool in its MCP server |
| Freelancer.com | draft and link | Its terms forbid automated access, the API included (clause 33) |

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
- `contracts/c12-plugin.schema.json` is the C12 schema, vendored from `pasekahq/paseka` at
  `021b72ba`.
- `ci/check_package.py` checks the package against that schema and the host's conventions.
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

Paseka has no install path for a plugin outside its release yet; see gap 1 of the DX notes. Until
it has one, this plugin is not installed anywhere.

## License

AGPL-3.0-only, the same as Paseka. See [LICENSE](LICENSE).
