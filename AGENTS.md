# Rules for agents working in this repository

- Read `docs/spec.md` first; it is the MVP's definition of done. `docs/platforms.md` holds the
  platform rules: never raise a platform's `max_mode`.
- Write English everywhere: code, comments, docs, commit messages and branch names. Russian goes
  only into the `_ru` texts of `package/plugin.toml`, the `ru` keys of views, the owner-facing
  texts the tools render (the «Ждёт вас» question and option texts in `src/gig.rs`, chosen by
  `context.lang`, and the `ru` day stat titles and evening line in `src/feed.rs`), and Russian-input
  test fixtures.
- No secrets and no personal data: no names, emails, phone numbers, addresses or account ids of
  real people. Every fixture is fictional.
- The program makes no network calls and no model calls, and reads nothing outside the package
  and its store. The assistant does all I/O and reports back through the tools.
- Never write code that sends anything to a real platform, bypasses a bot check, or drives a
  browser.
- Checks: `cargo fmt --all --check`, `cargo clippy --all-targets --locked -- -D warnings`,
  `cargo test --locked`, and `python3 ci/check_package.py`. CI runs them on every pull request.
  Do not run the full test suite on a shared host: push and read CI.
- Keep the C12 wire types in `src/wire.rs` in line with `contracts/c12-plugin.schema.json`. When
  the schema is re-vendored, note the Paseka commit in README.md.
