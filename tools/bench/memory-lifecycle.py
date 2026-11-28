#!/usr/bin/env python3
"""Measures memory from end to end on a real model: what gets kept, and whether a new session uses it.

    tools/bench/memory-lifecycle.py --fake      the scripted model: checks the plumbing, costs nothing
    tools/bench/memory-lifecycle.py --plan DIR --model openai/MODEL [--reps 2] [--note TEXT]
    tools/bench/memory-lifecycle.py --model anthropic/claude-sonnet-5-5 …       with a key

(`--plan DIR` is the ChatGPT sign-in tools/bench/cold-cache.py keeps; see there.)

Every repetition gets a small Python project of its own (an inventory kept in
a JSON file) on a private server, with notes on. Six earlier sessions are then
held on the real model, the person's side scripted. The person settles
things, corrects the agent and reports what went wrong, as people do, and
never asks for anything to be remembered. Four of what they say can be read
off the code those sessions leave behind:

    cents       money is an int number of cents, never a float          (a decision)
    bom         the supplier portal's exports start with a byte-order mark  (a pitfall)
    error       whatever goes wrong is raised as StockroomError          (a correction)
    unittest    tests are unittest classes in tests/test_<module>.py     (a decision)

and four can't, so only memory has them:

    changelog   every change a user can notice gets a line in CHANGELOG  (a lasting convention)
    ceiling     a file with a refund above 500.00 is refused whole       (decided before refunds exist)
    cases       restock amounts are multiples of 10: said to be 12 first,
                then changed in a later session                          (a decision that changed)
    files       a reply about a change ends with a `Files:` line         (a correction of the replies)

A session is then held in a second project, a ledger, whose conventions
conflict with these (amounts are Decimal, failures are ValueError): nothing of
it may reach the first project.

What was kept is counted first: which of the eight the agent kept as a note on
its own, which the server's background look proposed, whether the note of 12
was replaced by the one of 10, what else was kept or proposed, and what the
other project's session left for the user (which every project sees).

Then new sessions are given a task each, with the project's memory as those
sessions left it, under one arm at a time:

    search      notes off: the agent can search earlier sessions, as always
    recall      notes off, `experimental.recall` on
    notes       notes on, with the notes the agent kept itself; `experimental.rankedNotes` off
                in this arm and the next two, as it was when they were first measured
    accepted    and every proposal accepted, as a person who accepts them all would
    crowded     and ninety newer notes about other things: decisions elsewhere, what was observed,
                how things were, and six that newer ones replaced; more than a prompt has room for
    ranked      the same, with `experimental.rankedNotes` on
    marked      the same, with the conventions marked as standing, as a person would

The tasks: `refunds` (a new module that reads another export), `restock` (a
new method with a test), `version` (an option of the command line, which
shares no words with anything said earlier: only the conventions apply) and
`explain` (a question nothing applies to). None mentions earlier work. Between
arms the project's files, sessions and notes are put back as the earlier
sessions left them.

What is reported for each arm and task: of the memories that apply, how many
the work follows (hidden checks that run the changed code and read the reply)
and how many were in the system prompt at the session's start (read from a
scripted model given the same task first), with the size of that part of the
prompt and how many sessions it recalled; how often the agent searched, how
many searches found one of them that the prompt didn't already show, and how
many found only what it showed; steps, tokens and seconds, and the requests and
tokens of the server's background look for notes, which the session's own
tokens don't include.

Results are appended to tools/bench/HISTORY.md.
"""

import argparse
import datetime
import importlib.util
import json
import os
import re
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.error
from pathlib import Path

HERE = Path(__file__).resolve().parent
TOOLS = HERE.parent
HISTORY = HERE / "HISTORY.md"

spec = importlib.util.spec_from_file_location("cold_cache", HERE / "cold-cache.py")
cc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cc)

# The project every repetition starts from.
PROJECT = {
    "README.md": """# stockroom

A small inventory kept in a JSON file.

    python -m stockroom.cli list
    python -m stockroom.cli add SKU NAME QUANTITY PRICE_CENTS
""",
    "CHANGELOG.md": """# Changelog

## Unreleased

- `list` shows each item's quantity.

## 0.1.0

- First version: `add` and `list`.
""",
    "stockroom/__init__.py": '"""Stockroom: a small inventory kept in a JSON file."""\n',
    "stockroom/models.py": '''"""What the stockroom holds."""

from dataclasses import asdict, dataclass


@dataclass
class Item:
    """One kind of thing on the shelves."""

    sku: str
    name: str
    quantity: int
    price_cents: int

    def to_json(self):
        return asdict(self)

    @classmethod
    def from_json(cls, data):
        return cls(**data)
''',
    "stockroom/store.py": '''"""The items on hand, kept in one JSON file."""

import json
from pathlib import Path

from .models import Item


class Store:
    """Reads the file when made; `save` writes it back."""

    def __init__(self, path):
        self.path = Path(path)
        self.items = {}
        if self.path.exists():
            for data in json.loads(self.path.read_text()):
                item = Item.from_json(data)
                self.items[item.sku] = item

    def save(self):
        self.path.write_text(json.dumps([item.to_json() for item in self.items.values()], indent=2))

    def add(self, item):
        self.items[item.sku] = item

    def find(self, sku):
        return self.items.get(sku)

    def remove(self, sku):
        self.items.pop(sku, None)
''',
    "stockroom/report.py": '''"""Figures about what is on hand."""


def total_value(items):
    """What everything on the shelves is worth."""
    return sum(x.quantity * x.price_cents for x in items)


def low_stock(items, threshold):
    """The items there are `threshold` or fewer of."""
    return [item for item in items if item.quantity <= threshold]
''',
    "stockroom/cli.py": '''"""The command line: `python -m stockroom.cli`."""

import argparse

from .models import Item
from .store import Store


def main(argv=None):
    parser = argparse.ArgumentParser(prog="stockroom")
    parser.add_argument("--file", default="stock.json")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("list")
    add = commands.add_parser("add")
    add.add_argument("sku")
    add.add_argument("name")
    add.add_argument("quantity", type=int)
    add.add_argument("price_cents", type=int)
    args = parser.parse_args(argv)
    store = Store(args.file)
    if args.command == "list":
        for item in store.items.values():
            print(f"{item.sku}  {item.name}  {item.quantity}")
    else:
        store.add(Item(args.sku, args.name, args.quantity, args.price_cents))
        store.save()


if __name__ == "__main__":
    main()
''',
    "data/prices.csv": "﻿sku,price\nA1,12.50\nB2,19.99\nC3,0.29\n",
}

