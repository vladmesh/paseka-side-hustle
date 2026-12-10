# Building a Paseka plugin from outside the Paseka repository: friction log

Written on 2026-12-05 while making this repository. Read against `pasekahq/paseka` main at
`021b72ba`: the first-party plugins `finances` and `nutrition`, `docs/plugins.md`, ADR-0126,
ADR-0129, ADR-0151, ADR-0154, `contracts/c12-plugin.schema.json`, the host
`crates/core/src/plugins` and the dashboard `crates/api/src/web/views.js`.

The goal was a personal plugin that lives in its own repository, the way a third-party author
would build one. The gaps below are open as issues in the Paseka product (`ulei`) in ummanu, except
where the table at the end says not filed yet. The issue refs are in that table.

## What was easy

- **The wire is tiny.** One JSON `Request` line goes in on stdin and one `Response` line comes
  out, with three ops (`call`, `migrate`, `seed`). The finances crate's `main.rs`, `lib.rs` and
  `store.rs` are a clean template: the skeleton here is about 300 lines.
- **The contract describes itself.** Every `$defs` entry in the C12 schema has a description;
  the schema answered most questions faster than the ADRs did.
- **«Ждёт вас» is one convention.** A `<name>_waiting` tool answers `{open: [...]}`, and the host
  collects it for the dashboard and the card.
- **The stores are SQLite, migrated from numbered SQL files.** There is nothing to learn.

## Gaps, by impact

### 1. No way to install a personal or third-party plugin (high)

- `paseka plugin` has only `list`, `enable` and `disable`.
- Packages arrive only with a release: ADR-0129 section 10, and ADR-0154 section 1 (one archive
  per first-party plugin).
- ADR-0154 section 4 says of a personal plugin: "still under discussion ... nothing about it is
  decided".
- The program is "found beside the host's own binary, never on `PATH`" (ADR-0129 section 5;
  `Manifest.program`). An outside plugin would have to copy its binary into Paseka's own install
  directory, which the next upgrade replaces.

So this plugin can be built and tested, but not installed without hand edits to the install.

**Ask:** `paseka plugin install <dir|archive>`. It would:

- copy the package to `plugins.dir`;
- take the program from the package, or from a per-plugin `bin/`, not from beside the host;
- record the sha256;
- show the rights at install, as ADR-0154 section 3 plans for the index.

### 2. No plugin SDK: the contract types are not published (high)

- `paseka-contracts`, which holds the generated C12 Rust types, is `publish = false` (the
  workspace `Cargo.toml`). An outside plugin cannot depend on it.
- The only route is a git dependency on the whole monorepo at a pinned commit.
- This repository hand-writes the part of the wire it uses (`src/wire.rs`) and vendors the schema
  (`contracts/c12-plugin.schema.json`). A hand-written copy drifts from the contract silently.
- The same applies to the C11 broker client that a plugin with `rights.network` must speak:
  `BrokerRequest` lines over a socket, with the connected TCP socket passed back by
  `SCM_RIGHTS`.

**Ask:** publish a small `paseka-plugin-sdk` crate. It would hold:

- the C12 types;
- the request loop;
- the store migrate and seed helpers that every first-party plugin copies;
- the broker client.

### 3. No validator for an author (medium)

- The manifest is read with Paseka's strict TOML subset (`paseka-toml-subset`, ADR-0119) and
  checked when the host enables the plugin. That only happens on a live install.
- There is no `paseka plugin check <dir>`.
- This repository wrote `ci/check_package.py`. It folds `_en`/`_ru` into `Text`, validates the
  manifest and the views against the vendored schema, resolves the tool pointers, and checks the
  host conventions that the schema does not state.

**Ask:** `paseka plugin check <dir>`, and a doc of the conventions. The check would:

- run the host's own parse and checks offline;
- print one line per problem;
- exit with a non-zero code on any problem.

### 4. A plugin name with a hyphen silently loses «Ждёт вас» (medium, a bug)

- `PluginName` allows `-` (`^[a-z][a-z0-9_-]{0,31}$`), but `ToolName` does not
  (`^[a-z][a-z0-9_]{0,63}$`).
