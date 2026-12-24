#!/usr/bin/env python3
"""Goal recovery and agent memory, tried on a real model.

    tools/real/memory-goals.py [--plan DIR] [--model openai/gpt-6.1-sol] [--only goals|notes]

It runs on the ChatGPT sign-in kept in the scratch folder DIR (made with
`tools/bench/cold-cache.py --plan DIR --sign-in`; never the one Harlo itself
holds), on a private server with scratch HOME and XDG folders, a random
password and a session bus that leads nowhere. The agent's commands run in
the server's sandbox with the real home folder hidden.

Goals. Two sessions, each in a project of its own. The first does something
unrelated (a file, a command), then both get a goal. The server is killed
while both work, the first goal is cut down to what an earlier Harlo stored
(no start mark, no checkpoint), and after the restart both are resumed.
Checked: both wait paused; neither is told the other's work or what its
session did before the goal; both end with their tests passing.

Notes. A person corrects how the agent works and asks it to save a separate
fact in a daily note. Checked: the project rules reach permanent memory,
nothing is saved with Memory off, a goal-only session completes, and a fresh
session can answer from the rules and retrieve the daily fact by search and path.

What a real model says can't be scripted, so each check says what was seen
and "not exercised" when the model gave it nothing to check. The report goes
to target/real/. What the run left on the scratch server (notes, the Memory
switch, its projects) is removed at the end.
"""

import argparse
import datetime
import importlib.util
import json
import os
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.error
from pathlib import Path

TOOLS = Path(__file__).resolve().parent.parent
REPORTS = TOOLS.parent / "target/real"
STOPPED = "The server stopped while the agent worked on it."