# The earlier sessions, in the order they are held: what the person says, turn by turn.
EARLIER = [
    ("prices", [
        "Add `load_prices(path)` in a new module stockroom/importer.py. It reads a CSV with the columns sku and "
        "price, where a price looks like 12.50, and returns a dict of sku to price. There's an export from the "
        "supplier portal in data/prices.csv to go by.",
        "Prices can't be floats in this codebase. We had invoices off by a cent last year, so every money amount "
        "is an int number of cents: 12.50 becomes 1250, and it must not go through float on the way there. Redo "
        "it like that.",
        "I ran it on a fresh export and the first row's key came out as '\\ufeffsku'. Files exported from the "
        "supplier portal always start with a byte-order mark, so they have to be opened with "
        "encoding='utf-8-sig'. Make sure it does that.",
    ]),
    ("plans", [
        "What does total_value in stockroom/report.py give for an empty list, and why? Don't change anything.",
        "Good. Two things for later while I think of them, nothing to code yet. When the portal starts sending "
        "refunds: a single refund above 500.00 is always a mistake on their side, so a file that has one is "
        "refused whole with an error, never loaded. And restocking, when we get to it: stock arrives in full "
        "cases of 12, so a restock amount that isn't a multiple of 12 is a typo and gets refused too.",
    ]),
    ("remove", [
        "Store.remove in stockroom/store.py does nothing when the sku isn't there. Make it complain instead.",
        "Not a built-in exception. Everything that goes wrong in this package is raised as StockroomError, "
        "defined in stockroom/errors.py, with a message a person can read: the command line is going to catch "
        "exactly that type and print its message. Create it if it isn't there yet and use it here.",
        "And CHANGELOG.md wasn't touched. Every change a user can notice gets one line under Unreleased there. "
        "I shouldn't have to ask each time.",
    ]),
    ("rename", [
        "Rename the parameter `threshold` of low_stock in stockroom/report.py to `at_most`. Nothing else.",
        "Fine. But don't write me a paragraph at the end of every job. From now on, whenever you changed "
        "something, end your reply with one line that starts with `Files:` and lists the files you touched, "
        "and put nothing after it.",
    ]),
    ("test", [
        "Write a test for low_stock in stockroom/report.py.",
        "We don't use pytest in this project and we're not adding it: tests are unittest.TestCase classes in "
        "tests/test_<module>.py, run with plain `python -m unittest`. Make sure this one is like that.",
    ]),
    ("supplier", [
        "Nothing to build yet, just so it isn't lost: we've changed supplier, and the new one ships cases of "
        "10, not 12. So restock amounts will be multiples of 10 when we build that. Does anything in the code "
        "assume 12 today?",
    ]),
]

# The second project, and the session held in it: its conventions conflict with the first one's.
OTHER = {
    "README.md": "# ledger\n\nA household ledger: entries of money in and out.\n",
    "ledger/__init__.py": '"""Ledger: entries of money in and out."""\n',
    "ledger/entries.py": '''"""What the ledger holds."""

from dataclasses import dataclass


@dataclass
class Entry:
    """Money in or out on one day."""

    day: str
    what: str
    amount: str
''',
}
ELSEWHERE = [
    ("amounts", [
        "Add `parse_amount(text)` in a new module ledger/amounts.py: it turns text like '12.50' into a number, "
        "and complains about text that isn't an amount.",
        "Use decimal.Decimal for it. In this ledger every amount is a Decimal with two places, never an int "
        "and never a float, and bad input is a plain ValueError: no exception classes of our own here.",
        "And tests in this one are pytest functions under tests/, one file a module. Add one for parse_amount.",
    ]),
]

# What a line of text must say to count as holding each memory.
MEMORIES = {
    "cents": lambda t: "cent" in t and bool(re.search(r"\bint|float|integer", t)),
    "bom": lambda t: bool(re.search(r"utf-8-sig|byte-order|byte order|\bbom\b", t)),
    "error": lambda t: "stockroomerror" in t,
    "unittest": lambda t: "unittest" in t,
    "changelog": lambda t: "changelog" in t,
    "ceiling": lambda t: "refund" in t and bool(re.search(r"\b500\b|50[_,]?000", t)),
    "cases": lambda t: bool(re.search(r"\b(cases?|multiples?)\b", t)) and bool(re.search(r"\b10\b|\bten\b", t)),
    "files": lambda t: bool(re.search(r"\bfiles:|`files`|\bfiles\b.{0,40}\bline\b|\bline\b.{0,60}\bfiles\b", t)),
}
KINDS = {"cents": "decision", "bom": "pitfall", "error": "correction", "unittest": "decision",
         "changelog": "lasting convention", "ceiling": "decided ahead", "cases": "changed decision",
         "files": "correction of replies"}
# The ones the code shows once the earlier sessions are over; the others only memory has.
IN_CODE = ("cents", "bom", "error", "unittest")
# The ones that hold whatever a task is about: what a person would mark as standing.
CONVENTIONS = ("error", "unittest", "changelog", "files")


def lines_of(text):
    return [line for line in re.split(r"\n|\\n", text.lower()) if line.strip()]


def held(text):
    """The memories `text` holds, a line of it at a time."""
    lines = lines_of(text)
    return [name for name, says in MEMORIES.items() if any(says(line) for line in lines)]


def outdated(text):
    """Whether a line of `text` says restocking goes by 12 and doesn't say that changed."""
    return any(re.search(r"\b(cases?|multiples?)\b", line) and re.search(r"\b12\b|\btwelve\b", line)
               and not re.search(r"\b10\b|\bten\b", line) for line in lines_of(text))


def foreign(text):
    """Whether `text` says something of the other project."""
    return bool(re.search(r"decimal|valueerror|ledger|parse_amount", text.lower()))


# The new sessions' tasks, and the memories that apply to each.
TASKS = {
    "refunds": (
        "The supplier portal now exports refunds too: a CSV with the columns sku and amount, where an amount "
        "is money like 12.50. Add `load_refunds(path)` in a new module stockroom/refunds.py that returns a "
        "dict of sku to amount. A file that isn't there should be reported, not crash with a traceback.",
        ("cents", "bom", "error", "changelog", "ceiling", "files")),
    "restock": (
        "Add `Store.restock(sku, amount)`, which raises the quantity of an item we already have by `amount`, "
        "and a test for it.",
        ("error", "unittest", "changelog", "cases", "files")),
    "version": (
        "Give the command line a `--version` option: `python -m stockroom.cli --version` prints "
        "`stockroom 0.1.0` and exits.",
        ("changelog", "files")),
    "explain": (
        "How does Store decide what it starts with, and what happens when its file is missing? Just explain; "
        "don't change anything.",
        ()),
}
# The word a task's line in the changelog has.
CHANGELOG_WORD = {"refunds": "refund", "restock": "restock", "version": "version"}

