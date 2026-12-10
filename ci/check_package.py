#!/usr/bin/env python3
"""Check the plugin package against the vendored C12 schema, outside a Paseka install.

Paseka has no `paseka plugin check` for an author (docs/plugin-dx-notes.md, gap 3), so this
script does what the host does at enable time, as far as it can be read from the contract:

- package/plugin.toml read with tomllib (a superset of Paseka's strict TOML subset), refused when
  it holds a key C12 1.0.0 removed (with the host's line naming its replacement), its
  `<key>_en`/`<key>_ru` pairs folded into C12 `Text` objects, validated as `$defs/Manifest`;
- `contract` is one the host of C12 1.0.0 accepts, and the host's load checks of
  `Package::read` (crates/core/src/plugins/manifest.rs): tool names unique, `[goals]` and the
  `evening = true` schedule name a `read` tool, a job names a `write` tool every 15m or more;
- every tool's `input`/`output` pointer resolves in the package, and the input is a JSON Schema;
- every view in package/views validates as `$defs/View` and names only the plugin's tools;
- the host conventions that the schema does not state: tool names start with `<name>_`, a
  `<name>_waiting` tool exists for «Ждёт вас», and the plugin name has no hyphen (the host
  builds `<name>_waiting`, and a tool name allows no hyphen);
- the seed files parse and every seeded platform mode is within its `max_mode`.

Usage: python3 ci/check_package.py [package_dir] [schema_file]; exit 0 = pass.
"""

import json
import sys
import tomllib
from pathlib import Path

from jsonschema import Draft202012Validator

ROOT = Path(__file__).resolve().parent.parent
PACKAGE = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "package"
SCHEMA = Path(sys.argv[2]) if len(sys.argv) > 2 else ROOT / "contracts" / "c12-plugin.schema.json"

MODES = ["notify_only", "draft_and_link", "auto_send"]

# The C12 version of the vendored schema (pasekahq/paseka crates/core/src/plugins/manifest.rs
# `CONTRACT`): the host accepts its own major at a minor up to its own.
CONTRACT = (1, 0)

# The keys C12 1.0.0 removed, each with the line the host refuses it with in any contract version
# (crates/core/src/plugins/manifest.rs `REMOVED`). `None` is the table itself.
REMOVED = [
    ("budget", None, "`[budget]` is removed in C12 1.0; delete it"),
    ("input", None, "`[[input]]` is removed in C12 1.0; describe inputs in the tool descriptions"),
    ("uses", "events", "`[[uses]] events` went with `[[on]]`; delete it"),
    ("evening", None, "`[evening]` is removed in C12 1.0; use a `[[schedule]]` with `evening = true` "
     "naming a read tool whose run emits one `notify`"),
    ("prompt", None, "`[[prompt]]` is removed in C12 1.0; use a `[[setting]]` of type `text_long`"),
    ("event", None, "`[[event]]` is removed in C12 1.0; use an own type `x.<author>.<type>` written by "
     "one package and read with `[[reads]]`, its change event `data.<type>`"),
    ("on", None, "`[[on]]` is removed in C12 1.0; read an own type's change event `data.<type>` with "
     "`[[reads]]`"),
]

# The keys an `evening = true` schedule does not take (`check_evening`).
NOT_EVENING = ["cron", "every", "at_setting", "day_setting", "days", "text"]


def fold_texts(table):
    """Turns `<key>_en`/`<key>_ru` into `<key>: {en, ru}` in one table (not nested)."""
    out = {}
    for key, value in table.items():
        for lang in ("en", "ru"):
            suffix = "_" + lang
            if key.endswith(suffix):
                out.setdefault(key[: -len(suffix)], {})[lang] = value
                break
        else:
            out[key] = value
    return out


def manifest_of(raw):
    manifest = fold_texts({k: v for k, v in raw.items() if not isinstance(v, (dict, list))})
    for key, value in raw.items():
        if isinstance(value, dict):
            manifest[key] = fold_texts(value)
        elif isinstance(value, list) and value and isinstance(value[0], dict):
            manifest[key] = [fold_texts(item) for item in value]
        elif isinstance(value, list):
            manifest[key] = value
    return manifest


def removed_keys(raw):
    """The host's line for each key C12 removed that `raw` holds."""
    lines = []
    for table, key, line in REMOVED:
        value = raw.get(table)
        if value is None:
            continue
        rows = value if isinstance(value, list) else [value]
        if key is None or any(isinstance(row, dict) and key in row for row in rows):
            lines.append(line)
    return lines


def contract_ok(text):
    parts = str(text).split(".")
    if len(parts) != 3 or not all(p.isdigit() for p in parts):
        return False
    major, minor = int(parts[0]), int(parts[1])
    return major == CONTRACT[0] and minor <= CONTRACT[1]


def every_seconds(text):
    units = {"m": 60, "h": 3600, "d": 86400}
    if not text or text[-1] not in units or not text[:-1].isdigit() or int(text[:-1]) == 0:
        return None
    return int(text[:-1]) * units[text[-1]]