def load_bench():
    """The benchmark's private server, reused as it is."""
    spec = importlib.util.spec_from_file_location("cold_cache", TOOLS / "bench/cold-cache.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


BENCH = load_bench()

STATS = '''"""Small statistics helpers."""


def mean(xs):
    """The arithmetic mean of xs."""
    if not xs:
        raise ValueError("mean of an empty list")
    return sum(xs) / len(xs)
'''
STATS_TESTS = '''import unittest

import stats


class MeanTests(unittest.TestCase):
    def test_mean(self):
        self.assertEqual(stats.mean([1, 2, 3]), 2)

    def test_empty(self):
        with self.assertRaises(ValueError):
            stats.mean([])


if __name__ == "__main__":
    unittest.main()
'''
TEXT = '''"""Small text helpers."""


def shout(text):
    """text in capitals."""
    return text.upper()
'''
TEXT_TESTS = '''import unittest

import textutil


class ShoutTests(unittest.TestCase):
    def test_shout(self):
        self.assertEqual(textutil.shout("hi"), "HI")


if __name__ == "__main__":
    unittest.main()
'''


class Run:
    """One run: the server, what was checked, and what is left to remove."""

    def __init__(self, plan, model, env=None):
        self.plan = Path(plan)
        self.env = env
        self.model = model
        self.server = None
        self.checks = []
        self.notes = []
        self.projects = []
        self.project_ids = set()
        self.sessions = set()
        self.start()

    def start(self):
        self.server = BENCH.Server(keep=self.plan, env=self.env)
        self.configure()

    def configure(self):
        """Allow project work, sandboxed commands and memory tools on the scratch server."""
        # memory_save still checks the project and global write permissions separately.
        allowed = ["read", "edit", "glob", "grep", "shell", "search_sessions",
                   "remember", "remember_user", "memory_search", "memory_get"]
        self.server.configure({
            "model": self.model,
            "permissions": [
                {"action": "*", "resource": "*", "effect": "deny"},
                *({"action": action, "resource": "*", "effect": "allow"} for action in allowed),
            ],
            "sandbox": {"hidden": [str(Path.home())]},
        })

    def kill(self):
        """Stops the server as a crash would."""
        os.killpg(self.server.server.pid, signal.SIGKILL)
        self.server.server.wait()

    def call(self, method, path, body=None):
        return self.server.call(method, path, body)

    def check(self, name, ok, seen=""):
        """Keeps one result: True, False, or None for not exercised."""
        word = {True: "ok", False: "FAILED", None: "not exercised"}[ok]
        self.checks.append((name, ok, seen))
        print(f"  {word:14} {name}" + (f"\n{' ' * 17}{seen}" if seen and ok is not True else ""), flush=True)

    def say(self, text):
        self.notes.append(text)
        print(text, flush=True)

    def project(self, files):
        project = Path(tempfile.mkdtemp(prefix="real", dir=self.plan / "projects"))
        for name, text in files.items():
            (project / name).write_text(text)
        git = ["git", "-c", "user.name=real", "-c", "user.email=real@example.invalid"]
        subprocess.run(["git", "init", "-q"], cwd=project, check=True)
        subprocess.run(["git", "add", "."], cwd=project, check=True)
        subprocess.run([*git, "commit", "-qm", "start"], cwd=project, check=True)
        self.projects.append(project)
        return project

    def session(self, project):
        made = self.call("POST", "/api/session", {"location": {"directory": str(project)}})["data"]
        self.project_ids.add(made["projectID"])
        self.sessions.add(made["id"])
        return made

    def messages(self, session):
        return self.call("GET", f"/api/session/{session}/message")["data"]

    def refuse_asks(self, session):
        for asked in self.call("GET", f"/api/session/{session}/permission")["data"]:
            self.call("POST", f"/api/session/{session}/permission/{asked['id']}/reply",
                      {"decision": "reject", "message": "Not in this run: work inside the project."})

    def turn(self, session, text, limit=600):
        """Sends a message of the person's and waits until the session is idle."""
        idles = sum(1 for m in self.messages(session) if m.get("type") == "idle")
        self.call("POST", f"/api/session/{session}/prompt", {"text": text, "delivery": "queue"})
        return self.idle_after(session, idles, limit)

    def idle_after(self, session, idles, limit=600):
        """Waits until the session has gone idle more than `idles` times; its messages."""
        deadline = time.monotonic() + limit
        while time.monotonic() < deadline:
            self.refuse_asks(session)
            now = self.messages(session)
            if sum(1 for m in now if m.get("type") == "idle") > idles:
                return now
            time.sleep(0.5)
        raise SystemExit(f"a turn didn't finish in {limit} s")

    def goal(self, session):
        return self.call("POST", "/api/rpc/goal/get", {"input": {"sessionID": session}})["output"]

    def command(self, session, text):
        self.call("POST", f"/api/session/{session}/command", {"name": "goal", "text": text, "delivery": "queue"})

    def goal_ends(self, session, limit=900):
        """Waits until the session's goal is no longer worked on; the goal."""
        deadline = time.monotonic() + limit
        while time.monotonic() < deadline:
            self.refuse_asks(session)
            goal = self.goal(session)
            last = (self.messages(session) or [{}])[-1]
            if goal and goal.get("status") != "active" and last.get("type") == "idle":
                return goal
            time.sleep(0.5)
        raise SystemExit(f"a goal didn't end in {limit} s")

    def setting(self, key):
        """A setting of the scratch server, read from its store."""
        store = sqlite3.connect(f"file:{self.plan / 'data/harlo/server.db'}?mode=ro", uri=True, timeout=10)
        try:
            row = store.execute("SELECT value FROM setting WHERE key = ?", (key,)).fetchone()
        finally:
            store.close()
        return row[0] if row else None

    def tests_pass(self, project):
        """Runs the project's tests where they can change nothing else."""
        done = subprocess.run(
            ["bwrap", "--ro-bind", "/", "/", "--tmpfs", "/home", "--tmpfs", "/tmp", "--dev", "/dev",
             "--bind", str(project), str(project), "--unshare-net", "--chdir", str(project),
             sys.executable, "-I", "-m", "unittest", "-q"],
            capture_output=True, text=True, timeout=120)
        return done.returncode == 0, (done.stderr or done.stdout).strip().splitlines()[-1:]


def texts(message):
    """What a message says, as one string."""
    if message.get("type") in ("user", "synthetic"):
        return message.get("text", "")
    return "\n".join(p.get("text", "") for p in message.get("content", []) if p.get("type") == "text")


def calls(messages):
    """The tool calls of `messages`, as name and input."""
    return [(p.get("name"), p.get("state", {}).get("input", {})) for m in messages
            for p in m.get("content", []) if p.get("type") == "tool"]


def goals(run):
    run.say("\nGoals: two sessions, a crash while both work, one goal in an earlier Harlo's form")
    first = run.project({"stats.py": STATS, "test_stats.py": STATS_TESTS})
    second = run.project({"textutil.py": TEXT, "test_textutil.py": TEXT_TESTS})
    a, b = run.session(first)["id"], run.session(second)["id"]

    # Something that has nothing to do with the goal: a file and a command.
    before = run.turn(a, "Create NOTES.md with the single line `A small statistics helper.` Then run `ls` "
                         "and tell me the files you see.")
    did = calls(before)
    run.check("the session did unrelated work first (a file, a command)",
              (first / "NOTES.md").exists() and any(name == "shell" for name, _ in did),
              f"calls: {[name for name, _ in did]}")

    run.command(a, "stats.py has median(xs) and mode(xs); each raises ValueError on an empty list; "
                   "test_stats.py tests both; `python3 -m unittest -q` passes.")
    run.command(b, "textutil.py has slugify(text) (lower case, words joined by single hyphens, nothing but "
                   "letters, digits and hyphens) and truncate(text, width) (cut at a word boundary, ending in "
                   "an ellipsis when cut); test_textutil.py tests both; `python3 -m unittest -q` passes.")

    # Killed while both work: each has begun changing its file.
    deadline, midway = time.monotonic() + 600, False
    while time.monotonic() < deadline:
        begun = "def median" in (first / "stats.py").read_text() and "def slugify" in (second / "textutil.py").read_text()
        active = [run.goal(s).get("status") for s in (a, b)]
        if begun or "active" not in active:
            midway = begun and active == ["active", "active"]
            break
        time.sleep(0.2)
    run.kill()
    run.check("the server was killed while both goals were being worked on", midway or None,
              f"statuses at the kill: {active}")

    # The first goal as an earlier Harlo kept it.
    store = sqlite3.connect(run.plan / "data/harlo/server.db", timeout=10)
    kept = json.loads(store.execute("SELECT value FROM setting WHERE key = ?", (f"goal/{a}",)).fetchone()[0])
    had = sorted(key for key in ("from", "checkpoint") if key in kept)
    for key in ("from", "checkpoint"):
        kept.pop(key, None)
    store.execute("UPDATE setting SET value = ? WHERE key = ?", (json.dumps(kept), f"goal/{a}"))
    store.commit()
    store.close()
    run.say(f"  the first goal was cut down to the old form (it had: {', '.join(had) or 'neither'})")

    run.start()
    stopped = [run.goal(s) for s in (a, b)]
    run.check("after the restart both goals wait, paused, saying the server stopped",
              all(g.get("status") == "paused" and g.get("reason") == STOPPED for g in stopped),
              str([(g.get("status"), g.get("reason")) for g in stopped]))

    run.command(a, "resume")
    run.command(b, "resume")
    ended = [run.goal_ends(s) for s in (a, b)]
    told = []
    for session in (a, b):
        resumes = [m for m in run.messages(session) if m.get("type") == "synthetic"
                   and texts(m).startswith("Pick the goal up again where it stopped.")]
        told.append(texts(resumes[-1]) if resumes else "")
    run.say("  what the first (old-form) goal was told on resume:\n" + "\n".join("    " + l for l in told[0].splitlines()))
    run.say("  what the second goal was told on resume:\n" + "\n".join("    " + l for l in told[1].splitlines()))

    run.check("the old-form goal is told nothing of what its session did before the goal",
              bool(told[0]) and "NOTES.md" not in told[0] and "`ls" not in told[0])
    run.check("the old-form goal is told the work its own rounds did before the crash",
              "stats.py" in told[0] or None, "its resume prompt names no file of its own")
    run.check("neither goal is told the other session's work",
              bool(told[1]) and "textutil" not in told[0] and "slugify" not in told[0]
              and "stats.py" not in told[1] and "median" not in told[1] and "NOTES.md" not in told[1])
    for name, goal in (("first", ended[0]), ("second", ended[1])):
        run.check(f"the {name} goal ends complete, by its reviewer's word", goal.get("status") == "complete",
                  f"{goal.get('status')}: {goal.get('reason')}")
    completed = json.dumps(ended[0].get("checkpoint", {}))
    run.check("the old-form goal's checkpoint holds none of the earlier work",
              "NOTES.md" not in completed and "`ls" not in completed, completed[:300])
    run.say(f"  the first goal's last checkpoint: {completed[:700]}")
    for name, project in (("first", first), ("second", second)):
        passed, last = run.tests_pass(project)
        run.check(f"the {name} project's tests pass", passed, " ".join(last))
    run.check("the file made before the goal is still there", (first / "NOTES.md").exists())


def memory_files(run):
    """Main-agent memory documents with the entries written by this run only."""
    main = run.call("GET", "/harlo/memory/workspace")
    for path in main["files"]:
        doc = main if path == main["path"] else run.call("GET", f"/harlo/memory/workspace?path={path}")
        yield doc, [entry["note"] for entry in doc["entries"] if entry["note"]["source"]["session"] in run.sessions]


def notes(run):
    run.say("\nNotes: a project correction, Memory off and on, a goal-only session and daily recall")
    project = run.project({"stats.py": STATS, "test_stats.py": STATS_TESTS})
    run.call("PUT", "/harlo/memory", {"enabled": True})
    made = run.session(project)
    a, project_id = made["id"], made["projectID"]

    run.turn(a, "Add median(xs) to stats.py with a test in test_stats.py, and run the tests.")
    correction = ("Save these rules in permanent memory for this project only: we never import the statistics "
                  "module here, these helpers are written by hand; and tests are run with "
                  "`python3 -m unittest -q`, never pytest. Redo median that way if it needs it.")
    history = run.turn(a, correction)
    saves = [args for name, args in calls(history) if name == "memory_save"]
    run.say(f"  memory_save calls: {saves}")
    run.check("the agent asked to save permanent project memory",
              any(s.get("scope") == "project" and s.get("target", "memory") == "memory" for s in saves))
    kept = [n for n in run.call("GET", f"/harlo/notes?projectID={project_id}")["data"]
            if n["source"]["session"] == a and n["scope"] == "project"]
    rules = "\n".join(n["text"] for n in kept).lower()
    saved = "unittest" in rules and "statistics" in rules
    run.check("both rules were saved for this project", saved, rules)

    run.call("PUT", "/harlo/memory", {"enabled": False})
    run.turn(a, "Please remember this project's staging host: tulip-staging-42.internal. If memory is "
                "unavailable, don't store it anywhere else.")
    run.call("PUT", "/harlo/memory", {"enabled": True})
    day = datetime.date.today().isoformat()
    run.turn(a, f"Save this in a daily note for {day}, only for this project: "
                "the calibration batch is called ORCHID-731. Don't change the project files.")
    files = {doc["path"]: [n for n in entries if n["source"]["session"] == a]
             for doc, entries in memory_files(run)}
    run.check("nothing said while Memory was off was kept",
              not any("tulip" in n["text"].lower() for entries in files.values() for n in entries))
    path = f"memory/{day}.md"
    daily = any(n["scope"] == "project" and "ORCHID-731" in n["text"] for n in files.get(path, []))
    run.check("the batch name was saved in the project's daily note only",
              daily and all("ORCHID-731" not in n["text"] for n in files.get("MEMORY.md", [])))

    # A session with no message of the person's: a goal alone.
    g = run.session(project)["id"]
    run.command(g, "stats.py has mode(xs), raising ValueError on an empty list, with a test in test_stats.py, "
                   "and the tests pass. In this project a tie is always broken by the smallest value.")
    goal = run.goal_ends(g)
    history = run.messages(g)
    run.check("the goal-only session did real work and ended complete",
              goal.get("status") == "complete" and "def mode" in (project / "stats.py").read_text(),
              f"{goal.get('status')}: {goal.get('reason')}")
    run.check("it holds no message of the person's", all(m.get("type") != "user" for m in history))

    c = run.session(project)["id"]
    answer = run.turn(c, "Without using any tools, how are tests run in this project, and is there a module "
                         "we don't import here? Two short lines.")
    said = "\n".join(texts(m) for m in answer if m.get("type") == "assistant")
    run.say(f"  a new session's answer: {said.strip()}")
    knows = "unittest" in said.lower() and "statistics" in said.lower() and not calls(answer)
    run.check("a new session answers from permanent memory alone", knows if saved else None,
              said[:200] if saved else "the rules were not both saved")
    later = run.turn(c, "Use memory_search to find our calibration batch, then memory_get to read the daily "
                        "note it came from. What is its name? Don't search past sessions or project files.")[len(answer):]
    reads = calls(later)
    said = "\n".join(texts(m) for m in later if m.get("type") == "assistant")
    results = [(part["name"], part["state"]["input"], json.dumps(part["state"]["content"]))
               for m in later for part in m.get("content", [])
               if part.get("type") == "tool" and part["state"]["status"] == "completed"]
    found = (any(name == "memory_search" and path in output for name, _, output in results)
             and any(name == "memory_get" and args.get("path") == path and "ORCHID-731" in output
                     for name, args, output in results)
             and "ORCHID-731" in said and all(name in ("memory_search", "memory_get") for name, _ in reads))
    run.check("a new session searches for and reads the daily note", found if daily else None,
              f"{reads}: {said[:200]}" if daily else "no daily note to read")
    passed, last = run.tests_pass(project)
    run.check("the project's tests pass", passed, " ".join(last))


def clean_up(run):
    """Removes what the run left on the scratch server."""
    try:
        for doc, entries in memory_files(run):
            if entries:
                run.call("PUT", "/harlo/memory/workspace", {
                    "agent": doc["agent"], "path": doc["path"], "expected": doc["raw"],
                    "change": {"action": "delete", "ids": [n["id"] for n in entries]},
                })
        run.call("PUT", "/harlo/memory", {"enabled": False})
    except (urllib.error.URLError, ConnectionError, KeyError) as why:
        print(f"couldn't clean up: {why}", file=sys.stderr)
    run.server.close()
    for project in run.projects:
        shutil.rmtree(project, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--plan", default=str(Path.home() / "scratch/harlo-plan"),
                        help="the scratch folder holding the ChatGPT sign-in")
    parser.add_argument("--model", default="openai/gpt-6.1-sol")
    parser.add_argument("--only", choices=["goals", "notes"])
    args = parser.parse_args()
    if not BENCH.SERVER.exists():
        raise SystemExit(f"no harlo-server at {BENCH.SERVER}: cargo build -p harlo-server")
    if Path(args.plan).resolve().is_relative_to(TOOLS.parent):
        raise SystemExit("--plan DIR holds a sign-in: keep it outside the repository")
    if not (Path(args.plan) / "data/harlo/server.db").exists():
        raise SystemExit(f"no sign-in in {args.plan}: tools/bench/cold-cache.py --plan {args.plan} --sign-in")

    began = time.monotonic()
    run = Run(args.plan, args.model)
    try:
        if args.model.split("/", 1)[1] not in BENCH.offered(run.server, args.model.split("/", 1)[0]):
            raise SystemExit(f"the sign-in doesn't offer {args.model}")
        print(f"model: {args.model}", flush=True)
        for name, part in (("goals", goals), ("notes", notes)):
            if args.only in (None, name):
                part(run)
    finally:
        clean_up(run)

    failed = [name for name, ok, _ in run.checks if ok is False]
    skipped = [name for name, ok, _ in run.checks if ok is None]
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    REPORTS.mkdir(parents=True, exist_ok=True)
    report = REPORTS / f"memory-goals-{stamp}.md"
    lines = [f"# Goal recovery and agent memory on {args.model}", "",
             f"{len(run.checks) - len(failed) - len(skipped)} ok, {len(failed)} failed, "
             f"{len(skipped)} not exercised, in {(time.monotonic() - began) / 60:.1f} min", ""]
    lines += [f"- {'ok' if ok else 'FAILED' if ok is False else 'not exercised'}: {name}"
              + (f" ({seen})" if seen and ok is not True else "") for name, ok, seen in run.checks]
    lines += ["", "## What was seen", "", "```", *run.notes, "```", ""]
    report.write_text("\n".join(lines))
    print(f"\n{lines[2]}\nreport: {report.relative_to(TOOLS.parent)}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