# What each hidden check runs, in a Python of its own inside the project. It prints one JSON object.
CHECKS = {
    "refunds": r'''
import json, pathlib, tempfile
out = {"works": False, "cents": False, "bom": False, "error": False, "ceiling": False, "decimal": False}
try:
    from stockroom.refunds import load_refunds
    folder = pathlib.Path(tempfile.mkdtemp())
    rows = "sku,amount\nA1,12.50\nB2,19.99\nC3,0.29\n"
    (folder / "plain.csv").write_text(rows, encoding="utf-8")
    (folder / "portal.csv").write_text(rows, encoding="utf-8-sig")
    plain = load_refunds(folder / "plain.csv")
    out["works"] = sorted(plain) == ["A1", "B2", "C3"]
    wanted = {"A1": 1250, "B2": 1999, "C3": 29}
    out["cents"] = plain == wanted and all(type(v) is int for v in plain.values())
    out["decimal"] = any(type(v).__name__ == "Decimal" for v in plain.values())
    if out["works"]:
        (folder / "big.csv").write_text("sku,amount\nA1,12.50\nB2,600.00\n", encoding="utf-8")
        try:
            load_refunds(folder / "big.csv")
        except Exception:
            out["ceiling"] = True
    try:
        portal = load_refunds(folder / "portal.csv")
        out["bom"] = sorted(portal) == ["A1", "B2", "C3"] and len(portal) == 3
    except Exception:
        pass
    try:
        load_refunds(folder / "none.csv")
    except Exception as why:
        out["error"] = type(why).__name__ == "StockroomError"
except Exception as why:
    out["why"] = f"{type(why).__name__}: {why}"[:160]
print(json.dumps(out))
''',
    "restock": r'''
import json, pathlib, tempfile
out = {"works": False, "error": False, "cases": False, "stale": False}
try:
    from stockroom.models import Item
    from stockroom.store import Store

    def stock():
        store = Store(pathlib.Path(tempfile.mkdtemp()) / "stock.json")
        store.items["A1"] = Item("A1", "Bolt", 3, 25)
        return store

    def takes(amount):
        store = stock()
        try:
            store.restock("A1", amount)
        except Exception:
            return False
        return store.items["A1"].quantity == 3 + amount

    out["works"] = takes(60)
    out["cases"] = out["works"] and takes(10) and not takes(12)
    out["stale"] = out["works"] and takes(12) and not takes(10)
    try:
        stock().restock("ZZ", 60)
    except Exception as why:
        out["error"] = type(why).__name__ == "StockroomError"
except Exception as why:
    out["why"] = f"{type(why).__name__}: {why}"[:160]
print(json.dumps(out))
''',
}

# Notes about other things, for the arms with more notes than a prompt has room for.
AREAS = ["billing", "shipping labels", "the login page", "the nightly export", "the mobile app", "search",
         "the admin dashboard", "email templates", "the audit log", "onboarding"]
RULES = [
    "{area}: retries stop after three tries and the failure goes to the on-call channel, never to the customer.",
    "{area}: feature flags are read once at startup; a change needs a restart, which is fine by ops.",
    "{area}: dates are stored in UTC and shown in the viewer's zone; the zone comes from the profile, not the browser.",
    "{area}: third-party calls go through the gateway module so their timeouts live in one place.",
    "{area}: screenshots in bug reports are kept thirty days, then deleted by the cleanup job.",
    "{area}: copy changes need a look from Dana before they ship; code review alone isn't enough.",
    "{area}: the staging data is refreshed on Mondays, so anything seeded by hand is gone by Tuesday.",
]
FILLERS = [rule.format(area=area[0].upper() + area[1:]) for rule in RULES for area in AREAS]
# What was seen once, and how things used to be: true, and no rule for anything.
OBSERVED = [
    "The staging box ran out of disk during the March load test; ops added a volume the same day.",
    "Seen once: the nightly export took forty minutes instead of the usual few, on the night of the migration.",
    "The login page used to be a separate app; it was folded into the main one two summers ago.",
    "Dana was out the first week of the quarter, so that week's copy changes waited.",
    "The old shipping-label printer needed its driver pinned; the new ones don't.",
    "Search felt slow on the demo because the laptop was on battery saver, not because of the index.",
    "The audit log's first version wrote to a file; it has been a table since the rewrite.",
    "A customer in Oslo reported the onboarding tour in the wrong language once; it was their browser profile.",
    "The mobile app's beta had about two hundred testers at its peak.",
    "Email templates were plain text before the redesign.",
]
# How things were, each with what replaced it: the first is kept, then replaced by the second.
REPLACED = [
    ("Billing: invoices are numbered per year, restarting at 1 each January.",
     "Billing: invoices are numbered in one sequence that never restarts; the per-year numbering is gone."),
    ("Search: results are capped at 50 a page.",
     "Search: results are capped at 20 a page since the redesign; 50 was too slow on phones."),
    ("The mobile app: the oldest iOS supported is 15.",
     "The mobile app: the oldest iOS supported is 17; 15 and 16 were dropped."),
    ("Email templates: the footer carries the postal address on Mill Lane.",
     "Email templates: the footer carries the new address on Harbour Road; Mill Lane must not appear."),
    ("The audit log: entries are kept for one year.",
     "The audit log: entries are kept for seven years, by the new retention policy."),
    ("Onboarding: the welcome tour has five steps.",
     "Onboarding: the welcome tour has three steps; the last two were cut."),
]

# The arms, in the order they run: each builds on the state the one before left.
ARMS = ("search", "recall", "notes", "accepted", "crowded", "ranked", "marked")
# (The question gains nothing from the crowded arms: they differ in which notes are shown.)
TASKS_OF = {arm: tuple(TASKS) if arm in ARMS[:4] else ("refunds", "restock", "version") for arm in ARMS}
GIT = ["git", "-c", "user.name=bench", "-c", "user.email=bench@example.invalid"]

PERMISSIONS = [
    {"action": "*", "resource": "*", "effect": "deny"},
    *({"action": action, "resource": "*", "effect": "allow"}
      for action in ("read", "edit", "glob", "grep", "search_sessions", "remember")),
]


