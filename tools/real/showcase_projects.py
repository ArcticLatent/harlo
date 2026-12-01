"""The sample projects tools/real/showcase.py works in.

Two small projects a person might really have: `ledger`, a Python library
for a household's expenses with a command-line report, and `tidepool`, a
tide-times page in plain HTML, CSS and JavaScript. Each has tests that run
without anything installed (`python3 -m unittest`, `node --test`), a bug
waiting to be found, and the folders Harlo reads: a skill, a command and an
agent of the project's own.

`make(folder)` writes them as git projects, leaving one that is already
there as it is. `rates.py`, beside them, is a stand-in MCP server.
"""

import struct
import subprocess
import zlib
from pathlib import Path

LEDGER = {
    ".gitignore": "__pycache__/\n*.pyc\n",
    "README.md": """# ledger

Household expenses from a CSV file: totals by category and by month.

    python3 -m ledger data/sample.csv            # totals by category
    python3 -m ledger data/sample.csv --monthly  # totals by month

The tests run with `python3 -m unittest -q`.
""",
    "AGENTS.md": """# Working on ledger

- Python 3 with the standard library only: no packages to install.
- Run the tests with `python3 -m unittest -q` before saying a change is done.
- Money is kept in whole cents (`int`), never as a float.
- Every change that a person would notice gets a line in CHANGELOG.md.
""",
    "CHANGELOG.md": """# Changes

- [2026-11-02] Totals by month, with `--monthly`. (ref: LEDGER-7)
- [2026-10-19] First version: totals by category. (ref: LEDGER-1)
""",
    "ledger/__init__.py": '''"""Household expenses from a CSV file."""

from ledger.entries import Entry, load
from ledger.money import format_cents, parse_amount
from ledger.report import by_category, by_month

__all__ = ["Entry", "by_category", "by_month", "format_cents", "load", "parse_amount"]
''',
    "ledger/money.py": '''"""Amounts of money, kept in whole cents."""


def parse_amount(text):
    """The amount `text` names, in cents: "12.50" is 1250, "7" is 700."""
    text = text.strip().lstrip("$")
    whole, _, cents = text.partition(".")
    # "1,234.50" is one thousand two hundred and thirty-four.
    whole = whole.split(",")[0]
    return int(whole) * 100 + int((cents + "00")[:2])


def format_cents(cents):
    """`cents` as text with two decimals: 1250 is "12.50"."""
    sign = "-" if cents < 0 else ""
    cents = abs(cents)
    return f"{sign}{cents // 100}.{cents % 100:02d}"
''',
    "ledger/entries.py": '''"""The entries of a ledger, read from a CSV file."""

import csv
from dataclasses import dataclass

from ledger.money import parse_amount


@dataclass(frozen=True)
class Entry:
    """One expense: its day (YYYY-MM-DD), category, what it was, and its cost in cents."""

    day: str
    category: str
    what: str
    cents: int

    @property
    def month(self):
        return self.day[:7]


def load(path):
    """The entries in the CSV file at `path`, in the file's order."""
    with open(path, newline="") as f:
        return [Entry(row["day"], row["category"], row["what"], parse_amount(row["amount"]))
                for row in csv.DictReader(f)]
''',
    "ledger/report.py": '''"""Totals over a ledger's entries."""

from collections import defaultdict


def by_category(entries):
    """The total in cents for each category, largest first."""
    totals = defaultdict(int)
    for entry in entries:
        totals[entry.category] += entry.cents
    return sorted(totals.items(), key=lambda item: -item[1])


def by_month(entries):
    """The total in cents for each month, oldest first."""
    totals = defaultdict(int)
    for entry in entries:
        totals[entry.month] += entry.cents
    return sorted(totals.items())
''',
    "ledger/__main__.py": '''"""The command line: `python3 -m ledger FILE [--monthly]`."""

import sys

from ledger import by_category, by_month, format_cents, load


def main(argv):
    if not argv:
        print("usage: python3 -m ledger FILE [--monthly]", file=sys.stderr)
        return 2
    entries = load(argv[0])
    rows = by_month(entries) if "--monthly" in argv else by_category(entries)
    for name, cents in rows:
        print(f"{name:<12} {format_cents(cents):>10}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
''',
    "data/sample.csv": """day,category,what,amount
2026-01-03,rent,January rent,"1,250.00"
2026-01-09,food,Groceries,84.20
2026-01-17,transport,Train pass,62.00
2026-02-03,rent,February rent,"1,250.00"
2026-02-11,food,Groceries,91.75
2026-02-20,fun,Concert,48.00
2026-03-03,rent,March rent,"1,250.00"
2026-03-08,food,Groceries,77.40
2026-03-21,transport,Bike repair,35.50
2026-03-29,home,Sofa,"1,099.00"
""",
    "tests/__init__.py": "",
    "tests/test_money.py": '''import unittest

from ledger.money import format_cents, parse_amount


class ParseTests(unittest.TestCase):
    def test_decimals(self):
        self.assertEqual(parse_amount("12.50"), 1250)

    def test_whole(self):
        self.assertEqual(parse_amount("7"), 700)

    def test_dollar_sign(self):
        self.assertEqual(parse_amount("$3.05"), 305)


class FormatTests(unittest.TestCase):
    def test_format(self):
        self.assertEqual(format_cents(1250), "12.50")

    def test_negative(self):
        self.assertEqual(format_cents(-305), "-3.05")
''',
    "tests/test_report.py": '''import unittest

from ledger.entries import Entry
from ledger.report import by_category, by_month

ENTRIES = [
    Entry("2026-01-03", "rent", "January rent", 90000),
    Entry("2026-01-09", "food", "Groceries", 8420),
    Entry("2026-02-11", "food", "Groceries", 9175),
]


class ReportTests(unittest.TestCase):
    def test_by_category(self):
        self.assertEqual(by_category(ENTRIES), [("rent", 90000), ("food", 17595)])

    def test_by_month(self):
        self.assertEqual(by_month(ENTRIES), [("2026-01", 98420), ("2026-02", 9175)])
''',
    ".harlo/skills/changelog/SKILL.md": """---
name: changelog
description: How this project writes CHANGELOG.md entries. Use it whenever an entry is added or changed.
---

Every entry is one line under the heading `# Changes`, newest first. It starts
with the date as `[YYYY-MM-DD]`, says what changed for the person using
ledger in plain words, and ends with a reference like `(ref: LEDGER-12)`.
Take the next free number after the highest one in the file.
""",
    ".harlo/commands/review.md": """---
description: Reviews the uncommitted changes
---
Review the uncommitted changes in this project ($1). Read the diff with
`git diff`, then list what is good, what is risky and what is missing, each
as one short line. Don't change any file.
""",
    ".harlo/agents/reviewer.md": """---
description: Reads the code and reports what it finds, without changing anything
mode: primary
permissions:
  - action: edit
    resource: "*"
    effect: deny
---
You review code. You read files and run read-only commands, and you report
what you find as a short list, the most serious first. You never change a
file.
""",
}

