#!/usr/bin/env python3
"""Check the plugin package against the vendored C12 schema, outside a Paseka install.

Paseka has no `paseka plugin check` for an author (docs/plugin-dx-notes.md, gap 3), so this
script does what the host does at enable time, as far as it can be read from the contract:

- package/plugin.toml read with tomllib (a superset of Paseka's strict TOML subset), its
  `<key>_en`/`<key>_ru` pairs folded into C12 `Text` objects, validated as `$defs/Manifest`;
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
    manifest = manifest_of(raw)
    for e in validator("Manifest").iter_errors(manifest):
        errors.append(f"plugin.toml: {'/'.join(map(str, e.absolute_path))}: {e.message}")

    name = manifest.get("name", "")
    if "-" in name:
        errors.append(f"plugin name {name!r} has a hyphen: the host's `<name>_waiting` would not be a tool name")
    tools = {t["name"]: t for t in manifest.get("tool", [])}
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
    evening = manifest.get("evening", {}).get("tool")
    if evening and evening not in tools:
        errors.append(f"[evening] tool {evening} is not a tool of the plugin")
    for event in manifest.get("event", []):
        if "payload" in event:
            try:
                resolve(event["payload"])
            except (OSError, KeyError, json.JSONDecodeError) as e:
                errors.append(f"event {event['name']}: payload: {e!r}")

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