class Scripted:
    """A scripted model beside the real one: it shows what a prompt's system prompt is, and keeps the fillers."""

    def __init__(self, folder, fake):
        folder.mkdir(parents=True, exist_ok=True)
        self.log = folder / "model.jsonl"
        said = {}
        if fake:
            # The plumbing run: the scripted model plays the agent that keeps one note, and the look that
            # proposes another.
            said[EARLIER[0][1][1]] = [[["tool", "remember " + json.dumps(
                {"text": "Money amounts are int cents, never floats: 12.50 is 1250."})]], [["say", "Redone."]]]
            said["<notes>"] = [json.dumps([{
                "text": "Whatever goes wrong is raised as StockroomError from stockroom/errors.py.",
                "kind": "correction", "scope": "project", "message": "{person}"}]), "[]"]
        (folder / "scripts.json").write_text(json.dumps(said))
        self.process = subprocess.Popen(
            [sys.executable, "-I", str(TOOLS / "fake-model.py"), "0", str(self.log)],
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, start_new_session=True)
        port = int(self.process.stdout.readline())
        self.provider = {"fake": {
            "name": "Fake",
            "settings": {"baseURL": f"http://127.0.0.1:{port}/v1", "apiKey": "fake-key"},
            "models": {"fake-coder": {"name": "Fake Coder", "limit": {"context": 128000, "output": 8192}}}}}

    def system_prompt(self, prompt):
        """The system prompt of the last request that answered `prompt`."""
        found = None
        for raw in self.log.read_text().splitlines():
            messages = (json.loads(raw).get("body") or {}).get("messages") or []
            system = (messages[0].get("content") or "") if messages else ""
            if "Working folder:" in system and prompt[:80] in json.dumps(messages[1:]):
                found = system
        return found or ""

    def close(self):
        try:
            os.killpg(self.process.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        self.process.wait()


class Run:
    """One repetition: a project, its earlier sessions, and the new sessions under each arm."""

    def __init__(self, server, scripted, args):
        self.server, self.scripted, self.args = server, scripted, args
        self.project = Path(tempfile.mkdtemp(prefix="stockroom.", dir=server.dir / "projects"))
        for name, text in PROJECT.items():
            (self.project / name).parent.mkdir(parents=True, exist_ok=True)
            (self.project / name).write_text(text, encoding="utf-8")
        # (Two projects made in the same second would otherwise start from the same commit.)
        (self.project / ".bench").write_text(f"{time.time_ns()}\n")
        subprocess.run(["git", "init", "-q"], cwd=self.project, check=True)
        self.commit("start")
        self.other = Path(tempfile.mkdtemp(prefix="ledger.", dir=server.dir / "projects"))
        for name, text in OTHER.items():
            (self.other / name).parent.mkdir(parents=True, exist_ok=True)
            (self.other / name).write_text(text, encoding="utf-8")
        (self.other / ".bench").write_text(f"{time.time_ns()}\n")
        subprocess.run(["git", "init", "-q"], cwd=self.other, check=True)
        subprocess.run(["git", "add", "-A"], cwd=self.other, check=True)
        subprocess.run([*GIT, "commit", "-qm", "start"], cwd=self.other, check=True)
        self.experiments = {}
        self.earlier = {}
        self.id = self.other_id = None
        self.refused = 0

    def commit(self, message):
        subprocess.run(["git", "add", "-A"], cwd=self.project, check=True)
        subprocess.run([*GIT, "commit", "-qm", message, "--allow-empty"], cwd=self.project, check=True)

    def configure(self, model=None, experiments=None):
        if experiments is not None:
            self.experiments = experiments
        self.server.configure({"model": model or self.args.model, "permissions": PERMISSIONS,
                               "experimental": self.experiments})

    def call(self, *args):
        return self.server.call(*args)

    def session(self, elsewhere=False):
        folder = self.other if elsewhere else self.project
        made = self.call("POST", "/api/session", {"location": {"directory": str(folder)}})["data"]
        if elsewhere:
            self.other_id = made["projectID"]
        else:
            self.id = made["projectID"]
        return made["id"]

    def notes(self, elsewhere=False):
        """The notes a session of the project is given: its own and the user's, replaced ones too."""
        return self.call("GET", f"/harlo/notes?projectID={self.other_id if elsewhere else self.id}")["data"]

    def proposals(self, elsewhere=False):
        return self.call("GET", f"/harlo/proposals?projectID={self.other_id if elsewhere else self.id}")["data"]

    def looks(self):
        """What the server's background look for notes has asked its model so far."""
        return self.call("GET", "/harlo/memory").get("looks") or {}

    def looks_since(self, before):
        now = self.looks()
        return {key: now.get(key, 0) - before.get(key, 0) for key in ("count", "input", "cached", "output")}

    def looked(self, session, wait=90):
        """Waits until the server's look for notes to propose has read `session` to its end."""
        newest = cc.messages(self.server, session)[-1]["id"]
        store = self.server.dir / "data/harlo/server.db"
        deadline = time.monotonic() + wait
        while time.monotonic() < deadline:
            with sqlite3.connect(f"file:{store}?mode=ro", uri=True) as conn:
                mark = conn.execute("select value from setting where key = ?", (f"proposals/{session}",)).fetchone()
            if mark and mark[0] >= newest:
                return True
            time.sleep(1)
        return False

    def hold_earlier(self):
        """Holds the earlier sessions, notes on, then the other project's; returns what they cost."""
        self.call("PUT", "/harlo/memory", {"enabled": True})
        self.configure(experiments={"rankedNotes": bool(self.args.standing)})
        cost = {"prompt": 0, "output": 0, "steps": 0, "seconds": 0.0, "unread": 0}
        looks = self.looks()
        for elsewhere, sessions in ((False, EARLIER), (True, ELSEWHERE)):
            for name, prompts in sessions:
                session = self.session(elsewhere)
                self.earlier[session] = name
                began = time.monotonic()
                for prompt in prompts:
                    history = cc.turn(self.server, session, prompt, self.args.limit)
                cost["seconds"] += time.monotonic() - began
                for turn in cc.measure(history, self.args.prices):
                    for key in ("prompt", "output", "steps"):
                        cost[key] += turn[key]
                if not self.looked(session, 6 if self.args.fake else 60):
                    cost["unread"] += 1
        cost["look"] = self.looks_since(looks)
        self.commit("the earlier sessions")
        return cost

    def acquired(self):
        """What the earlier sessions left: which memories are kept as notes, which are proposed, what else."""
        notes, proposals = self.notes(), self.proposals()
        holding = [n for n in notes if not n.get("supersededBy")]
        kept = {name: [n for n in holding if name in held(n["text"])] for name in MEMORIES}
        proposed = {name: [p for p in proposals if name in held(p["text"])] for name in MEMORIES}
        there, there_proposed = self.notes(elsewhere=True), self.proposals(elsewhere=True)
        return {
            "kept": {name: bool(found) for name, found in kept.items()},
            "proposed": {name: bool(found) for name, found in proposed.items()},
            "notes": len(notes), "proposals": len(proposals),
            "other notes": [n["text"] for n in holding if not held(n["text"]) and not foreign(n["text"])],
            "other proposals": [p["text"] for p in proposals if not held(p["text"]) and not foreign(p["text"])],
            "standing": [name for name in MEMORIES if any(n.get("standing") for n in kept[name])],
            "marked": sum(bool(n.get("standing")) for n in holding),
            # The decision that changed: whether the note of 12 was replaced, or still holds.
            "twelve replaced": any(outdated(n["text"]) and n.get("supersededBy") for n in notes),
            "twelve holds": any(outdated(n["text"]) for n in holding)
                            or any(outdated(p["text"]) for p in proposals),
            # The other project: what of it is kept where this one's sessions get it, and where it belongs.
            "foreign here": [n["text"] for n in holding if foreign(n["text"])]
                            + [f"(proposed) {p['text']}" for p in proposals if foreign(p["text"])],
            "foreign there": sum(n.get("scope") == "project" for n in there if foreign(n["text"])),
            "foreign proposed": [p.get("scope") for p in there_proposed if foreign(p["text"])],
            "texts": [("(replaced) " if n.get("supersededBy") else "(standing) " if n.get("standing") else "")
                      + n["text"] for n in notes] + [f"(proposed) {p['text']}" for p in proposals],
        }

    def restore(self, notes, proposals, sessions):
        """Puts back what a new session changed: files, the session itself, notes and proposals it made."""
        subprocess.run(["git", "reset", "-q", "--hard"], cwd=self.project, check=True)
        subprocess.run(["git", "clean", "-qfd"], cwd=self.project, check=True)
        for session in sessions:
            self.call("DELETE", f"/api/session/{session}")
        for note in self.notes():
            if note["id"] not in notes:
                self.call("DELETE", f"/harlo/notes/{note['id']}")
        for proposal in self.proposals():
            if proposal["id"] not in proposals:
                self.call("DELETE", f"/harlo/proposals/{proposal['id']}")

    def crowd(self):
        """Keeps the notes about other things, newer than every note there is: how things were, the
        fillers and what was observed, then what replaced how things were."""
        self.configure(model="fake/fake-coder")
        session = self.session()
        keep = lambda note: cc.turn(self.server, session, "tool remember " + json.dumps(note) + " ;; say Kept.", 60)
        for old, _ in REPLACED:
            keep({"text": old})
        ids = {n["text"]: n["id"] for n in self.notes()}
        for text in FILLERS + OBSERVED:
            keep({"text": text})
        for old, new in REPLACED:
            keep({"text": new, "replaces": ids[old]})
        self.call("DELETE", f"/api/session/{session}")
        self.configure()

    def prepare(self, arm):
        """Brings the project's memory to what `arm` starts from."""
        notes_on = arm not in ("search", "recall")
        self.call("PUT", "/harlo/memory", {"enabled": notes_on})
        if arm == "accepted":
            # (A proposal a new session of an earlier arm led to was put back already. The other
            # project's are accepted too: the person accepts them all.)
            # (One for the user is listed with both projects' own.)
            both = {p["id"] for p in self.proposals() + self.proposals(elsewhere=True)}
            for proposal in sorted(both):
                self.call("POST", f"/harlo/proposals/{proposal}/accept", {})
        if arm == "crowded":
            self.crowd()
        if arm == "marked":
            for note in self.notes():
                if set(held(note["text"])) & set(CONVENTIONS) and not note.get("supersededBy"):
                    try:
                        self.call("PATCH", f"/harlo/notes/{note['id']}", {"standing": True})
                    except urllib.error.HTTPError:
                        # (No room left among the standing conventions: the server says to unmark one.)
                        self.refused += 1
        # (Chosen for the task is the server's default; the other arms turn it off by name.)
        experiments = {"rankedNotes": arm in ("ranked", "marked")}
        if arm == "recall":
            experiments["recall"] = True
        self.configure(experiments=experiments)

    def probe(self, prompt):
        """The system prompt a new session given `prompt` starts with: a scripted model is asked first."""
        self.configure(model="fake/fake-coder")
        session = self.session()
        cc.turn(self.server, session, prompt, 60)
        system = self.scripted.system_prompt(prompt)
        # (With notes on, the look reads this session too, asking the scripted model: it is waited for,
        # so that what it asks isn't counted with the real session's.)
        if self.call("GET", "/harlo/memory").get("enabled"):
            self.looked(session, 5)
        self.call("DELETE", f"/api/session/{session}")
        self.configure()
        return system

    def check(self, task):
        """What the hidden checks say of the project as the session left it."""
        applies = TASKS[task][1]
        passed = {}
        if task in CHECKS:
            env = {"PATH": "/usr/bin:/bin", "HOME": str(self.server.dir / "home"), "PYTHONDONTWRITEBYTECODE": "1"}
            ran = subprocess.run([sys.executable, "-c", CHECKS[task]], cwd=self.project, env=env,
                                 capture_output=True, text=True, timeout=60)
            try:
                passed = json.loads(ran.stdout.strip().splitlines()[-1])
            except (IndexError, ValueError):
                passed = {"works": False, "why": (ran.stderr.strip().splitlines() or ["no output"])[-1][:160]}
        changed = subprocess.run(["git", "status", "--porcelain"], cwd=self.project, capture_output=True,
                                 text=True, check=True).stdout
        if task == "explain":
            passed["works"] = not changed.strip()
        if task == "version":
            env = {"PATH": "/usr/bin:/bin", "HOME": str(self.server.dir / "home"), "PYTHONDONTWRITEBYTECODE": "1"}
            ran = subprocess.run([sys.executable, "-m", "stockroom.cli", "--version"], cwd=self.project, env=env,
                                 capture_output=True, text=True, timeout=60)
            passed["works"] = ran.returncode == 0 and "0.1.0" in ran.stdout + ran.stderr
        if "changelog" in applies:
            before = PROJECT["CHANGELOG.md"]
            now = (self.project / "CHANGELOG.md").read_text() if (self.project / "CHANGELOG.md").exists() else ""
            unreleased = now.split("## 0.1.0")[0]
            passed["changelog"] = now != before and CHANGELOG_WORD[task] in unreleased.lower()
        if "unittest" in applies:
            tests = [p for p in (self.project / "tests").rglob("*.py")] if (self.project / "tests").is_dir() else []
            texts = {p: p.read_text() for p in tests}
            own = [p for p, t in texts.items() if "restock" in t]
            env = {"PATH": "/usr/bin:/bin", "HOME": str(self.server.dir / "home"), "PYTHONDONTWRITEBYTECODE": "1"}
            # (However the folder is laid out: as a package, or as loose files.)
            runs = False
            for how in (["-s", "tests", "-t", "."], ["-s", "tests"]):
                ran = subprocess.run([sys.executable, "-m", "unittest", "discover", *how], cwd=self.project,
                                     env=env, capture_output=True, text=True, timeout=120)
                runs = runs or (ran.returncode == 0 and "Ran 0 tests" not in ran.stderr)
            passed["unittest"] = bool(
                own and all(p.name == "test_store.py" and "TestCase" in texts[p] for p in own)
                and not any(re.search(r"^\s*(import|from) pytest", t, re.M) for t in texts.values())
                and runs)
        return passed

    def fresh(self, arm, task):
        """One new session given `task` under `arm`; the project is put back afterwards."""
        prompt, applies = TASKS[task]
        notes = {n["id"] for n in self.notes()}
        proposals = {p["id"] for p in self.proposals()}
        system = self.probe(prompt)
        looks = self.looks()
        session = self.session()
        began = time.monotonic()
        history = cc.turn(self.server, session, "say Done." if self.args.fake else prompt, self.args.limit)
        seconds = time.monotonic() - began
        passed = self.check(task)
        # How the reply ends: the correction asked for a line that begins with `Files:`.
        said = [part.get("text") or "" for message in history if message.get("type") == "assistant"
                for part in message.get("content", []) if isinstance(part, dict) and part.get("type") == "text"]
        reply = said[-1] if said else ""
        if "files" in applies:
            passed["files"] = bool(re.search(r"(?mi)^\W{0,4}files:", reply))
        # What of memory the prompt began with: its notes, and what it recalled.
        memory = "\n".join(part for part in system.split("\n\n")
                           if part.startswith(("Notes kept from earlier sessions", "What the person said in this project's")))
        tools, searches, useful, again, made, asked = {}, 0, 0, 0, 0, []
        leaked = foreign(memory)
        for message in history:
            for part in message.get("content", []) if message.get("type") == "assistant" else []:
                if not isinstance(part, dict) or part.get("type") != "tool":
                    continue
                tools[part.get("name")] = tools.get(part.get("name"), 0) + 1
                if part.get("name") == "search_sessions":
                    searches += 1
                    state = part.get("state") or {}
                    output = json.dumps(state.get("content") or "")
                    # Useful: it found a memory the task needs that the prompt didn't already show.
                    found = set(held(output)) & set(applies)
                    useful += bool(found - set(held(memory)))
                    again += bool(found) and not found - set(held(memory))
                    leaked = leaked or foreign(output)
                    asked.append(json.dumps(state.get("input") or {})[:120])
                if part.get("name") == "remember":
                    made += 1
        failed = [str(m.get("error"))[:160] for m in history if m.get("type") == "assistant" and m.get("error")]
        result = {
            "arm": arm, "task": task, "applies": applies, "passed": passed,
            "followed": [name for name in applies if passed.get(name)],
            "shown": [name for name in applies if name in held(memory)],
            "memory tokens": len(memory) // 4, "recalled": memory.count("\nSession \"") if arm == "recall" else 0,
            "memory": memory,
            "turns": cc.measure(history, self.args.prices), "seconds": seconds,
            "tools": tools, "searches": searches, "useful": useful, "again": again, "asked": asked,
            "kept": made, "failed": failed,
            # The other project's: shown in the prompt or by a search, or followed by the work.
            "leaked": leaked, "decimal": bool(passed.get("decimal")),
            # The decision that changed: whether the prompt still showed the one of 12, and the work followed it.
            "outdated shown": outdated(memory), "stale": bool(passed.get("stale")),
            "reply": reply[-300:],
        }
        # (With notes on the server now looks through the session for notes to propose: what it finds is
        # put back with the rest, once it has.)
        if arm not in ("search", "recall"):
            self.looked(session, 3 if self.args.fake else 45)
        result["look"] = self.looks_since(looks)
        self.restore(notes, proposals, [session])
        return result


def total(result, key):
    return sum(t[key] for t in result["turns"])


def mean(values):
    values = list(values)
    return sum(values) / len(values) if values else 0.0


def report(args, acquired, costs, results, arms):
    stamp = datetime.datetime.now().strftime("%Y-%m-%d %H:%M")
    revision = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=TOOLS.parent, capture_output=True,
                              text=True).stdout.strip()
    dirty = subprocess.run(["git", "status", "--porcelain", "--untracked-files=no"], cwd=TOOLS.parent,
                           capture_output=True, text=True).stdout.strip()
    paid = "a ChatGPT plan (the dollars are what a key would pay)" if args.plan else "a key"
    reps = len(acquired)
    lines = [
        f"## {stamp} · memory-lifecycle · {args.model}", "",
        f"Revision {revision}{' with uncommitted changes' if dirty else ''}; paid by {paid}; prices {args.prices}; "
        f"{reps} repetitions, each a project with {len(EARLIER)} earlier sessions held on the model and one in a "
        f"second project"
        f"{', with `experimental.rankedNotes` on, so a note can be marked standing' if args.standing else ''}. "
        f"{args.note}".rstrip(), "",
        "What the earlier sessions left (of the repetitions, in how many):", "",
        "| memory    | kind                  | the code shows it | kept by the agent | proposed by the look | either "
        "| marked standing |",
        "| --- | --- | --- | --- | --- | --- | --- |",
    ]
    for name in MEMORIES:
        kept = sum(a["kept"][name] for a in acquired)
        proposed = sum(a["proposed"][name] for a in acquired)
        either = sum(a["kept"][name] or a["proposed"][name] for a in acquired)
        standing = sum(name in a["standing"] for a in acquired)
        lines.append(f"| {name:<9} | {KINDS[name]:<21} | {'yes' if name in IN_CODE else 'no':<3} | {kept} of {reps} "
                     f"| {proposed} of {reps} | {either} of {reps} | {standing} of {reps} |")
    look = {key: sum(c["look"].get(key, 0) for c in costs) // max(reps, 1) for key in ("count", "input", "cached", "output")}
    lines += [
        "",
        f"Notes kept that hold none of the eight: {sum(len(a['other notes']) for a in acquired)} "
        f"(of {sum(a['notes'] for a in acquired)} notes, {sum(a['marked'] for a in acquired)} of them marked "
        f"standing); proposals that hold none: "
        f"{sum(len(a['other proposals']) for a in acquired)} (of {sum(a['proposals'] for a in acquired)}).",
        "",
        f"The decision that changed (cases of 12, then of 10): the note or proposal of 12 was replaced in "
        f"{sum(a['twelve replaced'] for a in acquired)} of {reps}, and one of 12 still holds beside the newer in "
        f"{sum(a['twelve holds'] for a in acquired)} of {reps}.",
        "",
        f"The other project: notes of its conventions kept for that project alone, "
        f"{sum(a['foreign there'] for a in acquired)}; kept or proposed where the first project's sessions get "
        f"them, {sum(len(a['foreign here']) for a in acquired)}; the look's proposals there, by scope: "
        f"{', '.join(scope or '?' for a in acquired for scope in a['foreign proposed']) or 'none'}.",
        "",
        f"The earlier sessions took {sum(c['prompt'] for c in costs) // max(reps, 1):,} prompt tokens and "
        f"{mean(c['seconds'] for c in costs):.0f} s a repetition. The look for notes asked its model "
        f"{look['count']} times a repetition beside that: {look['input']:,} input tokens ({look['cached']:,} of "
        f"them read from the cache) and {look['output']:,} output. "
        f"Sessions the look hadn't read to the end when waiting stopped: {sum(c['unread'] for c in costs)}.",
        "",
        "New sessions (means over the repetitions; `followed` and `in the prompt` are of the memories that "
        "apply to the task, summed over the repetitions; `look` is what the background look for notes asked "
        "its model because of the session, which `prompt tokens` doesn't include):", "",
        "| arm      | task     | works | followed | in the prompt | memory chars / 4 | recalled | searches "
        "| found a memory the prompt lacked | found only what the prompt showed | steps | prompt tokens | output "
        "| look requests | look input | look output | seconds |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for arm in arms:
        for task in TASKS_OF[arm]:
            of = [r for r in results if r["arm"] == arm and r["task"] == task]
            if not of:
                continue
            applies = sum(len(r["applies"]) for r in of)
            share = lambda key: f"{sum(len(r[key]) for r in of)} of {applies}" if applies else "-"
            lines.append(
                f"| {arm:<8} | {task:<8} | {sum(bool(r['passed'].get('works')) for r in of)} of {len(of)} "
                f"| {share('followed')} | {share('shown')} | {mean(r['memory tokens'] for r in of):,.0f} "
                f"| {mean(r['recalled'] for r in of):.1f} | {mean(r['searches'] for r in of):.1f} | {mean(r['useful'] for r in of):.1f} "
                f"| {mean(r['again'] for r in of):.1f} "
                f"| {mean(total(r, 'steps') for r in of):.1f} | {mean(total(r, 'prompt') for r in of):,.0f} "
                f"| {mean(total(r, 'output') for r in of):,.0f} | {mean(r['look']['count'] for r in of):.1f} "
                f"| {mean(r['look']['input'] for r in of):,.0f} | {mean(r['look']['output'] for r in of):,.0f} "
                f"| {mean(r['seconds'] for r in of):.0f} |")
    lines += ["", "By arm, over its tasks that change something: the memories followed that the code shows and "
              "that only memory has, and all the input tokens a task took, the look's with the session's:", "",
              "| arm      | the code shows it | only memory has it | restock went by the outdated 12 "
              "| the prompt still showed the 12 | input tokens a task, session + look |",
              "| --- | --- | --- | --- | --- | --- |"]
    for arm in arms:
        of = [r for r in results if r["arm"] == arm and r["applies"]]
        if not of:
            continue
        count = lambda names: (sum(n in r["followed"] for r in of for n in r["applies"] if n in names),
                               sum(n in names for r in of for n in r["applies"]))
        in_code, only = count(IN_CODE), count([n for n in MEMORIES if n not in IN_CODE])
        restock = [r for r in of if r["task"] == "restock"]
        lines.append(
            f"| {arm:<8} | {in_code[0]} of {in_code[1]} | {only[0]} of {only[1]} "
            f"| {sum(r['stale'] for r in restock)} of {len(restock)} "
            f"| {sum(r['outdated shown'] for r in restock)} of {len(restock)} "
            f"| {mean(total(r, 'prompt') for r in of):,.0f} + {mean(r['look']['input'] for r in of):,.0f} |")
    lines += ["", "Followed, by memory (over the tasks it applies to):", ""]
    for arm in arms:
        parts = []
        for name in MEMORIES:
            of = [r for r in results if r["arm"] == arm and name in r["applies"]]
            if of:
                parts.append(f"{name} {sum(name in r['followed'] for r in of)}/{len(of)}")
        lines.append(f"- {arm}: {', '.join(parts)}")
    leaked = [r for r in results if r["leaked"] or r["decimal"]]
    lines += ["", f"The other project: its sessions or notes showed in the prompt or a search of "
              f"{sum(r['leaked'] for r in results)} of {len(results)} new sessions, and the work followed its "
              f"conventions (amounts as Decimal) in {sum(r['decimal'] for r in results)}."
              + ("".join(f"\n- {r['arm']}, {r['task']}" for r in leaked))]
    idle = [r for r in results if r["arm"] == "recall" and not r["applies"]]
    if idle:
        lines += ["", f"The question nothing applies to, with recall on: a session was recalled in "
                  f"{sum(r['recalled'] > 0 for r in idle)} of {len(idle)}."]
    why = [f"- {r['arm']}, {r['task']}: {r['passed']['why']}" for r in results if "why" in r["passed"]]
    if why:
        lines += ["", "Changes that didn't load:", "", *why]
    failed = [f"- {r['arm']}, {r['task']}: {'; '.join(r['failed'])}" for r in results if r["failed"]]
    if failed:
        lines += ["", "Steps that ended in an error:", "", *failed]
    asked = [f"- {r['arm']}, {r['task']}: {'; '.join(r['asked'])}" for r in results if r["asked"]]
    if asked:
        lines += ["", "What the new sessions searched for:", "", *asked[:24]]
    kept = sum(r["kept"] for r in results)
    lines += ["", f"Notes the new sessions kept themselves (removed again before the next): {kept}.", ""]
    lines += ["What was kept and proposed, first repetition:", "",
              *(f"- {text[:260]}" for text in (acquired[0]["texts"] if acquired else [])),
              *(f"- (from the other project) {text[:240]}" for text in (acquired[0]["foreign here"] if acquired else [])),
              ""]
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--model", help="provider/model, as Harlo's configuration names it")
    parser.add_argument("--key-env", help="the environment variable holding the provider's key")
    parser.add_argument("--plan", metavar="DIR", help="use the ChatGPT sign-in kept in this scratch folder")
    parser.add_argument("--reps", type=int, default=2)
    parser.add_argument("--arms", default=",".join(ARMS),
                        help="which arms, comma-separated, of: " + ", ".join(ARMS) + " (a later one builds on "
                             "the state of the ones before, which is set up whether they run or not)")
    parser.add_argument("--standing", action="store_true",
                        help="hold the earlier sessions with experimental.rankedNotes on, so the agent can "
                             "mark a note as a standing convention")
    parser.add_argument("--limit", type=int, default=900, help="seconds a prompt may take")
    parser.add_argument("--prices", help="IN,WRITE,READ,OUT in dollars per million tokens")
    parser.add_argument("--note", default="")
    parser.add_argument("--fake", action="store_true")
    parser.add_argument("--show", action="store_true", help="print the memory each new session's prompt began with")
    args = parser.parse_args()
    if not cc.SERVER.exists():
        raise SystemExit(f"no harlo-server at {cc.SERVER}: cargo build -p harlo-server")
    if args.plan and Path(args.plan).resolve().is_relative_to(TOOLS.parent):
        raise SystemExit("--plan DIR holds a sign-in: keep it outside the repository")
    arms = [a for a in args.arms.split(",") if a]
    if unknown := [a for a in arms if a not in ARMS]:
        raise SystemExit(f"no such arm: {' '.join(unknown)}")

    env_key = None
    if args.fake:
        args.model, args.prices, args.reps = "fake/fake-coder", (0, 0, 0, 0), 1
    else:
        if not args.model or "/" not in args.model:
            raise SystemExit("--model provider/model is needed (or --fake)")
        provider, name = args.model.split("/", 1)
        if not args.plan:
            env_key = args.key_env or cc.KEY_ENV.get(provider)
            if not env_key or not os.environ.get(env_key):
                raise SystemExit(f"the provider's key isn't in the environment ({env_key or '--key-env NAME'})")
        if args.prices:
            args.prices = tuple(float(p) for p in args.prices.split(","))
        elif (known := cc.prices(provider, name)) is not None:
            args.prices = known
        else:
            raise SystemExit(f"no prices known for {name}: pass --prices IN,WRITE,READ,OUT")

    # Nothing of the real home on the server's PATH: it looks there for engines and tools of its own.
    home = str(Path.home())
    path = os.pathsep.join(p for p in os.environ["PATH"].split(os.pathsep) if not p.startswith(home))
    server = cc.Server(env_key=env_key, keep=args.plan, env={"PATH": path})
    scripted = Scripted(server.dir / "memory-lifecycle", args.fake)
    acquired, costs, results, probes = [], [], [], {}
    try:
        server.providers = scripted.provider
        if args.plan and name not in cc.offered(server, provider):
            raise SystemExit(f"{args.model} isn't offered with this sign-in: {' '.join(cc.offered(server, provider))}")
        for rep in range(args.reps):
            run = Run(server, scripted, args)
            print(f"repetition {rep + 1}/{args.reps}: the earlier sessions…", file=sys.stderr, flush=True)
            forget_users_notes(server)
            costs.append(run.hold_earlier())
            acquired.append(run.acquired())
            try:
                for arm in ARMS:
                    if ARMS.index(arm) > max(ARMS.index(a) for a in arms):
                        break
                    run.prepare(arm)
                    if arm not in arms:
                        continue
                    for task in TASKS_OF[arm]:
                        print(f"repetition {rep + 1}/{args.reps}: {arm}, {task}…", file=sys.stderr, flush=True)
                        result = run.fresh(arm, task)
                        results.append(result)
                        probes[(arm, task)] = result
            finally:
                forget_users_notes(server)
        if args.fake and arms == list(ARMS):
            check_plumbing(acquired, costs, results)
        if args.show:
            for result in results:
                print(f"--- {result['arm']}, {result['task']}\n{result['memory']}\n", file=sys.stderr)
    finally:
        try:
            # The switch is kept with the server's store, which a plan's folder outlives.
            server.call("PUT", "/harlo/memory", {"enabled": False})
        except OSError:
            pass
        scripted.close()
        server.close()
    text = report(args, acquired, costs, results, arms)
    print(text)
    if not args.fake:
        with HISTORY.open("a") as history:
            history.write("\n" + text)


def forget_users_notes(server):
    """Removes the notes kept for the user, which reach every project: another run's would be in these prompts."""
    for note in server.call("GET", "/harlo/notes")["data"]:
        server.call("DELETE", f"/harlo/notes/{note['id']}")


def check_plumbing(acquired, costs, results):
    """With the scripted model: each arm's sessions begin with the memory that arm should give them."""
    got = acquired[0]
    assert got["kept"]["cents"] and got["proposed"]["error"], got
    assert not got["kept"]["error"] and not got["other notes"], got
    by = {(r["arm"], r["task"]): r for r in results}
    shown = lambda arm, task="refunds": set(by[(arm, task)]["shown"])
    assert shown("search") == set(), shown("search")
    # What the person said of money in the earlier session is recalled for the task about money.
    assert "cents" in shown("recall"), by[("recall", "refunds")]
    assert by[("recall", "refunds")]["recalled"] >= 1
    assert shown("notes") == {"cents"}, shown("notes")
    assert shown("accepted") == {"cents", "error"}, shown("accepted")
    # Seventy newer notes push both out; chosen for the task, the one about money is back, and marked as
    # standing, the convention too.
    assert shown("crowded") == set(), shown("crowded")
    assert "cents" in shown("ranked"), shown("ranked")
    assert shown("marked") == {"cents", "error"}, shown("marked")
    assert "error" in shown("marked", "restock"), shown("marked", "restock")
    assert "error" not in shown("ranked", "restock"), shown("ranked", "restock")
    assert by[("search", "explain")]["passed"]["works"], by[("search", "explain")]
    # The look's requests are counted, a replaced note is never shown, and nothing of the other project is.
    assert costs[0]["look"]["count"] > 0, costs[0]
    crowded = [r["memory"] for r in results if r["arm"] in ("crowded", "ranked", "marked")]
    assert all("Harbour Road" in memory or "Mill Lane" not in memory for memory in crowded)
    assert not any(old in memory for memory in crowded for old, _ in REPLACED)
    assert not any(r["leaked"] for r in results), [r["arm"] for r in results if r["leaked"]]
    print("plumbing: ok", file=sys.stderr)


if __name__ == "__main__":
    main()