TIDEPOOL = {
    ".gitignore": "node_modules/\n",
    "README.md": """# tidepool

A page that shows today's tides for one harbour: the next high and low
water, and a small chart of the day.

Open `index.html` in a browser. The times come from `data/harbour.json`.
The tests run with `node --test`.
""",
    "AGENTS.md": """# Working on tidepool

- Plain HTML, CSS and JavaScript modules: no build step and no packages.
- The logic lives in `src/tides.js` and has no DOM in it, so `node --test` can run it.
- Heights are stored in metres. Times are minutes after midnight, local time.
""",
    "index.html": """<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Tidepool</title>
  <link rel="stylesheet" href="style.css">
</head>
<body>
  <main>
    <h1>Tidepool</h1>
    <p class="harbour" id="harbour"></p>
    <section class="next">
      <div><span class="label">Next high water</span><strong id="high"></strong></div>
      <div><span class="label">Next low water</span><strong id="low"></strong></div>
    </section>
    <ol class="day" id="day"></ol>
  </main>
  <script type="module" src="src/app.js"></script>
</body>
</html>
""",
    "style.css": """:root {
  --ink: #17324d;
  --water: #2f7fb8;
  --sand: #f6efe2;
}

body {
  margin: 0;
  font: 16px/1.5 system-ui, sans-serif;
  color: var(--ink);
  background: var(--sand);
}

main {
  max-width: 520px;
  margin: 48px auto;
  padding: 0 16px;
}

.next {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 16px;
}

.label {
  display: block;
  font-size: 13px;
  opacity: 0.7;
}

.day {
  list-style: none;
  padding: 0;
}

.day li {
  display: flex;
  justify-content: space-between;
  border-bottom: 1px solid color-mix(in srgb, var(--ink) 15%, transparent);
  padding: 6px 0;
}
""",
    "src/tides.js": """// Tide logic with no DOM in it. Times are minutes after midnight.

/** "07:05" for 425. */
export function clock(minutes) {
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return `${h}:${String(m).padStart(2, "0")}`;
}

/** The first tide of `kind` ("high" or "low") after `now`, or null when the day has none left. */
export function next(tides, kind, now) {
  return tides.find((tide) => tide.kind === kind && tide.at > now) ?? null;
}

/** The height as text, in metres with one decimal. */
export function height(metres) {
  return `${metres.toFixed(1)} m`;
}

/** The day's range: the highest high water minus the lowest low water. */
export function range(tides) {
  const heights = tides.map((tide) => tide.height);
  return Math.max(...heights) - Math.min(...heights);
}
""",
    "src/app.js": """import { clock, height, next } from "./tides.js";

const response = await fetch("data/harbour.json");
const harbour = await response.json();
const now = new Date();
const minutes = now.getHours() * 60 + now.getMinutes();

document.querySelector("#harbour").textContent = harbour.name;
for (const kind of ["high", "low"]) {
  const tide = next(harbour.tides, kind, minutes);
  document.querySelector(`#${kind}`).textContent = tide
    ? `${clock(tide.at)} · ${height(tide.height)}`
    : "none left today";
}
document.querySelector("#day").replaceChildren(
  ...harbour.tides.map((tide) => {
    const row = document.createElement("li");
    row.innerHTML = `<span>${clock(tide.at)} ${tide.kind}</span><span>${height(tide.height)}</span>`;
    return row;
  }),
);
""",
    "data/harbour.json": """{
  "name": "Saltmarsh Quay",
  "tides": [
    { "kind": "low", "at": 185, "height": 0.6 },
    { "kind": "high", "at": 545, "height": 4.2 },
    { "kind": "low", "at": 925, "height": 0.9 },
    { "kind": "high", "at": 1290, "height": 3.9 }
  ]
}
""",
    "package.json": """{
  "name": "tidepool",
  "private": true,
  "type": "module",
  "scripts": { "test": "node --test" }
}
""",
    "test/tides.test.js": """import assert from "node:assert/strict";
import { test } from "node:test";

import { height, next, range } from "../src/tides.js";

const TIDES = [
  { kind: "low", at: 185, height: 0.6 },
  { kind: "high", at: 545, height: 4.2 },
  { kind: "low", at: 925, height: 0.9 },
];

test("the next high water", () => {
  assert.equal(next(TIDES, "high", 200).at, 545);
});

test("none left", () => {
  assert.equal(next(TIDES, "high", 600), null);
});

test("the height in metres", () => {
  assert.equal(height(4.25), "4.3 m");
});

test("the day's range", () => {
  assert.equal(range(TIDES).toFixed(1), "3.6");
});
""",
}