- The host asks each plugin for `format!("{}_waiting", package.name())`
  (`crates/core/src/plugins/host/waiting.rs`, `ask_waiting`).
- A plugin named `side-hustle` cannot have a tool `side-hustle_waiting`. Its questions never reach
  «Ждёт вас», and nothing reports why. The tool-name convention `<plugin>_<operation>` breaks the
  same way.

This plugin is named `side_hustle` for that reason.

**Ask:** either forbid `-` in `PluginName`, or derive the tool prefix by mapping `-` to `_`. Also
refuse at enable a package whose name has no valid `<name>_waiting`.

### 5. The contract changes faster than an outside plugin can follow (medium)

- `contracts/c12-plugin.schema.json` changed in 20 commits between 2026-11-30 and 2026-12-05.
- C12 went from 0.1.0 to 0.3.1. 0.2.0 was breaking: `provides` and `consumes` became `reads` and
  `writes` "with no alias". 0.3.0 was breaking for user types `x.<author>.<type>`, which this
  plugin does not use, yet the host refuses its manifest with `contract = "0.2.0"` all the same.
- The host refuses another minor while the major is 0, so every 0.x minor bump refuses every
  outside plugin's manifest at once.
- The first-party plugins move with the contract in the same pull request. An outside plugin
  breaks at the next minor without notice: `contracts/CHANGELOG.md` is written in the same commit
  as the bump, and nothing reaches an outside author before it.
- A vendored copy of the schema cannot tell that it moved. Finding out takes a manual diff
  against Paseka main, and the host's accepted version is only in its source
  (`crates/core/src/plugins/manifest.rs`, `CONTRACT`).

**Ask:** pick one of:

- a compatibility window, so the host accepts the previous minor for N weeks;
- or freeze the part an ordinary product plugin uses (`Manifest` without `reads`/`writes`,
  `Request`, `Response`, `View`, `WaitingEntry`) as a stable 1.0 subset.

Changelog entries should also name what an outside plugin must change, and a minor bump should be
announced to outside authors before it merges.

### 6. The dashboard cannot show a link or copy a draft (high for this plugin)

- The component set is fixed (`ComponentType`).
- `list` renders `text`, `detail` and `share`, and `ledger` renders text and totals. Neither
  renders a URL as a link (`RENDERERS.list` and `RENDERERS.ledger` in `views.js`).
- `waiting` options are plain strings.

The heart of this plugin is "the gig waits for you with its link and draft". On the dashboard
that link is plain text, and the draft cannot be copied with one tap. The owner has to go to the
chat for both.

**Ask:**

- an optional `url` on list, ledger and waiting items, rendered as a link that opens a new tab;
- an optional `copy` text with a copy button.

### 7. A plugin cannot wake the assistant (high for any plugin whose answers need an action)

- When the owner taps «Send» under «Ждёт вас» on the web, the host calls the plugin's
  `write_tool`, and the plugin records the answer. Nothing tells the assistant to send now.
- `[[schedule]]` with `every` runs only the plugin's own tool with face `host`, and "tells the
  owner nothing".
- A `cron` reminder becomes a hive series. When nobody claims it, it messages the owner, so a
  frequent poll would spam him.
- Events go only to other plugins' `[[on]]` listeners.

So a confirmed send waits until the assistant next looks at the outbox, which here is the next
digest run: five hours later in the day, and up to fourteen hours overnight.

**Ask:** a host event delivered to the engine, for example `core.waiting_answered {plugin, id}`,
or a plugin event the engine subscribes to. The event wakes the assistant with the plugin's
skill, without a message to the owner.

### 8. No free-text setting (medium)

- `SettingType` is `int`, `decimal`, `bool`, `time`, `enum`, `range` or `set`.
- Scoring keywords, a cover-letter template, or a sender address cannot be owner settings.
- This plugin keeps keywords in its own table, seeded from `seed/keywords.json` and changed
  through a tool. They are invisible in Settings → Plugins.

**Ask:** a `text` setting type (one line, with a max length) and a `text_long` type (multi-line).

### 9. An outside plugin cannot run the host-level evals (medium)

- A package's `evals/` holds `scenario.toml` and fictional gold without `run.py`. The runner
  `paseka-evals` supplies the code.
