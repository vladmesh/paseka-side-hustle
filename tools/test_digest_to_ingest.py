"""`digest_to_ingest.py` on fictional `items.jsonl` files: batches, cursor, null fields, bad lines."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from jsonschema import Draft202012Validator

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "tools" / "digest_to_ingest.py"
INGEST_INPUT = json.loads((ROOT / "package" / "schema" / "tools.json").read_text(encoding="utf-8"))[
    "side_hustle_ingest"
]["input"]


def digest_item(n, **fields):
    item = {
        "source": "himalayas",
        "id": f"h-{n}",
        "title": f"Fictional gig {n}",
        "url": f"https://gigs.example/h-{n}",
        "text": "Remote contract.",
        "posted": "2026-12-01T09:30:00Z",
        "budget": "$60-80/hr",
        "extra": {"company_slug": "acme-fict", "job_slug": f"gig-{n}"},
    }
    item.update(fields)
    return item


class DigestToIngest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.path = Path(self.dir.name) / "items.jsonl"

    def tearDown(self):
        self.dir.cleanup()

    def write(self, lines, tail=""):
        self.path.write_text("".join(line + "\n" for line in lines) + tail, encoding="utf-8")

    def convert(self, *args):
        done = subprocess.run(
            [sys.executable, str(SCRIPT), str(self.path), *args],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        out = json.loads(done.stdout)
        for batch in out["batches"]:
            Draft202012Validator(INGEST_INPUT).validate(batch)
        return out, done.stderr

    def ids(self, out):
        return [item["id"] for batch in out["batches"] for item in batch["items"]]

    def test_more_than_200_items_split_into_batches_of_at_most_200(self):
        self.write([json.dumps(digest_item(n)) for n in range(450)])
        out, _ = self.convert()
        self.assertEqual([len(b["items"]) for b in out["batches"]], [200, 200, 50])
        self.assertEqual(self.ids(out), [f"h-{n}" for n in range(450)])
        self.assertEqual(out["cursor"], 450)

    def test_the_cursor_skips_passed_lines_and_leaves_an_unfinished_one(self):
        lines = [json.dumps(digest_item(n)) for n in range(5)]
        self.write(lines, tail=json.dumps(digest_item(5))[:20])
        out, _ = self.convert("--cursor", "3")
        self.assertEqual(self.ids(out), ["h-3", "h-4"])
        self.assertEqual(out["cursor"], 5)

        self.write(lines + [json.dumps(digest_item(5))])
        out, _ = self.convert("--cursor", "5")
        self.assertEqual(self.ids(out), ["h-5"])
        self.assertEqual(out["cursor"], 6)

        out, _ = self.convert("--cursor", "6")
        self.assertEqual(out, {"batches": [], "cursor": 6, "malformed": []})

    def test_a_cursor_past_the_end_is_an_error(self):
        self.write([json.dumps(digest_item(0))])
        done = subprocess.run(
            [sys.executable, str(SCRIPT), str(self.path), "--cursor", "2"],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(done.returncode, 2)
        self.assertEqual(done.stdout, "")

    def test_null_text_budget_and_extra_become_absent(self):
        self.write([json.dumps(digest_item(0, text=None, budget=None, extra=None, posted=None))])
        out, _ = self.convert()
        self.assertEqual(
            out["batches"][0]["items"],
            [
                {
                    "source": "himalayas",
                    "id": "h-0",
                    "title": "Fictional gig 0",
                    "url": "https://gigs.example/h-0",
                    "posted": None,
                }
            ],
        )

    def test_a_malformed_line_is_reported_by_number_and_skipped(self):
        self.write(
            [
                json.dumps(digest_item(0)),
                "{not json",
                json.dumps(digest_item(2, url=None)),
                json.dumps(digest_item(3, extra="acme-fict")),
                json.dumps(["h-4"]),
                json.dumps(digest_item(5)),
            ]
        )
        out, stderr = self.convert()
        self.assertEqual(self.ids(out), ["h-0", "h-5"])
        self.assertEqual([bad["line"] for bad in out["malformed"]], [2, 3, 4, 5])
        self.assertEqual(out["cursor"], 6)
        for line in (2, 3, 4, 5):
            self.assertIn(f"line {line}: skipped", stderr)


if __name__ == "__main__":
    unittest.main()