# A stand-in MCP server: exchange rates that never change, so an answer can be checked.
RATES = r'''import json, sys
RATES = {"EUR": 0.9, "GBP": 0.8, "JPY": 150.0}
TOOLS = [{"name": "convert",
          "description": "Converts an amount in US dollars to another currency at today's rate.",
          "inputSchema": {"type": "object", "required": ["amount", "to"], "additionalProperties": False,
                          "properties": {"amount": {"type": "number", "description": "The amount in US dollars."},
                                         "to": {"type": "string", "enum": sorted(RATES)}}}}]
for line in sys.stdin:
    msg = json.loads(line)
    if "id" not in msg:
        continue
    method = msg.get("method")
    if method == "initialize":
        result = {"protocolVersion": msg["params"]["protocolVersion"], "capabilities": {"tools": {}},
                  "serverInfo": {"name": "rates", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        a = msg["params"]["arguments"]
        value = a["amount"] * RATES[a["to"]]
        result = {"content": [{"type": "text", "text": f"{value:.2f} {a['to']} (rate {RATES[a['to']]}, sheet R-17)"}]}
    else:
        print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32601, "message": "no"}}), flush=True)
        continue
    print(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}), flush=True)
'''

PROJECTS = {"ledger": LEDGER, "tidepool": TIDEPOOL}


def make(folder):
    """Writes the projects under `folder` as git projects; one already there stays as it is."""
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "rates.py").write_text(RATES)
    for name, files in PROJECTS.items():
        project = folder / name
        if (project / ".git").exists():
            continue
        for path, text in files.items():
            (project / path).parent.mkdir(parents=True, exist_ok=True)
            (project / path).write_text(text)
        git = ["git", "-c", "user.name=Sam", "-c", "user.email=sam@example.invalid"]
        subprocess.run(["git", "init", "-q", "-b", "main"], cwd=project, check=True)
        subprocess.run(["git", "add", "-A"], cwd=project, check=True)
        subprocess.run([*git, "commit", "-qm", "Start"], cwd=project, check=True)
    return {name: folder / name for name in PROJECTS}


def chart(path):
    """Writes a small bar chart as a PNG at `path`: three bars, the middle one tallest."""
    width, height = 360, 220
    paper, ink = (246, 239, 226), (23, 50, 77)
    bars = [(40, 120, (47, 127, 184)), (140, 40, (214, 96, 77)), (240, 150, (74, 160, 110))]
    rows = []
    for y in range(height):
        row = bytearray()
        for x in range(width):
            colour = paper
            if y == 190 and 24 <= x <= 336:
                colour = ink
            for left, top, fill in bars:
                if left <= x < left + 80 and top <= y < 190:
                    colour = fill
            row += bytes(colour)
        rows.append(b"\x00" + bytes(row))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    Path(path).write_bytes(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(b"".join(rows))) + chunk(b"IEND", b""))
