#!/usr/bin/env python3
"""Measures Harlo's window while a session changes fast, on the graphics card.

    tools/parley-lab/burst.py [--rounds 2] [--turns 150]

Build the two programs as compare.py says. The display, the private server and
the way frames and input are timed are compare.py's too. In each window:

  history   opens a session of --turns turns and scrolls back to its first
            prompt with 10 notches every 30 ms, which loads its history page
            by page
  follow    an answer of about 100 KB streams in, 1000 pieces a second,
            while the window follows the end
  read      the same, while the wheel scrolls through earlier answers

and says how long each wheel notch waited for its frame, how long the window
stood still and when, and what it cost. Each phase's start is told on stderr
with the window's process, for a profiler to attach to.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import threading
import time

import compare
from compare import REPO, call, cpu, memory, prompt, spread

SECTIONS = 120


def newest(sandbox, session):
    """The session's newest answer, if it's finished."""
    found = call(sandbox, "GET", f"/api/session/{session}/message?limit=10&order=desc")["data"]
    answer = next((m for m in found if m.get("type") == "assistant"), None)
    return answer["id"] if answer and (answer.get("time") or {}).get("completed") else None


def settled(sandbox, session, before, timeout=60):
    """Waits until the session ends with a finished answer after `before`."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        now = newest(sandbox, session)
        if now and now != before:
            return
        time.sleep(0.1)
    raise SystemExit(f"session {session} didn't answer")


def build(sandbox, turns):
    folder = {"location": {"directory": sandbox["PROJECT"]}}
    scripts = {f"Explain part {t + 1}": [[["say", compare.answer(t, 4)]]] for t in range(turns)}
    scripts["Pour it"] = [[["pace", "1"], ["say", compare.answer(0, SECTIONS)]]]
    with open(os.path.join(sandbox["DIR"], "scripts.json"), "w") as f:
        json.dump(scripts, f)
    made = {}
    for title, count in (("History", turns), ("Follow", 12), ("Read", 12)):
        session = call(sandbox, "POST", "/api/session", folder)["data"]["id"]
        for n in range(count):
            before = newest(sandbox, session)
            prompt(sandbox, session, f"Explain part {n + 1}")
            settled(sandbox, session, before)
        call(sandbox, "PATCH", f"/api/session/{session}", {"title": title})
        made[title] = session
    return made


class Window(compare.Window):
    def __init__(self, *args):
        super().__init__(*args)
        # Off: it writes out every message in full, which costs more than
        # the messages do here.
        self.extra_env["HARLO_TRACE"] = "0"

    def phase(self, name, act):
        """What `act` cost the window, and how its frames and input fared."""
        start, used, began = self.wire.mark(), cpu(self.pid), time.time()
        # For whoever wants to look at the process meanwhile.
        print(f"{name} in process {self.pid}", file=sys.stderr, flush=True)
        act()
        took, used = time.time() - began, cpu(self.pid) - used
        (shown, handed), wheels = self.wire.frames(start), self.wire.pointer(b"axis", start)
        gaps = [b - a for a, b in zip(shown, shown[1:])]
        out = {"seconds": took, "cpu_percent": 100 * used / took, "frames": len(shown),
               # Where the window stood still: when, after the start, and for how long.
               "still": [[round(a - shown[0]), round(b - a)] for a, b in zip(shown, shown[1:]) if b - a > 33.4],
               "gaps": spread(gaps), "over_33ms": sum(g > 33.4 for g in gaps),
               "over_100ms": sum(g > 100 for g in gaps), "pss": memory(self.pid)["Pss"]}
        if wheels:
            out["wheel_to_frame"] = spread(compare.answers(wheels, handed))
        return out

    def pour(self, session, meanwhile):
        """Has the long answer stream in, doing `meanwhile` until it's there."""
        there, before = threading.Event(), newest(self.sandbox, session)

        def wait():
            settled(self.sandbox, session, before, timeout=120)
            there.set()

        prompt(self.sandbox, session, "Pour it")
        threading.Thread(target=wait, daemon=True).start()
        while not there.is_set():
            meanwhile()
        time.sleep(1)

    def measure(self, sessions):
        out = {"mode": self.mode}
        self.middle = (self.size[0] * 0.6, self.top + self.size[1] * 0.45)
        out["open"] = self.open("History")
        self.compositor.move(*self.middle)
        time.sleep(1)

        def back():
            for _ in range(250):
                self.compositor.wheel(-10)
                time.sleep(compare.GAP)
            time.sleep(1)

        out["history"] = self.phase("history", back)
        self.picture("history")
        for title in ("Follow", "Read"):
            self.open(title)
            self.compositor.move(*self.middle)
            time.sleep(1)
            turn = {"n": 0}

            def read():
                # Away from the end first, then up and down above it.
                turn["n"] += 1
                n = turn["n"]
                self.compositor.wheel(-3 if n < 40 else (1 if n // 40 % 2 else -1))
                time.sleep(compare.GAP)

            idle = lambda: time.sleep(compare.GAP)  # noqa: E731
            out[title.lower()] = self.phase(title.lower(), lambda: self.pour(
                sessions[title], read if title == "Read" else idle))
            self.picture(title.lower())
        return out


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--turns", type=int, default=150)
    parser.add_argument("--modes", default="parley,native")
    parser.add_argument("--binary", default=f"{REPO}/target/mcp/release/harlo")
    parser.add_argument("--server", default=f"{REPO}/target/release/harlo-server")
    parser.add_argument("--out", default=f"{REPO}/target/parley-compare/burst")
    args = parser.parse_args()
    os.makedirs(args.out, exist_ok=True)
    sandbox = dict(line.split("=", 1) for line in subprocess.run(
        [f"{REPO}/tools/sandbox.sh"], env=dict(os.environ, HARLO_SERVER_BIN=args.server),
        capture_output=True, text=True, check=True).stdout.split())
    runs = []
    try:
        sessions = build(sandbox, args.turns)
        for number in range(args.rounds):
            modes = args.modes.split(",")
            for mode in modes if number % 2 == 0 else modes[::-1]:
                screen = compare.Compositor((1400, 900), 144)
                window = Window(mode, (1400, 900), sandbox, screen, args.binary, args.out)
                try:
                    window.start()
                    run = {"round": number + 1, **window.measure(sessions)}
                    runs.append(run)
                    print(json.dumps(run), flush=True)
                finally:
                    log = getattr(window, "wire", None)
                    if log and os.path.exists(log.path):
                        shutil.copy(log.path, f"{args.out}/{number + 1}-{mode}.log")
                    window.stop()
                    screen.stop()
    finally:
        subprocess.run([f"{REPO}/tools/sandbox.sh", "stop", sandbox["DIR"]], check=False)
        with open(f"{args.out}/runs.json", "w") as f:
            json.dump(runs, f, indent=1)


if __name__ == "__main__":
    main()