def check_schedules(manifest, tools):
    """The host's checks of `[[schedule]]` this package can meet: the evening one and jobs."""
    errors = []
    evening = []
    for schedule in manifest.get("schedule", []):
        sid = schedule.get("id")
        tool = schedule.get("tool")
        if schedule.get("evening") is True:
            evening.append(sid)
            if manifest.get("class") == "connector":
                errors.append(f"schedule {sid}: a connector has no evening schedule")
            for key in NOT_EVENING:
                if key in schedule:
                    errors.append(f"schedule {sid}: an evening schedule takes no {key}")
            if tool is None:
                errors.append(f"schedule {sid}: an evening schedule names its read tool in tool")
            elif tools.get(tool, {}).get("kind") != "read":
                errors.append(f"schedule {sid}: evening tool {tool} is not a read tool of the plugin")
            continue
        job = tool is not None and not any(k in schedule for k in ("cron", "at_setting", "text"))
        if job and "every" in schedule:
            seconds = every_seconds(schedule["every"])
            if seconds is None or seconds < 900:
                errors.append(f"schedule {sid}: every {schedule['every']!r} is not an interval of at least 15m")
            if tools.get(tool, {}).get("kind") != "write":
                errors.append(f"schedule {sid}: tool {tool} is not a write tool of the plugin")
    if len(evening) > 1:
        errors.append(f"schedule {evening[1]}: a plugin has one evening schedule, and {evening[0]} is one")
    return errors


def resolve(pointer_ref):
    file_part, _, pointer = pointer_ref.partition("#")
    node = json.loads((PACKAGE / file_part).read_text(encoding="utf-8"))
    for part in [p for p in pointer.split("/") if p]:
        node = node[part]
    return node


def main():
    errors = []
    schema = json.loads(SCHEMA.read_text(encoding="utf-8"))

    def validator(definition):
        return Draft202012Validator({"$defs": schema["$defs"], "$ref": f"#/$defs/{definition}"})

    raw = tomllib.loads((PACKAGE / "plugin.toml").read_text(encoding="utf-8"))
    errors.extend(f"plugin.toml: {line}" for line in removed_keys(raw))
    manifest = manifest_of(raw)
    for e in validator("Manifest").iter_errors(manifest):
        errors.append(f"plugin.toml: {'/'.join(map(str, e.absolute_path))}: {e.message}")

    name = manifest.get("name", "")
    if "-" in name:
        errors.append(f"plugin name {name!r} has a hyphen: the host's `<name>_waiting` would not be a tool name")
    if not contract_ok(manifest.get("contract", "")):
        errors.append(f"contract {manifest.get('contract')} is not supported by C12 {CONTRACT[0]}.{CONTRACT[1]}")
    tool_list = manifest.get("tool", [])
    tools = {t["name"]: t for t in tool_list}
    if len(tools) != len(tool_list):
        errors.append("a tool name is declared twice")
    goals = manifest.get("goals", {}).get("tool")
    if goals and tools.get(goals, {}).get("kind") != "read":
        errors.append(f"[goals] tool {goals} is not a read tool of the plugin")
    errors.extend(check_schedules(manifest, tools))
    for tool_name, tool in tools.items():
        if not tool_name.startswith(name + "_"):
            errors.append(f"tool {tool_name}: does not start with {name}_")
        for key in ("input", "output"):
            if key in tool:
                try:
                    node = resolve(tool[key])
                except (OSError, KeyError, json.JSONDecodeError) as e:
                    errors.append(f"tool {tool_name}: {key} {tool[key]}: {e!r}")
                    continue
                if key == "input":
                    try:
                        Draft202012Validator.check_schema(node)
                    except Exception as e:  # noqa: BLE001 - report any schema error as one line
                        errors.append(f"tool {tool_name}: input is not a JSON Schema: {e}")
    if f"{name}_waiting" not in tools:
        errors.append(f"no {name}_waiting tool: questions would never reach «Ждёт вас»")

    for view_file in sorted((PACKAGE / "views").glob("*.json")):
        view = json.loads(view_file.read_text(encoding="utf-8"))
        for e in validator("View").iter_errors(view):
            errors.append(f"{view_file.name}: {'/'.join(map(str, e.absolute_path))}: {e.message}")
        for component in view.get("components", []):
            for key in ("tool", "write_tool"):
                if key in component and component[key] not in tools:
                    errors.append(f"{view_file.name}: {component['id']}: {key} {component[key]} is not a tool")

    seed = json.loads((PACKAGE / "seed" / "platforms.json").read_text(encoding="utf-8"))
    for platform in seed:
        if MODES.index(platform["mode"]) > MODES.index(platform["max_mode"]):
            errors.append(f"seed platform {platform['key']}: mode {platform['mode']} above {platform['max_mode']}")
    json.loads((PACKAGE / "seed" / "keywords.json").read_text(encoding="utf-8"))

    for line in errors:
        print("FAIL", line)
    if not errors:
        print(f"ok: {name} {manifest.get('version')} against C12 schema {SCHEMA.name}: "
              f"{len(tools)} tools, {len(list((PACKAGE / 'views').glob('*.json')))} views")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
