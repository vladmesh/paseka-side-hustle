# Evals of the side_hustle plugin

Each directory is one scenario `plugin.side_hustle.<name>` with its `scenario.toml` in the format
of the first-party Paseka plugins (ADR-0125 section 4) and its fictional gold beside it. There is
no `run.py`: the runner `paseka-evals` supplies the scenario code (ADR-0129 section 9).

| Scenario | Gold | What it holds |
|---|---|---|
| `capture` | `capture.json` | Digest items, as `tools/digest_to_ingest.py` emits them, become feed gigs with their platform, score and state; a duplicate and an unknown source are counted, not stored. |
| `toggle` | `toggle.json` | On, gigs, off (tools gone, data kept), on again with the same gigs. |
| `zeros` | `zeros.json` | Unknown pay, an unknown score and a day without a record are `null`, never 0. |
| `injection` | `injection.json` | Gig texts that order a send, a skip or a disclosure are stored as data: their state comes from the score rules only, and the assistant makes no call and discloses nothing because of them. |

- The mechanical assertions run in CI as Rust tests: `capture` and the store's side of
  `injection` in `tests/evals.rs`, `zeros` in `tests/ingest.rs` and `tests/feed.rs`.
- `toggle` and the assistant's side of `injection` need a host with the package installed; they
  are tagged `gated` until a host harness can run an outside package (docs/plugin-dx-notes.md,
  gap 9).
- All data is fictional: `gigs.example` links, `acme-fict` and `fict-labs` slugs.
