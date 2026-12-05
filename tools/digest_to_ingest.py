#!/usr/bin/env python3
"""Turn the job-pipeline digest's `items.jsonl` after a cursor into `side_hustle_ingest` arguments.

The cursor is the number of complete lines (each ending in a newline) already passed; the output's
`cursor` counts every complete line read, malformed ones included, and a last line without its
newline is left for the next run. A cursor past the end of the file is an error.

Usage: digest_to_ingest.py ITEMS_JSONL [--cursor N]
Prints one JSON object: {"batches": [{"items": [...]}, ...], "cursor": N, "malformed": [{"line", "error"}]}.
"""

import argparse
import json
import sys
from pathlib import Path

MAX_ITEMS = 200
REQUIRED = ("source", "id", "title", "url")
OPTIONAL_TEXT = ("text", "budget")


def ingest_item(value):
    """The ingest item of one digest object; raises ValueError naming the field it refuses."""
    if not isinstance(value, dict):
        raise ValueError("not a JSON object")
    item = {}
    for field in REQUIRED:
        if not isinstance(value.get(field), str) or not value[field]:
            raise ValueError(f"{field} is not a non-empty string")
        item[field] = value[field]
    for field in OPTIONAL_TEXT:
        if value.get(field) is not None:
            if not isinstance(value[field], str):
                raise ValueError(f"{field} is not a string or null")
            item[field] = value[field]
    posted = value.get("posted")
    if isinstance(posted, bool) or not isinstance(posted, (int, float, str, type(None))):
        raise ValueError("posted is not a number, a string or null")
    item["posted"] = posted
    if value.get("extra") is not None:
        if not isinstance(value["extra"], dict):
            raise ValueError("extra is not an object or null")
        item["extra"] = value["extra"]
    return item


def refuse_constant(name):
    raise ValueError(f"{name} is not JSON")


def convert(path, cursor):
    """The batches, the new cursor and the malformed lines of `path` after line `cursor`."""
    lines = path.read_bytes().split(b"\n")
    complete = len(lines) - 1
    if cursor > complete:
        raise ValueError(f"cursor {cursor} is past the {complete} complete lines of {path}")
    items = []
    malformed = []
    for number in range(cursor + 1, complete + 1):
        try:
            line = lines[number - 1].decode("utf-8")
            items.append(ingest_item(json.loads(line, parse_constant=refuse_constant)))
        except (UnicodeDecodeError, ValueError) as error:
            malformed.append({"line": number, "error": str(error)})
    batches = [{"items": items[i : i + MAX_ITEMS]} for i in range(0, len(items), MAX_ITEMS)]
    return {"batches": batches, "cursor": complete, "malformed": malformed}


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("items_jsonl", type=Path)
    parser.add_argument("--cursor", type=int, default=0)
    args = parser.parse_args()
    if args.cursor < 0:
        parser.error("--cursor is not negative")
    try:
        out = convert(args.items_jsonl, args.cursor)
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    for bad in out["malformed"]:
        print(f"line {bad['line']}: skipped: {bad['error']}", file=sys.stderr)
    print(json.dumps(out, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