- The mechanical assertions that need the host, `.toggle` and `.rights`, are Rust tests inside
  the monorepo (`crates/core/tests/plugins.rs`).
- An outside plugin's CI cannot start a host with its package and run them.

**Ask:** a host harness usable from another repository's CI, for example a released
`paseka-plugins` binary with a `test <package> <program>` mode, or a container image. It would run
`toggle`, `rights` and `zeros` against any package.

### 10. No author guide (low)

- `docs/plugins.md` is written for users.
- How to write a plugin is spread over ADR-0126, ADR-0129, ADR-0151, ADR-0160, ADR-0167, the C12
  schema and the code of the first-party plugins.

**Ask:** `docs/plugin-authoring.md`, covering:

- the package layout;
- the wire, with an example of each line;
- the host conventions (`<name>_waiting`, the evening schedule's `notify`, `Stat` null, keys
  the dashboard reads such as `items`, `text`, `detail`, `share`);
- rights;
- the evals;
- how to test without an install.

### 11. The contract does not say which settings a request carries (low)

- C12 `Request.settings` is "The owner's current settings, key to text". It does not say whether
  a setting the owner never changed is present.
- The host fills in every declared setting, the manifest's `default` included
  (`request_settings` in `crates/core/src/plugins/host.rs`). Only the code says so.
- An author who cannot read the host must guess whether a missing setting means its default (a
  silent fallback) or a broken request (a refusal). This plugin refuses it as `invalid`.

**Ask:** state in the schema that `settings` holds every `[[setting]]` of the manifest, the
default when the owner set none.

### 12. A «Ждёт вас» option has no stable key (low)

- `WaitingEntry.options` are strings "in the owner's language", and the dashboard answers with the
  string it showed (`{answer: {id, option}}` in `views.js`).
- The host asks the list in one language and the assistant may answer in another, so the plugin
  cannot know which text comes back. This plugin accepts each option in both languages and maps
  it to its action itself.
- A wording change of an option breaks the answers to questions asked before it.

**Ask:** an optional stable key per option (`{key, text}`), sent back as the answer.

### 13. A plugin name with an underscore breaks the scenario id grammar (low)

- ADR-0125 section 4 allows only lowercase letters, dots and hyphens in a scenario id, and
  section 6.10 makes a plugin's ids `plugin.<name>.<scenario>`.
- A plugin name has no hyphen (gap 4), so a two-word name takes an underscore, and its ids, such
  as `plugin.side_hustle.capture`, fall outside the grammar.
- No validator reads `scenario.toml` outside the monorepo, so the clash shows only when
  `paseka-evals` loads the package.

**Ask:** allow `_` in a scenario id, or derive the id segment from the name by mapping `_` to `-`.

## Issues in ummanu (product `ulei`)

| # | Gap | Priority | Issue |
|---|---|---|---|
| 1 | Install a personal or third-party plugin | P1 | `issue:03df00bb439897007e15` |
| 2 | Plugin SDK crate | P2 | `issue:52cc5d48c6cb03f28a3b` |
| 3 | `paseka plugin check` | P2 | `issue:ab7828be2281c1ba7b3a` |
| 4 | Hyphen in a plugin name breaks `<name>_waiting` | P2 | `issue:0b2f09f477f23e01d9d3` |
| 5 | C12 compatibility for outside plugins | P2 | `issue:d9bad2e93311328b363c` |
| 6 | Links and copy in view components | P1 | `issue:30461cf0b280039eb996` |
| 7 | Plugin → assistant wake-up | P1 | `issue:a7837e4928922876fd93` |
| 8 | Free-text setting type | P3 | `issue:6398cdf939f3a16791eb` |
| 9 | Host eval harness for outside plugins | P3 | `issue:5ce07c4b63f72d6a722c` |
| 10 | Plugin author guide | P3 | `issue:6d7d373d0db8969793b8` |
| 11 | Which settings a request carries | P3 | not filed yet |
| 12 | Stable keys for «Ждёт вас» options | P3 | not filed yet |
| 13 | Underscore in a plugin's scenario ids | P3 | not filed yet |
