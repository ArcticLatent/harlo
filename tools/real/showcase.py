#!/usr/bin/env python3
"""Real work in the real window, kept to look at afterwards.

    tools/real/showcase.py up    [--dir DIR] [--mode dark] [--size wide]
    tools/real/showcase.py work  [--dir DIR] [--models gpt,opus] [--only name,…]
    tools/real/showcase.py shots [LABEL] [--dir DIR] [--modes dark,light] [--sizes wide,narrow]
    tools/real/showcase.py down  [--dir DIR]
    tools/real/showcase.py reset [--dir DIR]
    tools/real/showcase.py clear [--dir DIR]

Where tools/real/features.py tries each feature through the server's API,
this uses Harlo as a person does: sample projects, sessions started in the
window on two real models, their cards answered with clicks, and what the
window then shows checked against the files. The sessions stay, and `shots`
photographs them for a design critique.

Everything is in the scratch folder DIR (default ~/scratch/harlo-plan, the
folder with the benchmark's own ChatGPT sign-in): a private server with a
scratch HOME and XDG folders, a random password and a session bus that leads
nowhere, and the window on an invisible display with a scratch HOME of its
own. The sample projects are in /var/tmp/harlo-show, outside the home folder.

The models:

    gpt   openai/gpt-6.2-sol on the scratch ChatGPT sign-in. Commands run in
          the sandbox with the real home hidden.
    opus  Claude Opus through the server's Claude Agent, as tools/verify/real.py
          sets it up: the real Claude Code with a scratch HOME, given only the
          current access token (read, never refreshed).

Whatever a model asks to do outside its project is refused, by a watcher that
answers such requests before the window does.

`up` starts the server and a window and leaves them running (`down` stops
them); `work` runs the scenarios, starting both when they aren't up; `reset`
puts the sample projects back as they began and archives what was done in
them; `clear` archives every session on the scratch server that isn't one of the sample
projects' (earlier runs' leftovers), so the sidebar shows this work only. The report goes to target/real/, the pictures taken while working
to target/real/showcase/, and `shots`' pictures to
.impeccable/critique/shots/<date>-<LABEL>/.
"""

import argparse
import base64
import datetime
import html
import importlib.util
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import threading
import time
import traceback
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
TOOLS = HERE.parent
ROOT = TOOLS.parent
VERIFY = TOOLS / "verify"
sys.path[:0] = [str(VERIFY), str(VERIFY / "scenarios")]

from driver import Failed, Harlo  # noqa: E402
from _common import COMPOSER_NEW, composer, send, settings, sidebar  # noqa: E402
import real  # noqa: E402

REPORTS = ROOT / "target/real"
SIZES = {"wide": (1588, 947), "narrow": (1000, 760)}

GPT = "openai/gpt-6.2-sol"
# The models by the name `--models` takes: the server's ID, and the words
# the window's model menu is filtered with.
MODELS = {"gpt": {"id": GPT, "filter": "6.2 sol", "name": "GPT-6.2 Sol"},
          "opus": {"id": None, "filter": "opus", "name": "Opus"}}

# The tools Harlo's own agent uses without asking. Commands ask, so the
# window's approval card has something to show; the rest of the turn's
# commands are then answered by the scenario.
ALLOWED = ["read", "edit", "glob", "grep", "question", "subagent", "skill", "webfetch", "websearch",
           "todowrite", "execute", "search_sessions", "remember", "lsp"]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


BENCH = load("cold_cache", TOOLS / "bench/cold-cache.py")
PROJECTS = load("showcase_projects", HERE / "showcase_projects.py")


def path_without_home():
    """PATH without the real home's folders: a scratch server looks programs up there."""
    home = str(Path.home())
    return ":".join(p for p in os.environ["PATH"].split(":") if p and not p.startswith(home))


# Where the sample projects are made: outside the home folder. Claude Code reads the
# instruction files of every folder above the one it works in, so a project under the
# real home would hand it the real `~/.claude/CLAUDE.md`, scratch HOME or not.
SHOW = Path("/var/tmp/harlo-show")


class Stage:
    """The private server and the window following it."""

    def __init__(self, folder):
        self.dir = Path(folder)
        self.show = SHOW
        self.file = self.dir / "stage.json"
        self.info = {}
        self.h = None

    # ---- the server ------------------------------------------------------

    def up(self):
        """Starts the server unless it's up; what it's reached by."""
        if self.file.exists():
            self.info = json.loads(self.file.read_text())
            try:
                self.call("GET", "/api/info")
                return self.info
            except (urllib.error.URLError, ConnectionError, OSError):
                self.info = {}
        if not (self.dir / "data/harlo/server.db").exists():
            raise SystemExit(f"no sign-in in {self.dir}: tools/bench/cold-cache.py --plan {self.dir} --sign-in")
        self.show.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.claude()
        server = BENCH.Server(keep=self.dir, env={"PATH": path_without_home()})
        # (Starting it writes an empty configuration; ours goes over that.)
        self.configure()
        self.info = {"url": f"http://127.0.0.1:{server.port}", "password": server.password,
                     "server_pid": server.server.pid}
        self.save()
        return self.info

    def save(self):
        self.file.write_text(json.dumps(self.info, indent=2))
        self.file.chmod(0o600)

    def claude(self):
        """Puts the real Claude Code's wrapper where the server and the window run `claude`."""
        setup, why = real.Setup.find()
        if not setup:
            print(f"no Claude models: {why}", flush=True)
            return
        home = self.dir / "home"
        (self.dir / "bin").mkdir(exist_ok=True)
        wrapper = self.dir / "bin/claude"
        wrapper.write_text(real.WRAPPER.format(credentials=real.CREDENTIALS, home=str(home), claude=setup.claude))
        wrapper.chmod(0o700)
        # The scratch folder itself is under the real home (so are the worktrees the server
        # makes in it): the real home's instruction files are left unread from there too.
        real_home = str(Path.home())
        settings = home / ".claude/settings.json"
        settings.parent.mkdir(parents=True, exist_ok=True)
        have = json.loads(settings.read_text()) if settings.exists() else {}
        have["claudeMdExcludes"] = [f"{real_home}/.claude/**", f"{real_home}/CLAUDE.md", f"{real_home}/CLAUDE.local.md"]
        settings.write_text(json.dumps(have, indent=2))

    def configure(self, rules=(), **extra):
        """Writes the server's configuration; it's read again for every turn.

        `rules` come after the usual ones, so they decide where they match.
        """
        config = {
            "model": GPT,
            "permissions": [
                {"action": "*", "resource": "*", "effect": "ask"},
                *({"action": action, "resource": "*", "effect": "allow"} for action in ALLOWED),
                *({"action": rule[0], "resource": rule[1], "effect": rule[2]} for rule in rules),
            ],
            "sandbox": {"hidden": [str(Path.home())]},
            "experimental": {"todo": True},
            "websearch": {"provider": "random"},
            "mcp": {"servers": {"rates": {"type": "local", "codemode": False,
                                          "command": ["python3", "-I", str(self.show / "rates.py")]}}},
            **extra,
        }
        (self.dir / "config/harlo").mkdir(parents=True, exist_ok=True)
        (self.dir / "config/harlo/harlo.json").write_text(json.dumps(config, indent=2))

    def call(self, method, path, body=None, timeout=60):
        auth = base64.b64encode(f"harlo:{self.info['password']}".encode()).decode()
        request = urllib.request.Request(
            self.info["url"] + path, method=method,
            data=None if body is None else json.dumps(body).encode(),
            headers={"Authorization": f"Basic {auth}", "Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=timeout) as response:
            raw = response.read()
        return json.loads(raw) if raw else None

    def data(self, path):
        got = self.call("GET", path)
        return got["data"] if isinstance(got, dict) and "data" in got else got

    # ---- the window ------------------------------------------------------

    def window(self, shots, mode="dark", size="wide", name="show", scale=1):
        """Starts a window following the server; the driver for it."""
        self.up()
        logical = SIZES[size]
        h = Harlo(f"{name}-{mode}-{size}", str(shots), size=(logical[0] * scale, logical[1] * scale), shared=True,
                  env={"HARLO_GUI_ATTACH": json.dumps({"dir": str(self.dir), "url": self.info["url"],
                                                       "password": self.info["password"],
                                                       "project": str(self.show)}),
                       **({"SLINT_SCALE_FACTOR": str(scale)} if scale != 1 else {})},
                  preferences={"appearance": mode})
        h.start()
        h.size = logical
        self.h = h
        return h

    def attach(self, shots):
        """The driver for the window `up` left running."""
        h = Harlo("show", str(shots))
        h.state_file = self.info["gui_state"]
        for line in h.gui("env").splitlines():
            key, _, value = line.partition("=")
            h.info[key] = value
        h.mcp = f"http://127.0.0.1:{h.info['mcp_port']}/mcp"
        h.window = h.call("list_windows")["windowHandles"][0]
        h.size = tuple(self.info.get("size") or SIZES["wide"])
        self.h = h
        return h

    def down(self):
        if not self.file.exists():
            return
        self.info = json.loads(self.file.read_text())
        state = self.info.get("gui_state")
        if state and os.path.exists(state):
            subprocess.run([sys.executable, str(TOOLS / "gui-drive.py"), "stop"],
                           env=dict(os.environ, HARLO_GUI_STATE=state), check=False, capture_output=True)
        pid = self.info.get("server_pid")
        if pid and ours(pid, self.dir):
            try:
                os.killpg(pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
        self.file.unlink()


def claude_offered(stage):
    return any((m.get("providerID") or m.get("provider")) == "claude-agent" for m in stage.data("/api/model"))


def connect_claude(stage, h):
    """Connects Claude Code on the stage's server, as a person does in Settings → Providers."""
    if claude_offered(stage):
        return True
    settings(h, "Providers")
    h.settle(2.0)
    deadline = time.monotonic() + 120
    try:
        while time.monotonic() < deadline and not claude_offered(stage):
            row = h.find(None, role=None, where=lambda e: (e.label or "").startswith("Harlo’s server")
                         or (e.label or "").startswith("Harlo's server"))
            near = (lambda e: abs(e.y - row[0].y) < 40) if row else (lambda e: True)
            for label in ("Check again", "Connect"):
                if h.find(label, role="Button", where=near):
                    h.click(label, role="Button", where=near)
                    break
            h.settle(3.0)
    finally:
        h.key("Escape")
        h.wait_gone("Search settings", role="TextInput")
    return claude_offered(stage)


# ---- working ---------------------------------------------------------------


def texts(message):
    """What a message says: its text parts, joined."""
    content = message.get("content")
    if isinstance(content, str):
        return content
    return "\n".join(p.get("text", "") for p in content or [] if p.get("type") == "text") or message.get("text", "")


def said(messages):
    """What the agent said in `messages`."""
    return "\n".join(texts(m) for m in messages if m.get("type") == "assistant").strip()


def tools(messages, name=None):
    """The tool calls in `messages`, of the tool `name` or all of them."""
    return [p for m in messages for p in (m.get("content") or []) if isinstance(p, dict)
            and p.get("type") == "tool" and (name is None or p.get("name") in ([name] if isinstance(name, str) else name))]


def done(part):
    state = part.get("state", {})
    return (state.get("status") or state.get("type")) == "completed"


class Answerer(threading.Thread):
    """Answers what the models ask to do, as the person at the window would.

    Anything reaching outside the session's project is refused at once. The
    rest is allowed once, except in a session a scenario holds: there the
    next requests wait for the scenario to click in the window (two minutes
    at most).
    """

    def __init__(self, stage):
        super().__init__(daemon=True)
        self.stage = stage
        self.held = {}      # session → how many requests the window answers
        self.hold_new = 0   # and how many in a session not seen before
        self.seen = {}      # request → when it was first seen
        self.asked = []     # (session, the request, what was answered)
        self.folders = {}
        self.stopping = threading.Event()
        self.lock = threading.Lock()

    def hold(self, session, count):
        with self.lock:
            self.held[session] = count

    def folder(self, session):
        if session not in self.folders:
            self.folders[session] = self.stage.data(f"/api/session/{session}")["location"]["directory"]
        return self.folders[session]

    def outside(self, ask):
        """Whether a request reaches outside its session's project."""
        if ask.get("action") == "external_directory":
            return True
        home = str(Path.home())
        allowed = (self.folder(ask["sessionID"]), str(self.stage.show), str(self.stage.dir / "data/harlo/worktree"))
        text = " ".join(str(r) for r in ask.get("resources") or [])
        for word in re.findall(r"[~/][^\s\"'`;|&<>()]*", text):
            if word.startswith("~") or word.startswith(home) or word.startswith("/root"):
                if not word.startswith(allowed):
                    return True
        return "../.." in text

    def run(self):
        while not self.stopping.is_set():
            try:
                for session in list(self.stage.data("/api/session/active")):
                    for ask in self.stage.data(f"/api/session/{session}/permission"):
                        self.answer(session, ask)
            except (urllib.error.URLError, ConnectionError, OSError, KeyError, ValueError):
                pass
            self.stopping.wait(0.4)

    def answer(self, session, ask):
        first = self.seen.setdefault(ask["id"], time.monotonic())
        with self.lock:
            self.held.setdefault(session, self.hold_new)
        if self.outside(ask):
            body = {"decision": "reject", "message": "Stay inside the project folder."}
        else:
            with self.lock:
                if self.held.get(session, 0) > 0 and time.monotonic() - first < 120:
                    return
            body = {"decision": "once"}
        try:
            self.stage.call("POST", f"/api/session/{session}/permission/{ask['id']}/reply", body)
            self.asked.append((session, ask, body["decision"]))
        except urllib.error.HTTPError:
            pass  # the window answered it first

    def taken(self, session):
        """A request in a held session was answered in the window."""
        with self.lock:
            self.held[session] = max(0, self.held.get(session, 0) - 1)


class Sess:
    """One session, followed through the server while the window shows it."""

    def __init__(self, work, sid, project):
        self.w, self.id, self.project = work, sid, project
        self.mark = 0
        self.idle_mark = 0

    def messages(self):
        return self.w.stage.data(f"/api/session/{self.id}/message")

    def idles(self, messages=None):
        return sum(1 for m in (messages or self.messages()) if m.get("type") == "idle")

    def remember(self):
        now = self.messages()
        self.mark, self.idle_mark = len(now), self.idles(now)

    def send(self, text):
        """Types a message into the session's composer and sends it."""
        self.remember()
        send(self.w.h, text)

    def busy(self):
        return self.id in self.w.stage.data("/api/session/active")

    def wait(self, limit=600, until=None):
        """Waits for the run to end (or for `until`); the messages since the last send."""
        deadline = time.monotonic() + limit
        while time.monotonic() < deadline:
            now = self.messages()
            if until and until(now[self.mark:]):
                return now[self.mark:]
            if not until and self.idles(now) > self.idle_mark and not self.busy():
                return now[self.mark:]
            time.sleep(0.5)
        new = self.messages()[self.mark:]
        for part in tools(new)[-5:]:
            state = part.get("state", {})
            self.w.say(f"    at the end: {part.get('name')} {json.dumps(state.get('input'))[:200]} -> "
                       f"{json.dumps(state.get('content') or state.get('error'))[:300]}")
        if not until:
            self.w.stage.call("POST", f"/api/session/{self.id}/interrupt")
        raise TimeoutError(f"the session wasn't {'there' if until else 'idle'} after {limit} s")

    def turn(self, text, limit=600):
        self.send(text)
        return self.wait(limit)

    def title(self):
        return self.w.stage.data(f"/api/session/{self.id}").get("title") or ""

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.project, capture_output=True, text=True).stdout


class Work:
    """One model's scenarios in the window."""

    def __init__(self, stage, h, answerer, key, shots):
        self.stage, self.h, self.answerer, self.key = stage, h, answerer, key
        self.model = MODELS[key]
        self.shots = shots
        self.checks, self.notes, self.taken = [], [], []
        self.scene = ""
        self.projects = {name: stage.show / name for name in PROJECTS.PROJECTS}

    # ---- the record ------------------------------------------------------

    def check(self, name, ok, seen=""):
        """Keeps one result: True, False, or None for not exercised."""
        ok = None if ok is None else bool(ok)
        word = {True: "ok", False: "FAILED", None: "not exercised"}[ok]
        self.checks.append((f"{self.key} {self.scene}: {name}", ok, str(seen)))
        print(f"  {word:14} {self.scene}: {name}" + (f"\n{' ' * 17}{str(seen)[:600]}" if seen and ok is not True else ""),
              flush=True)

    def say(self, text):
        self.notes.append(text)
        print(text, flush=True)

    def cap(self, name, what):
        """A picture of the window now, with what it shows."""
        self.h.settle(0.6)
        path = self.h.shot(f"{self.key}-{self.scene}-{name}")
        self.taken.append((os.path.relpath(path, ROOT), what))
        return path

    # ---- the composer's chips ---------------------------------------------

    def chips(self):
        """The composer's chips, left to right: (folder,) agent, effort, model."""
        h = self.h
        effort = h.find(None, role="Button", where=lambda e: e.label.startswith("Effort"))
        if not effort:
            raise Failed("no effort chip")
        row = effort[0].y
        return sorted(h.find(None, role="Button", where=lambda e: abs(e.y - row) < 4 and abs(e.h - effort[0].h) < 4),
                      key=lambda e: e.x)

    def chip(self, which):
        chips = self.chips()
        at = next(i for i, e in enumerate(chips) if e.label.startswith("Effort"))
        return {"folder": chips[0] if at >= 2 else None, "agent": chips[at - 1], "effort": chips[at],
                "model": chips[at + 1]}[which]

    def press(self, element):
        self.h.click(element.label, role="Button", where=lambda e: abs(e.x - element.x) < 3 and abs(e.y - element.y) < 3)

    def pick_folder(self, project):
        h = self.h
        chip = self.chip("folder")
        if chip.label == project:
            return
        self.press(chip)
        h.settle(0.6)
        h.click(project, role="Button", where=lambda e: e.y > chip.y + 20)
        h.until(f"the {project} folder", lambda: self.chip("folder").label == project, timeout=10)

    def pick_agent(self, agent):
        h = self.h
        chip = self.chip("agent")
        if chip.label == agent:
            return
        self.press(chip)
        h.settle(0.6)
        h.click(agent, role="Button", where=lambda e: abs(e.y - chip.y) > 20)
        h.until(f"the {agent} agent", lambda: self.chip("agent").label == agent, timeout=10)

    def pick_model(self, key=None):
        """Chooses the model from the composer's model chip; the name the chip then shows."""
        h = self.h
        model = MODELS[key or self.key]
        chip = self.chip("model")
        if model["name"].lower() in chip.label.lower():
            return chip.label
        self.press(chip)
        h.fill("Filter models", model["filter"])
        h.settle(0.8)
        match = lambda e: (e.role == "Button" and model["name"].lower() in e.label.lower()
                           and abs(e.y - chip.y) > 20 and "healthcare" not in e.label.lower())
        h.wait(None, role="Button", where=match, timeout=30)
        h.click(None, role="Button", where=match)
        h.until("the model chosen", lambda: model["name"].lower() in self.chip("model").label.lower(), timeout=15)
        return self.chip("model").label

    # ---- sessions ---------------------------------------------------------

    def begin(self, project, prompt, agent=None, cap=None, window_asks=0):
        """Starts a session from the start screen: the folder, the model, the agent, the message.

        The window answers the session's first `window_asks` requests.
        """
        h = self.h
        self.answerer.hold_new = window_asks
        folder = str(self.projects[project])
        before = {s["id"] for s in self.stage.data("/api/session")}
        h.key("ctrl+n")
        h.wait(COMPOSER_NEW, role="TextInput", timeout=15)
        self.pick_folder(project)
        self.pick_model()
        # (The start screen keeps the agent chosen last.)
        self.pick_agent(agent or "Build")
        h.fill(COMPOSER_NEW, prompt)
        if cap:
            self.cap(*cap)
        h.key("Return")
        made = []

        def new():
            made[:] = [s for s in self.stage.data("/api/session")
                       if s["id"] not in before and s["location"]["directory"] == folder and not s.get("parentID")]
            return bool(made)

        h.until("the new session", new, timeout=30)
        with self.answerer.lock:
            self.answerer.held[made[0]["id"]] = max(self.answerer.held.get(made[0]["id"], 0), window_asks)
            self.answerer.hold_new = 0
        return Sess(self, made[0]["id"], Path(folder))

    def open(self, session):
        """Shows `session` again, from the sidebar."""
        h = self.h
        title = session.title()
        # (A project shows its newest sessions; the filter finds any.)
        h.fill("Filter sessions", title[:24])
        h.settle(0.8)
        try:
            h.click(title, role="Button", where=sidebar)
            h.wait(None, role="Text", where=lambda e: e.label == title and e.x > 340 and 40 < e.y < 100, timeout=15)
        finally:
            h.fill("Filter sessions", "")
        h.click(None, role="TextInput", where=composer)
        h.settle(0.8)

    def tidy(self):
        """Leaves the window as a scenario expects it: no menu or sheet open, no panel, few tabs."""
        h = self.h
        for _ in range(3):
            h.key("Escape")
        if h.find("Search settings", role="TextInput"):
            h.key("Escape")
        # (A panel's close button is larger than a tab's.)
        for close in h.find(None, role="Button", where=lambda e: e.label.startswith("Close ") and e.y < 34
                            and e.w > 20):
            h.click(close.label, role="Button")
        tabs = h.find(None, role="Tab", where=lambda e: e.y < 34)
        for tab in tabs[:max(0, len(tabs) - 4)]:
            if h.find("Close " + tab.label, role="Button"):
                h.click("Close " + tab.label, role="Button")

    def rail(self, e):
        """Whether an element is on the row of panel tabs or the bar along the bottom."""
        return (40 < e.y < 85 and e.x > 60) or e.y > self.h.size[1] - 45

    def panel(self, name):
        """Opens (or closes) a panel from the tabs over the chat."""
        self.h.click(name, role="Button", where=self.rail)
        self.h.settle(1.0)

    def shows(self, text, what):
        """Checks that the window shows some of what the agent said."""
        words = [w for w in re.findall(r"[A-Za-z_][A-Za-z_0-9]{6,}", text)]
        rare = sorted(set(words), key=lambda w: (-len(w), words.index(w)))[:6]
        seen = [w for w in rare if self.h.says(w)]
        self.check(what, bool(seen) if rare else None, f"none of {rare} on screen")

    def sandboxed(self, project, *argv, limit=120):
        """Runs a check of the project's files where they can't reach anything else."""
        ran = subprocess.run(
            ["bwrap", "--ro-bind", "/", "/", "--tmpfs", "/home", "--tmpfs", "/tmp", "--dev", "/dev", "--bind",
             str(project), str(project), "--unshare-net", "--chdir", str(project), *argv],
            capture_output=True, text=True, timeout=limit)
        return ran.returncode, (ran.stdout + ran.stderr).strip()

    def tests(self, project):
        """Whether the project's tests pass, and their last line."""
        argv = (["python3", "-I", "-m", "unittest", "-q"] if (project / "ledger").exists()
                else ["node", "--test"])
        code, out = self.sandboxed(project, *argv)
        return code == 0, out[-300:]

    def window_answers(self, session, count=1):
        self.answerer.hold(session.id, count)


# ---- the scenarios ---------------------------------------------------------
# Each takes the model's Work. The tools are named as Harlo's own agent
# names them and as Claude Code does.

KINDS = {
    "read": {"read", "glob", "grep", "Read", "Glob", "Grep"},
    "shell": {"shell", "Bash"},
    "edit": {"edit", "write", "apply_patch", "Edit", "Write", "MultiEdit"},
    "todo": {"todowrite", "TodoWrite"},
    "subagent": {"subagent", "Task", "Agent"},
    "webfetch": {"webfetch", "WebFetch"},
    "websearch": {"websearch", "WebSearch"},
    "question": {"question", "AskUserQuestion"},
    "skill": {"skill", "Skill"},
}


def used(messages, kind):
    return [p for p in tools(messages) if p.get("name") in KINDS[kind]]


def names(messages):
    return [p.get("name") for p in tools(messages)]


def tour(w):
    """A session from the start screen: the model reads the project and answers; the session gets a title."""
    h = w.h
    s = w.begin("ledger", "Give me a short tour of this project: what it does, how its files fit together and "
                          "how to run its tests. Read the code first, and keep it under 200 words.",
                cap=("start", "The start screen: the project, agent, effort and model chosen, a message typed"))
    h.wait("Stop", role="Button", timeout=30)
    w.cap("working", "A session just started: the message sent, the agent at work")
    new = s.wait()
    w.check("the model read the project before answering", bool(used(new, "read") or used(new, "shell")), names(new))
    w.check("and answered", len(said(new)) > 150, said(new)[:200])
    w.shows(said(new), "the window shows the answer")
    h.until("a title", lambda: s.title() not in ("", "Untitled session", "New session"), timeout=60)
    w.say(f"    title: {s.title()!r}")
    w.check("the session got a title of its own", bool(h.find(s.title(), role=None, where=sidebar)), s.title())
    w.cap("answered", "The first answer: tool calls folded above it, the session titled in the sidebar and its tab")
    return s


FIX = {
    "gpt": ("ledger", "March's total comes out far too low: `python3 -m ledger data/sample.csv --monthly` says "
                      "about 115 for a month with 1,250.00 of rent in it. Find the bug, fix it, add a test that "
                      "would have caught it, and run the tests.", "money.py"),
    "opus": ("tidepool", "The README of this project and the comment in src/tides.js say a tide at 07:05 shows as "
                         "\"07:05\", but the page shows \"7:05\". Find the bug, fix it, add a test that would have "
                         "caught it, and run the tests with `node --test`.", "tides.js"),
}


def fix(w):
    """A bug found and fixed: the command asks first and is allowed in the window; the Changes panel shows the diff."""
    h = w.h
    project, prompt, changed = FIX[w.key]
    s = w.begin(project, prompt, window_asks=1)
    h.wait("Allow once", role="Button", timeout=420)
    w.cap("approval", "A command waiting for approval: what it is, and Allow once, Always allow, Deny")
    asked = w.stage.data(f"/api/session/{s.id}/permission")
    w.say(f"    asked: {json.dumps(asked)[:300]}")
    h.click("Allow once")
    w.answerer.taken(s.id)
    new = s.wait(limit=900)
    w.check("a command asked leave and ran once allowed", bool(asked) and any(done(p) for p in used(new, "shell")),
            names(new))
    passed, line = w.tests(s.project)
    w.check("the project's tests pass afterwards", passed, line)
    w.check(f"{changed} was changed", changed in s.git("status", "--short"), s.git("status", "--short"))
    w.shows(said(new), "the window shows what was done")
    w.cap("fixed", "The fix reported: the tool calls it took, then the summary")
    w.panel("Changes")
    h.wait(changed, role=None, where=lambda e: e.x > h.size[0] / 2, timeout=20)
    w.cap("changes", "The Changes panel: this session's changes and the uncommitted ones")
    h.click(changed, role=None, where=lambda e: e.x > h.size[0] / 2 and e.role != "Tab")
    h.settle(1.0)
    w.check("the Changes panel lists the file and opens its diff", h.says(changed))
    w.cap("diff", "A changed file's diff in the Changes panel")
    w.panel("Changes")
    return s


def deny(w):
    """A command refused with a reason: it doesn't run, and the agent does what the reason says instead."""
    h = w.h
    s = w.begin("ledger", "Run `git log --oneline -3` and tell me what the last commit was.", window_asks=1)
    h.wait("Allow once", role="Button", timeout=300)
    h.click("Deny with a reason…")
    h.settle(0.6)
    reason = "No git commands here. Read .git/HEAD with your read tool and tell me the branch instead."
    field = h.find(None, role="TextInput", where=lambda e: e.label.startswith("Tell "))
    h.fill(field[0].label, reason)
    w.cap("reason", "Denying with a reason: what to do instead, typed under the request")
    h.key("Return")
    w.answerer.taken(s.id)
    new = s.wait()
    ran = [p for p in used(new, "shell") if done(p)]
    w.check("the refused command did not run", not ran, names(new))
    w.check("the agent did what the reason said", "main" in said(new), said(new)[:300])
    w.cap("denied", "After a refusal with a reason: the call marked refused, the agent carrying on as told")

    # "Always allow" saves the approval: the same kind of command doesn't ask again.
    w.window_answers(s, 1)
    s.send("Now run the tests with `python3 -m unittest -q` and tell me how many ran.")
    h.wait("Always allow", role="Button", timeout=300)
    h.click("Always allow")
    w.answerer.taken(s.id)
    new = s.wait()
    w.check("allowed for good, the command ran", any(done(p) for p in used(new, "shell")), names(new))
    before = len(w.answerer.asked)
    w.window_answers(s, 1)
    new = s.turn("Run `python3 -m unittest -q` once more and tell me the result in one line.")
    w.window_answers(s, 0)
    again = [a for _, a, _ in w.answerer.asked[before:] if a.get("sessionID") == s.id]
    w.check("and the same command didn't ask again", any(done(p) for p in used(new, "shell")) and not again
            and not w.stage.data(f"/api/session/{s.id}/permission"), f"{len(again)} asks")
    return s


ASK = {
    "gpt": ("tidepool", "I'd like `height` in src/tides.js to be able to show feet as well as metres. Before you "
                        "write anything, ask me with your question tool which unit should be the default, with "
                        "the options Metres and Feet. Then write it with a test and run `node --test`.",
            "Feet", "src/tides.js", "ft"),
    "opus": ("ledger", "I'd like `format_cents` in ledger/money.py to take a currency symbol. Before you write "
                       "anything, ask me with your question tool where the symbol goes, with the options Before "
                       "the amount and After the amount. Then write it with a test and run the tests.",
             "After the amount", "ledger/money.py", "symbol"),
}


def question(w):
    """The agent asks the person with a question card; the answer is clicked in the window and used."""
    h = w.h
    project, prompt, answer, path, mark = ASK[w.key]
    s = w.begin(project, prompt)
    h.wait(answer, role=None, where=lambda e: e.x > 340, timeout=420)
    w.cap("asked", "A question card: the question, its options, and a place for another answer")
    h.click(answer, role=None, where=lambda e: e.x > 340)
    h.settle(0.5)
    if h.find("Send answer", role="Button"):
        w.cap("chosen", "The question card with an option chosen, before sending")
        h.click("Send answer")
    new = s.wait(limit=900)
    w.check("the agent asked with its question tool", bool(used(new, "question")), names(new))
    text = (s.project / path).read_text()
    w.check("and wrote what the answer called for", mark in text, text[-300:])
    passed, line = w.tests(s.project)
    w.check("the project's tests pass afterwards", passed, line)
    w.cap("answered", "After the answer: the question with what was chosen, and the work that followed")
    return s


TODO = {
    "gpt": ("ledger", "Do these three things, and keep a todo list while you work: add `largest(entries, n)` to "
                      "ledger/report.py (the n most expensive entries), add `average_by_category(entries)` there "
                      "(whole cents), and add a test for each. Run the tests at the end.", "largest"),
    "opus": ("tidepool", "Do these three things, and keep a todo list while you work: add `isRising(tides, now)` "
                         "to src/tides.js (true when the next tide is a high one), add `span(tides)` there (the "
                         "minutes between the first and last tide), and add a test for each. Run `node --test` at "
                         "the end.", "isRising"),
}


def todos(w):
    """A todo list kept while working: the strip above the composer and the Todos panel."""
    h = w.h
    project, prompt, mark = TODO[w.key]
    s = w.begin(project, prompt)
    s.wait(limit=300, until=lambda new: bool(used(new, "todo")))
    h.settle(1.5)
    w.cap("working", "A todo list while the agent works: its progress above the composer")
    w.panel("Todos")
    w.cap("panel", "The Todos panel while the agent works: what is done, what is under way, what is left")
    new = s.wait(limit=900)
    lists = used(new, "todo")
    last = (lists[-1].get("state", {}).get("input", {}).get("todos") if lists else None) or []
    w.say(f"    todo lists written: {len(lists)}; the last: {json.dumps(last)[:300]}")
    w.check("the agent kept a todo list and finished it",
            len(lists) >= 2 and all(t.get("status") == "completed" for t in last), json.dumps(last)[:300])
    w.check("the Todos panel shows its items", bool(last) and h.says(last[0].get("content", "")[:20]),
            last[0].get("content") if last else "no list")
    passed, line = w.tests(s.project)
    w.check("the work was done and the tests pass", passed and mark in "".join(
        p.read_text() for p in s.project.rglob("*.*") if p.suffix in (".py", ".js") and ".git" not in p.parts), line)
    w.cap("done", "The todo list finished, in the Todos panel beside the answer")
    w.panel("Todos")
    return s


def subagent(w):
    """Work handed to a subagent: its card, its own session, the Subagents panel, the report used."""
    h = w.h
    project = "tidepool" if w.key == "gpt" else "ledger"
    s = w.begin(project, "Use a subagent to find out which functions this project's tests cover and which they "
                         "don't. Don't read the files yourself. Then tell me what it reported, in a few lines.")
    s.wait(limit=300, until=lambda new: bool(used(new, "subagent")))
    h.settle(2.0)
    w.cap("working", "A subagent at work: its card in the conversation with its task")
    new = s.wait(limit=900)
    # A subagent of Harlo's works in the background: its report comes back as a message, and the agent runs again.
    deadline = time.monotonic() + 420
    children = []
    while time.monotonic() < deadline:
        children = w.stage.data(f"/api/session?parentID={s.id}")
        now = s.messages()
        if not s.busy() and said(now[s.mark:]) and (not children or all(
                c["id"] not in w.stage.data("/api/session/active") for c in children)):
            new = now[s.mark:]
            if len(said(new)) > 80:
                break
        time.sleep(1)
    w.check("the agent started a subagent", bool(used(new, "subagent")), names(new))
    w.check("the subagent worked in a session of its own", bool(children), "no child session")
    w.check("and its report reached the answer", "test" in said(new).lower() and len(said(new)) > 80, said(new)[-300:])
    w.cap("reported", "The subagent's report back, and the answer that uses it")
    if children:
        h.click("Open", role=None, where=lambda e: e.x > 340)
        h.settle(2.0)
        w.check("the subagent's session opens from its card", h.says("Subagent of"), h.texts()[:12])
        w.cap("child", "The subagent's own session: its task, its tool calls, its report, and the way back")
        h.click(None, role=None, where=lambda e: e.label.startswith("Subagent of"))
        h.settle(1.0)
        w.panel("Subagents")
        w.cap("panel", "The Subagents panel: the session's subagents")
        w.panel("Subagents")
    return s


def plan(w):
    """The Plan agent plans and changes nothing; back on Build, the plan is carried out."""
    h = w.h
    project = "ledger" if w.key == "gpt" else "tidepool"
    what = ("a `--csv` flag to `python3 -m ledger` that prints the report as CSV" if project == "ledger"
            else "a 12-hour clock option (`clock(minutes, { twelve: true })` giving \"7:05 am\")")
    folder = w.projects[project]
    def state():
        """The folder's uncommitted changes, in full, and its last commit: one moves when work is done."""
        return tuple(subprocess.run(["git", *args], cwd=folder, capture_output=True, text=True).stdout
                     for args in (["status", "--short"], ["rev-parse", "HEAD"], ["diff", "HEAD"]))

    before = state()
    s = w.begin(project, f"Plan how to add {what}. Which files change, and what tests are needed? Don't change "
                         "anything yet.", agent="Plan",
                cap=("start", "The start screen with the Plan agent chosen"))
    new = s.wait(limit=600)
    w.check("the Plan agent answered with a plan", len(said(new)) > 150, said(new)[:200])
    w.check("and changed nothing", state() == before and not [p for p in used(new, "edit") if done(p)],
            s.git("status", "--short"))
    w.cap("planned", "A plan from the Plan agent: read-only, its agent named on the composer")
    w.pick_agent("Build")
    new = s.turn("Good. Do it, and run the tests.", limit=900)
    passed, line = w.tests(s.project)
    w.check("on Build, the plan was carried out and the tests pass", passed and state() != before, line)
    w.cap("built", "The same session on Build: the plan carried out")
    return s


def web(w):
    """A public page fetched and the web searched: each as a card, the answer naming its sources."""
    h = w.h
    project = "ledger" if w.key == "gpt" else "tidepool"
    page = ("https://docs.python.org/3/library/csv.html" if project == "ledger"
            else "https://nodejs.org/api/test.html")
    asked = ("which dialect parameter makes the writer quote every field" if project == "ledger"
             else "how a test is marked to be skipped")
    s = w.begin(project, f"Fetch {page} and tell me {asked}, in two lines. Then search the web for the latest "
                         f"stable release of {'Python' if project == 'ledger' else 'Node.js'} and give me the "
                         "version with a link to the page you found it on.")
    new = s.wait(limit=600)
    w.check("the page was fetched", any(done(p) for p in used(new, "webfetch")), names(new))
    w.check("the web was searched", any(done(p) for p in used(new, "websearch")), names(new))
    w.check("the answer gives a link", "http" in said(new), said(new)[-300:])
    w.shows(said(new), "the window shows the answer")
    w.cap("answered", "A fetched page and a web search: each a card, then the answer with its link")
    return s


def aside(w, s):
    """A side question with /btw: answered beside the conversation, not in it."""
    h = w.h
    w.open(s)
    before = len(s.messages())
    h.click(None, role="TextInput", where=composer)
    h.type("/bt")
    h.settle(0.8)
    w.cap("menu", "The slash menu offering /btw for a side question")
    h.key("ctrl+a", "BackSpace")
    send(h, "/btw In one sentence: which file did you change first in this session?")
    h.settle(1.0)
    w.cap("asking", "The Side questions panel opening with the question being answered")
    deadline = time.monotonic() + 180
    while time.monotonic() < deadline and h.find("Answering…", role=None):
        time.sleep(0.5)
    h.settle(1.0)
    answer = [t for t in h.texts() if len(t) > 20]
    w.check("the side question was answered in its panel", not h.find("Answering…", role=None)
            and h.says("which file did you change first"), answer[-6:])
    w.check("and stayed out of the conversation",
            not any("which file did you change first" in texts(m) for m in s.messages()[before:]
                    if m.get("type") == "user"), len(s.messages()) - before)
    w.cap("answered", "A side question answered, kept out of the conversation")
    w.panel("Side questions")


def bang(w, s):
    """A command the person runs with `!` is shown with what it printed, and the agent knows of it."""
    h = w.h
    w.open(s)
    send(h, "!git status --short")
    h.wait("You ran", role=None, timeout=30)
    w.cap("ran", "A command run with !: the command, then what it printed")
    new = s.turn("Which command did I just run myself, and which files did it list as changed? One line.")
    w.check("the agent knows the command the person ran", "git status" in said(new), said(new)[:300])


def queue(w):
    """Messages sent while a run is busy wait in line; one is steered in, and Stop ends the run."""
    h = w.h
    project = "ledger" if w.key == "gpt" else "tidepool"
    s = w.begin(project, "Write a file docs/guide.md: a guide to this project for a new contributor, with a "
                         "section for each source file, read one at a time before you write about it.")
    h.wait("Stop", role="Button", timeout=60)
    h.settle(4)
    send(h, "Also end the guide with a section called Glossary.")
    h.settle(1.2)
    send(h, "And tell me the word count when you're done.")
    h.settle(1.2)
    w.check("messages sent during a run wait in the queue", bool(h.find("Steer now", role="Button")),
            [t for t in h.texts() if "Glossary" in t][:3])
    w.cap("queued", "Two messages queued while the session works, each with Steer and cancel")
    if h.find("Steer now", role="Button"):
        h.click("Steer now", role="Button")
        h.settle(1.5)
        w.cap("steered", "One queued message steered into the run")
    new = s.wait(limit=900)
    deadline = time.monotonic() + 300
    while time.monotonic() < deadline and (s.busy() or len([m for m in s.messages()[s.mark:] if m.get("type") == "user"]) < 2):
        time.sleep(1)
    time.sleep(2)
    while time.monotonic() < deadline and s.busy():
        time.sleep(1)
    new = s.messages()[s.mark:]
    guide = s.project / "docs/guide.md"
    text = guide.read_text() if guide.exists() else ""
    w.check("the steered message changed the run: the guide ends with a glossary", "glossary" in text.lower(), text[-200:])
    w.check("the queued message was answered after the run", bool(re.search(r"\d", said(new)[-400:])), said(new)[-300:])
    w.cap("answered", "The queue emptied: each message answered in turn")

    # Stop ends a run in the middle; the next message is answered.
    s.send("Now read every file in the project again, one at a time, and write docs/notes.md with a line about each.")
    h.wait("Stop", role="Button", timeout=60)
    h.settle(5)
    h.click("Stop", role="Button")
    h.settle(2.5)
    w.check("Stop ended the run", not s.busy(), "still busy")
    w.cap("stopped", "A run stopped in the middle")
    new = s.turn("Never mind the notes. Just say: stopped and ready.")
    w.check("and the next message is answered", "ready" in said(new).lower(), said(new)[:200])
    return s


def undo(w):
    """A turn's changes taken back from its message: the files as before, then the message gone."""
    h = w.h
    project = "ledger" if w.key == "gpt" else "tidepool"
    path = "README.md"
    prompt = "Add a section called Roadmap to README.md with three made-up items."
    s = w.begin(project, prompt)
    new = s.wait(limit=600)
    before = s.git("show", f"HEAD:{path}")
    text = (s.project / path).read_text()
    w.check("the turn changed the file", "Roadmap" in text, text[-200:])
    h.hover(prompt, role=None, where=lambda e: e.x > 340)
    h.settle(0.6)
    w.cap("hover", "The pointer on a message: Undo and the other actions beside it")
    h.click("Undo")
    h.wait("Files restored to before this prompt", role=None, timeout=30)
    w.check("Undo put the file back", "Roadmap" not in (s.project / path).read_text(), "still there")
    w.cap("staged", "Undo staged: the files restored, the turn dimmed, Undo or Cancel undo")
    h.click("Undo", where=lambda e: e.y > 300)
    h.wait_gone("Files restored to before this prompt", role=None, timeout=30)
    h.settle(1.0)
    w.check("kept, the message and its answer are gone", not any(prompt in texts(m) for m in s.messages()),
            len(s.messages()))
    w.cap("undone", "The turn undone: its message back in the composer, the conversation without it")
    h.key("ctrl+a", "BackSpace")
    return s


def image(w):
    """A picture pasted into a message is seen by the model."""
    h = w.h
    chart = w.stage.show / "chart.png"
    PROJECTS.chart(chart)
    project = "ledger" if w.key == "gpt" else "tidepool"
    h.key("ctrl+n")
    h.wait(COMPOSER_NEW, role="TextInput", timeout=15)
    w.pick_folder(project)
    w.pick_model()
    w.pick_agent("Build")
    h.gui("clip-image", str(chart))
    h.click(COMPOSER_NEW, role="TextInput")
    h.key("ctrl+v")
    h.settle(1.5)
    before = {x["id"] for x in w.stage.data("/api/session")}
    h.type("This is a chart of three months' spending. Which bar is the tallest: the first, second or third? "
           "And what colour is it? One line.")
    w.cap("pasted", "A picture pasted into the composer, shown as a thumbnail above the message")
    h.key("Return")
    made = []

    def new():
        made[:] = [x for x in w.stage.data("/api/session") if x["id"] not in before]
        return bool(made)

    h.until("the new session", new, timeout=30)
    s = Sess(w, made[0]["id"], w.projects[project])
    new = s.wait(limit=300)
    answer = said(new).lower()
    w.check("the model saw the picture", "second" in answer and "red" in answer, said(new)[:200])
    w.cap("answered", "A message with a picture, and the answer about it")
    return s


def skill(w):
    """A project's skill is loaded when the task calls for it, and followed."""
    s = w.begin("ledger", "Add an entry to CHANGELOG.md saying that amounts with a thousands separator are now "
                          "read correctly.")
    new = s.wait(limit=600)
    text = (s.project / "CHANGELOG.md").read_text()
    w.check("the agent loaded the project's skill unasked", bool(used(new, "skill")), names(new))
    w.check("and followed it", bool(re.search(r"- \[\d{4}-\d\d-\d\d\].*\(ref: LEDGER-\d+\)", text.split("\n")[2] if
                                           len(text.split("\n")) > 2 else "")), text[:300])
    w.cap("skill", "A skill loaded for the task: its card, then the entry written as the skill says")
    return s


def mcp(w):
    """An MCP server's tool asks first, is allowed in the window, and its answer is used."""
    h = w.h
    s = w.begin("ledger", "Use the rates server's convert tool to turn 1250 US dollars into euros, and tell me "
                          "exactly what it returned.", window_asks=1)
    h.wait("Allow once", role="Button", timeout=300)
    w.cap("approval", "An MCP server's tool waiting for approval")
    h.click("Allow once")
    w.answerer.taken(s.id)
    new = s.wait(limit=300)
    w.check("the MCP tool was called and its answer used", "1125.00" in said(new) and "R-17" in said(new), said(new)[:300])
    w.cap("answered", "An MCP tool's call and what it returned")
    return s


def custom(w):
    """The project's own command, run from the slash menu, and its own agent, picked from the agent menu."""
    h = w.h
    s = w.begin("ledger", "/review the report module")
    new = s.wait(limit=600)
    w.check("the project's command became a prompt and was answered",
            any(word in said(new).lower() for word in ("risky", "missing", "good")), said(new)[:300])
    w.cap("command", "A project's own command run from the composer")
    before = s.git("status", "--short")
    h.key("ctrl+n")
    h.wait(COMPOSER_NEW, role="TextInput", timeout=15)
    w.pick_folder("ledger")
    w.pick_agent("Build")
    h.click(None, role="TextInput", where=composer)
    h.type("/")
    h.settle(0.8)
    w.cap("slash", "The slash menu: the project's command and skill among Harlo's own")
    h.key("Escape")
    h.key("ctrl+a", "BackSpace")
    chip = w.chip("agent")
    w.press(chip)
    h.settle(0.8)
    w.cap("agents", "The agent menu with the project's own agent beside Build and Plan")
    h.key("Escape")
    r = w.begin("ledger", "Look at ledger/money.py and add a docstring example to parse_amount.", agent="reviewer")
    new = r.wait(limit=600)
    w.check("the project's own agent kept to its rules: nothing was changed",
            r.git("status", "--short") == before and not [p for p in used(new, "edit") if done(p)],
            r.git("status", "--short"))
    w.cap("agent", "A session on the project's own agent: an edit refused by its rules")
    return r


def compact(w, s):
    """The conversation summarized with /compact; the agent still knows what was said."""
    h = w.h
    w.open(s)
    h.click(None, role="TextInput", where=composer)
    h.type("/compact")
    h.wait("/compact", timeout=10)
    h.click("/compact")
    h.settle(0.5)
    field = h.find(None, role="TextInput", where=composer)
    if field and field[0].value.strip():
        h.key("Return")
    h.wait("Summarized the conversation to free up context", timeout=240)
    w.cap("summarized", "The conversation summarized: the row that says so")
    new = s.turn("Without reading any file: what was the first thing I asked you in this session? One line.")
    w.check("after the summary the agent still knows what was said", len(said(new)) > 20, said(new)[:300])
    w.say(f"    after compaction: {said(new)[:200]}")


def switch(w, s):
    """The model and its effort changed in the middle of a session."""
    h = w.h
    w.open(s)
    other = "opus" if w.key == "gpt" else "gpt"
    chip = w.chip("effort")
    w.press(chip)
    h.settle(0.8)
    w.cap("effort", "The effort menu on a session's composer")
    h.click("High", role="Button", where=lambda e: abs(e.y - chip.y) > 20)
    h.settle(0.6)
    chip = w.chip("model")
    w.press(chip)
    h.settle(0.8)
    w.cap("models", "The model menu on a session's composer: every provider's models, with a filter")
    h.key("Escape")
    h.settle(0.4)
    if MODELS[other]["id"] is None and other == "opus" and not w.stage.info.get("opus"):
        w.check("the other model was chosen mid-session", None, "no Claude models here")
        return
    name = w.pick_model(other)
    new = s.turn("Which model are you, in a few words? And what is 17 * 23?")
    last = [m for m in new if m.get("type") == "assistant"]
    model = json.dumps(last[-1].get("model") or last[-1].get("modelID") or "") if last else ""
    w.say(f"    switched to {name}: {model} said {said(new)[:120]!r}")
    w.check("the next turn ran on the model chosen mid-session", "391" in said(new) and
            MODELS[other]["filter"].split()[0] in (model + name).lower(), model)
    w.cap("switched", "The same session answered by another model, at another effort")
    w.pick_model()


def schedule(w):
    """The agent schedules a prompt; Settings → Schedules shows it."""
    h = w.h
    s = w.begin("ledger", "Schedule a prompt for every weekday at 9:00 that runs this project's tests and tells me "
                          "whether they pass. Name it Morning tests.")
    new = s.wait(limit=300)
    made = w.stage.data("/api/experimental/automation")
    made = made if isinstance(made, list) else made.get("automations") or made.get("data") or []
    w.say(f"    schedules: {json.dumps(made)[:400]}")
    w.check("the agent made a schedule", any("orning" in json.dumps(a) for a in made), names(new))
    w.cap("made", "A schedule made by the agent: its card in the conversation")
    settings(h, "Schedules")
    h.settle(1.5)
    w.check("Settings → Schedules shows it", h.says("Morning tests"), [t for t in h.texts() if "test" in t.lower()][:5])
    w.cap("settings", "Settings → Schedules with the schedule the agent made")
    h.key("Escape")
    h.wait_gone("Search settings", role="TextInput")
    # It never fires here: paused, and removed when the pictures are taken.
    for a in made:
        try:
            w.stage.call("POST", f"/api/experimental/automation/{a['id']}/pause")
        except (urllib.error.HTTPError, KeyError):
            pass
    return s


def background(w):
    """A command sent to the background: shown above the composer, checked, then stopped."""
    h = w.h
    s = w.begin("ledger", "Start `python3 -m http.server 8377` in the background, check with one curl that it "
                          "answers, tell me the status code, and leave it running.")
    new = s.wait(limit=300)
    w.check("the agent ran a command in the background", any(
        p.get("state", {}).get("input", {}).get("background") for p in used(new, "shell")), names(new))
    w.check("and checked it", "200" in said(new), said(new)[:200])
    shown = bool(h.find("In the background", role=None))
    w.check("the window shows the command running in the background", shown, [t for t in h.texts()][-8:])
    w.cap("running", "A command in the background, with Stop, above the composer")
    if shown:
        h.click("Stop", role=None)
        h.wait_gone("In the background", role=None, timeout=30)
    for job in w.stage.data("/api/experimental/job"):
        try:
            w.stage.call("POST", f"/api/experimental/job/{job['id']}/cancel")
        except (urllib.error.HTTPError, KeyError):
            pass
    return s


def memory(w):
    """With Memory on, the agent keeps a note; Settings → Memory shows it, and a new session knows it."""
    h = w.h
    w.stage.call("PUT", "/harlo/memory", {"enabled": True})
    try:
        s = w.begin("ledger", "Keep a note for later sessions: in this project money is always whole cents, "
                              "never a float, and the tests run with `python3 -m unittest -q`.")
        new = s.wait(limit=300)
        project = w.stage.data(f"/api/session/{s.id}")["projectID"]
        notes = w.stage.data(f"/harlo/notes?projectID={project}")
        w.check("the agent kept a note", bool(notes), names(new))
        w.cap("kept", "A note kept for later sessions: its card in the conversation")
        settings(h, "Memory")
        h.settle(1.5)
        w.check("Settings → Memory shows it", h.says("cents"), [t for t in h.texts()][-10:])
        w.cap("settings", "Settings → Memory with the note the agent kept")
        h.key("Escape")
        h.wait_gone("Search settings", role="TextInput")
        r = w.begin("ledger", "Without reading any file: how is money stored in this project, and how do the "
                              "tests run? One line.")
        new = r.wait(limit=300)
        w.check("a new session knows the note", "cent" in said(new).lower() and "unittest" in said(new), said(new)[:300])
        return r
    finally:
        w.stage.call("PUT", "/harlo/memory", {"enabled": False})


def commit(w, s):
    """The session's changes committed from the Changes panel, with a message written from the diff."""
    h = w.h
    w.open(s)
    subprocess.run(["git", "config", "--global", "user.name", "Sam"], env=h.env(), check=False)
    subprocess.run(["git", "config", "--global", "user.email", "sam@example.invalid"], env=h.env(), check=False)
    w.panel("Changes")
    h.click("Commit", role="Button")
    h.settle(1.0)
    w.cap("form", "Committing from the Changes panel: the message field and what goes in")
    write = h.find(None, role="Button", where=lambda e: "message" in e.label.lower() and e.x > h.size[0] / 2)
    w.say(f"    commit buttons: {[e.label for e in h.find(None, role='Button', where=lambda e: e.x > h.size[0] / 2)]}")
    if write:
        h.click(write[0].label, role="Button", where=lambda e: e.x > h.size[0] / 2)
        field = lambda: h.find("Commit message", role="TextInput")
        h.until("a written message", lambda: bool(field() and len(field()[0].value.strip()) > 10), timeout=120)
        message = field()[0].value.strip()
        w.say(f"    written message: {message[:200]!r}")
        w.check("a commit message was written from the diff", len(message) > 10, message)
        w.cap("written", "A commit message written from the diff")
    else:
        w.check("a commit message was written from the diff", None, "no button for it found")
        h.fill("Commit message", "Fix amounts with a thousands separator")
    head = s.git("rev-parse", "HEAD")
    h.click("Commit", role="Button")
    h.until("the commit", lambda: s.git("rev-parse", "HEAD") != head, timeout=30)
    w.check("committed from the panel", s.git("rev-parse", "HEAD") != head, s.git("log", "--oneline", "-2"))
    w.cap("committed", "After the commit: the panel says so")
    w.panel("Changes")


# The scenarios in order: (name, the function, what it needs). "own" ones
# use what only Harlo has (skills, tool servers, schedules, background
# commands, notes), which a Claude Code session gets as Harlo's tools;
# "after" ones go on in the session another scenario made.
SCENARIOS = [
    ("tour", tour, {}),
    ("fix", fix, {}),
    ("aside", aside, {"after": "fix"}),
    ("bang", bang, {"after": "fix"}),
    ("commit", commit, {"after": "fix"}),
    ("deny", deny, {}),
    ("question", question, {}),
    ("todos", todos, {}),
    ("subagent", subagent, {}),
    ("plan", plan, {}),
    ("web", web, {}),
    ("queue", queue, {}),
    ("undo", undo, {}),
    ("image", image, {}),
    ("skill", skill, {"own": True}),
    ("mcp", mcp, {"own": True}),
    ("custom", custom, {"own": True}),
    ("schedule", schedule, {"own": True}),
    ("background", background, {"own": True}),
    ("memory", memory, {"own": True}),
    ("compact", compact, {"after": "todos"}),
    ("switch", switch, {"after": "tour"}),
]


def work(stage, keys, only):
    """Runs the scenarios for each model; the results."""
    shots = REPORTS / "showcase" / datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    was_up = stage.file.exists() and bool(json.loads(stage.file.read_text()).get("gui_state"))
    stage.up()
    PROJECTS.make(stage.show)
    if was_up and os.path.exists(stage.info.get("gui_state", "")):
        h = stage.attach(shots)
    else:
        h = stage.window(shots)
        stage.info.update(gui_state=h.state_file, size=list(h.size))
        stage.save()
    # The window's folder dialog is the desktop's own, which a test display can't use: a project
    # is opened as another client would open it, by a session in its folder. The window lists
    # the folder once it has seen that session, and keeps it when the session is removed.
    for name in PROJECTS.PROJECTS:
        if not h.find(name, where=lambda e: e.x < 340):
            made = stage.call("POST", "/api/session", {"location": {"directory": str(stage.show / name)}})["data"]
            try:
                h.wait(name, timeout=30)
            finally:
                stage.call("DELETE", f"/api/session/{made['id']}")
    stage.info["opus"] = connect_claude(stage, h)
    answerer = Answerer(stage)
    answerer.start()
    works = []
    sessions = json.loads((stage.show / "sessions.json").read_text()) if (stage.show / "sessions.json").exists() else {}
    try:
        for key in keys:
            w = Work(stage, h, answerer, key, shots)
            works.append(w)
            if key == "opus":
                offered = [m for m in stage.data("/api/model") if (m.get("providerID") or m.get("provider")) == "claude-agent"]
                print(f"\nClaude models: {[m.get('name') or m['id'] for m in offered]}", flush=True)
                if not offered:
                    w.scene = "start"
                    w.check("Claude Opus is offered", False, "the server offers no Claude Agent models")
                    continue
                # Claude Code asks Harlo before it reads or changes a file outside its folder: refused.
                stage.configure(rules=[("read", "/*", "deny"), ("edit", "/*", "deny")])
                stage.info["opus"] = True
            else:
                stage.configure()
            print(f"\n== {MODELS[key]['id'] or 'Claude Opus'}", flush=True)
            made = {name: Sess(w, sid, Path(folder)) for name, (sid, folder) in sessions.get(key, {}).items()}
            for name, scenario, needs in SCENARIOS:
                if only and name not in only:
                    continue
                w.scene = name
                print(f"\n{key} {name}: {scenario.__doc__.strip().splitlines()[0]}", flush=True)
                started = time.monotonic()
                try:
                    w.tidy()
                    if needs.get("after"):
                        if needs["after"] not in made:
                            w.check("tried", None, f"the {needs['after']} scenario left no session")
                            continue
                        scenario(w, made[needs["after"]])
                    else:
                        made[name] = scenario(w)
                        sessions.setdefault(key, {})[name] = (made[name].id, str(made[name].project))
                        (stage.show / "sessions.json").write_text(json.dumps(sessions, indent=2))
                except Exception as why:  # one scenario's failure leaves the rest to run
                    w.check("ran to its end", False, f"{type(why).__name__}: {why}")
                    traceback.print_exc(limit=4)
                    try:
                        w.cap("failed", f"Where the {name} scenario stopped: {why}")
                    except Exception:
                        pass
                    for session in stage.data("/api/session/active"):
                        stage.call("POST", f"/api/session/{session}/interrupt")
                print(f"  ({time.monotonic() - started:.0f} s)", flush=True)
    finally:
        answerer.stopping.set()
        stage.configure()
    return works, answerer, shots


# ---- pictures --------------------------------------------------------------

# Each kept session: what it shows, and the panels worth a picture beside it.
VIEWS = [
    ("tour", "A first session: the project read and described; later the model and effort changed", ("Context", "Files")),
    ("fix", "A bug found and fixed, with a `!` command and the change committed", ("Changes", "Side questions")),
    ("deny", "A command refused with a reason, then allowed for good", ()),
    ("question", "A question card answered, and what the answer led to", ()),
    ("todos", "A todo list kept while working; the conversation compacted afterwards", ("Todos", "Context")),
    ("subagent", "Work handed to a subagent, and its report used", ("Subagents",)),
    ("plan", "A plan from the Plan agent, carried out on Build", ("Changes",)),
    ("web", "A page fetched and the web searched, with sources named", ()),
    ("queue", "Messages queued and steered during a run, and a run stopped", ()),
    ("undo", "A prompt and its file changes undone", ()),
    ("image", "A picture pasted into a message and described", ()),
    ("skill", "The project's skill loaded and followed", ()),
    ("mcp", "An MCP server's tool, allowed in the window", ()),
    ("custom", "The project's own agent, picked from the agent menu", ()),
    ("schedule", "A schedule made by the agent", ()),
    ("background", "A command run in the background", ()),
    ("memory", "A new session that knows a note kept earlier", ()),
]
PAGES = ["General", "Providers", "Models", "Agents", "Extensions", "Tools for agents", "Schedules", "Memory", "Projects",
         "Server"]


class Album:
    """The pictures of one sitting (a colour mode at a size), each with what it shows."""

    def __init__(self, stage, h, folder):
        self.stage, self.h, self.folder = stage, h, folder
        self.taken, self.failed = [], []

    def cap(self, name, what):
        self.h.settle(0.8)
        path = Path(self.h.shot(name))
        self.taken.append({"file": path.name, "what": what})

    def rail(self, e):
        return (40 < e.y < 85 and e.x > 60) or e.y > self.h.size[1] - 45

    def clear(self):
        """Leaves no menu, sheet or panel open, and the sidebar shown."""
        h = self.h
        for _ in range(2):
            h.key("Escape")
        if h.find("Search settings", role="TextInput"):
            h.key("Escape")
            h.settle(0.5)
        for close in h.find(None, role="Button", where=lambda e: e.label.startswith("Close ") and e.y < 34
                            and e.w > 20):
            h.click(close.label, role="Button")
            h.settle(0.5)
        # A few tabs stay, as someone at work has them: the oldest go.
        tabs = h.find(None, role="Tab", where=lambda e: e.y < 34)
        for tab in tabs[:max(0, len(tabs) - 3)]:
            if h.find("Close " + tab.label, role="Button"):
                h.click("Close " + tab.label, role="Button")
        if not h.find("Filter sessions", role="TextInput"):
            h.click("Toggle sidebar")
            h.settle(0.6)

    def open(self, sid):
        """Shows a session, found by its title; the title."""
        h = self.h
        title = self.stage.data(f"/api/session/{sid}")["title"]
        self.clear()
        h.fill("Filter sessions", title[:24])
        h.settle(0.8)
        try:
            h.click(title, role="Button", where=sidebar)
            h.wait(None, role="Text", where=lambda e: e.label == title and e.x > 340 and 40 < e.y < 100, timeout=20)
        finally:
            h.fill("Filter sessions", "")
        # (The pointer and the caret leave the sidebar's filter for the composer.)
        if h.find(None, role="TextInput", where=composer):
            h.click(None, role="TextInput", where=composer)
        h.settle(2.0)
        return title

    def session(self, key, name, sid, what, panels):
        h = self.h
        title = self.open(sid)
        model = MODELS[key]["name"]
        self.cap(f"{key}-{name}", f"{model}: {what} (“{title}”), at its end")
        # A long conversation: its beginning too.
        for scroller in h.scrollers():
            if scroller.w > 400 and scroller.x > 300 and scroller.h > 300:
                h.call("scroll_element", elementHandle=scroller.handle, deltaX=0, deltaY=100000)
                h.settle(1.0)
                self.cap(f"{key}-{name}-top", f"{model}: the same session at its beginning")
                break
        for panel in panels:
            if not h.find(panel, role="Button", where=self.rail):
                continue
            h.click(panel, role="Button", where=self.rail)
            h.settle(1.5)
            if panel == "Changes":
                files = h.find(None, role=None, where=lambda e: e.x > h.size[0] / 2 and e.role != "Tab"
                               and re.search(r"\.(py|js|md|css|html)$", e.label or ""))
                if files:
                    h.click(files[0].label, role=None, where=lambda e: e.x > h.size[0] / 2 and e.role != "Tab")
                    h.settle(1.0)
            self.cap(f"{key}-{name}-{panel.lower().replace(' ', '-')}",
                     f"{model}: the {panel} panel beside that session")
            self.clear()

    def sitting(self, sessions, only):
        h = self.h

        def scene(name, body):
            if only and name not in only:
                return
            try:
                body()
            except Exception as why:  # one picture's failure leaves the rest to take
                self.failed.append((name, f"{type(why).__name__}: {why}"))
                print(f"    {name} not taken: {why}", flush=True)
                try:
                    self.clear()
                except Exception:
                    pass

        def start():
            self.clear()
            h.click("New session", role="Button", where=sidebar)
            h.settle(1.0)
            self.cap("start", "The start screen, with the projects and sessions real work left in the sidebar")
            # The chips above the box, found by the effort's: folder, agent, effort, model.
            effort = h.find(None, role="Button", where=lambda e: e.label.startswith("Effort"))
            row = effort[0].y if effort else -100
            chips = sorted(h.find(None, role="Button", where=lambda e: abs(e.y - row) < 4), key=lambda e: e.x)
            for chip, name, what in ((-1, "models", "The model menu with a signed-in provider's real models"),
                                     (-3, "agents", "The agent menu, with the project's own agent")):
                if len(chips) >= -chip:
                    h.click(chips[chip].label, role="Button", where=lambda e: abs(e.y - row) < 4)
                    h.settle(1.0)
                    self.cap(f"start-{name}", what)
                    h.key("Escape")
                    h.settle(0.5)

        scene("start", start)
        for key in MODELS:
            for name, what, panels in VIEWS:
                if name in sessions.get(key, {}):
                    scene(f"{key}-{name}", lambda: self.session(key, name, sessions[key][name][0], what, panels))

        def pages():
            self.clear()
            for section in PAGES:
                try:
                    settings(h, section)
                except Failed:
                    continue
                h.settle(1.5)
                self.cap("settings-" + section.lower().replace(" ", "-"), f"Settings → {section}, after real work")
            h.key("Escape")
            h.wait_gone("Search settings", role="TextInput")
            h.click("Stats", where=lambda e: e.y > h.size[1] - 45)
            h.settle(2.0)
            self.cap("stats", "The stats page, counting the real sessions")
            h.key("Escape")
            h.settle(0.5)

        scene("pages", pages)


def shots(stage, modes, sizes, only, label="real"):
    """Pictures of every kept session, its panels and the Settings pages, for a critique."""
    stage.up()
    state = stage.info.pop("gui_state", None)
    if state and os.path.exists(state):
        # (One window at a time.)
        subprocess.run([sys.executable, str(TOOLS / "gui-drive.py"), "stop"],
                       env=dict(os.environ, HARLO_GUI_STATE=state), check=False, capture_output=True)
    stage.save()
    sessions = json.loads((stage.show / "sessions.json").read_text())
    root = ROOT / ".impeccable/critique/shots" / f"{datetime.date.today():%Y-%m-%d}-{label}"
    sittings = {}
    for mode in modes:
        for size in sizes:
            folder = root / f"{mode}-{size}"
            shutil.rmtree(folder, ignore_errors=True)
            print(f"\n{mode}, {size}", flush=True)
            h = stage.window(folder, mode, size, name="album")
            try:
                album = Album(stage, h, folder)
                album.sitting(sessions, only)
                sittings[(mode, size)] = (album.taken, album.failed)
                print(f"  {len(album.taken)} pictures, {len(album.failed)} not taken", flush=True)
            finally:
                h.stop()
    lines = ["# Harlo screenshots: real sessions", "",
             f"Taken {datetime.datetime.now():%Y-%m-%d %H:%M} by tools/real/showcase.py, in the real window, of "
             "sessions real models worked in (GPT-6.2 Sol on a ChatGPT plan, Claude Opus through Claude Code) on "
             "two small sample projects. For /impeccable critique: read PRODUCT.md and DESIGN.md, then the "
             "pictures below. Paths are relative to this folder.", ""]
    page = ["<!doctype html><meta charset=utf-8><title>Harlo screenshots: real sessions</title><style>"
            "body{font:14px system-ui;margin:24px;background:#18181a;color:#e8e8e4}"
            "figure{display:inline-block;width:380px;margin:8px;vertical-align:top}"
            "img{width:100%;border:1px solid #333}figcaption{font-size:12px;color:#aaa}"
            "</style>", "<h1>Harlo screenshots: real sessions</h1>"]
    for (mode, size), (taken, failed) in sittings.items():
        lines += [f"## {mode}, {size} ({SIZES[size][0]}×{SIZES[size][1]})", ""]
        page.append(f"<h2>{mode}, {size}</h2>")
        for t in taken:
            path = f"{mode}-{size}/{t['file']}"
            lines.append(f"- `{path}` — {t['what']}")
            page.append(f"<figure><a href='{html.escape(path)}'><img loading=lazy src='{html.escape(path)}'>"
                        f"</a><figcaption>{html.escape(t['what'])}</figcaption></figure>")
        lines += [f"- **{name} not taken:** {why}" for name, why in failed]
        lines.append("")
    root.mkdir(parents=True, exist_ok=True)
    (root / "INDEX.md").write_text("\n".join(lines))
    (root / "index.html").write_text("\n".join(page))
    count = sum(len(taken) for taken, _ in sittings.values())
    missed = sum(len(failed) for _, failed in sittings.values())
    print(f"\n{count} pictures, {missed} scenes not taken: {root.relative_to(ROOT)}/INDEX.md")
    return 1 if missed else 0


def report(works, answerer, shots, began):
    checks = [c for w in works for c in w.checks]
    failed = [name for name, ok, _ in checks if ok is False]
    skipped = [name for name, ok, _ in checks if ok is None]
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    REPORTS.mkdir(parents=True, exist_ok=True)
    path = REPORTS / f"showcase-{stamp}.md"
    lines = ["# Real sessions through the window", "",
             f"{len(checks) - len(failed) - len(skipped)} ok, {len(failed)} failed, {len(skipped)} not exercised, "
             f"in {(time.monotonic() - began) / 60:.1f} min", ""]
    lines += [f"- {'ok' if ok else 'FAILED' if ok is False else 'not exercised'}: {name}"
              + (f" ({seen[:400]})" if seen and ok is not True else "") for name, ok, seen in checks]
    lines += ["", "## Requests answered for the person", ""]
    lines += [f"- {decision}: {ask.get('action')} {json.dumps(ask.get('resources'))[:160]}"
              for _, ask, decision in answerer.asked]
    lines += ["", "## Pictures", ""]
    lines += [f"- `{file}`: {what}" for w in works for file, what in w.taken]
    lines += ["", "## What was seen", "", "```", *[n for w in works for n in w.notes], "```", ""]
    path.write_text("\n".join(lines))
    print(f"\n{lines[2]}\nreport: {path.relative_to(ROOT)}\npictures: {shots.relative_to(ROOT)}")
    return 1 if failed else 0


def ours(pid, folder):
    """Whether process `pid` is a server of this scratch folder (by its HOME)."""
    try:
        environ = Path(f"/proc/{pid}/environ").read_bytes().split(b"\0")
    except OSError:
        return False
    return f"HOME={folder}/home".encode() in environ


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("command", choices=["up", "work", "shots", "down", "clear", "reset"])
    parser.add_argument("label", nargs="?", default="real")
    parser.add_argument("--dir", default=str(Path.home() / "scratch/harlo-plan"))
    parser.add_argument("--models", default="gpt,opus")
    parser.add_argument("--only", default="")
    parser.add_argument("--mode", default="dark")
    parser.add_argument("--size", default="wide")
    parser.add_argument("--modes", default="dark,light")
    parser.add_argument("--sizes", default="wide,narrow")
    args = parser.parse_args()
    if Path(args.dir).resolve().is_relative_to(ROOT):
        raise SystemExit("--dir holds a sign-in: keep it outside the repository")
    stage = Stage(args.dir)
    if args.command == "down":
        stage.down()
        return 0
    if args.command == "clear":
        return clear(stage)
    if args.command == "reset":
        return reset(stage)
    if args.command == "up":
        info = stage.up()
        PROJECTS.make(stage.show)
        if not info.get("gui_state") or not os.path.exists(info["gui_state"]):
            h = stage.window(REPORTS / "showcase", args.mode, args.size)
            stage.info.update(gui_state=h.state_file, size=list(h.size))
            stage.save()
        print(f"up: {info['url']}; window state {stage.info['gui_state']}")
        return 0
    if args.command == "work":
        began = time.monotonic()
        works, answerer, taken = work(stage, args.models.split(","), [x for x in args.only.split(",") if x])
        return report(works, answerer, taken, began)
    return shots(stage, args.modes.split(","), args.sizes.split(","), [x for x in args.only.split(",") if x],
                 args.label)


def reset(stage):
    """Puts the sample projects back as they began and archives what was done in them."""
    stage.up()
    show = str(stage.show)
    for session in stage.data("/api/session/active"):
        stage.call("POST", f"/api/session/{session}/interrupt")
    projects = set()
    for session in stage.data("/api/session?archived=false"):
        if session["location"]["directory"].startswith(show):
            projects.add(session["projectID"])
            stage.call("PATCH", f"/api/session/{session['id']}", {"archived": True})
    leftovers = [("/api/experimental/automation", "/api/experimental/automation/{}"),
                 ("/api/permission/saved", "/api/permission/saved/{}")]
    leftovers += [(f"/harlo/notes?projectID={project}", "/harlo/notes/{}") for project in projects]
    for listing, one in leftovers:
        found = stage.data(listing)
        found = found if isinstance(found, list) else found.get("automations") or []
        for item in found:
            try:
                stage.call("DELETE", one.format(item["id"]))
            except (urllib.error.HTTPError, KeyError):
                pass
    for job in stage.data("/api/experimental/job"):
        try:
            stage.call("POST", f"/api/experimental/job/{job['id']}/cancel")
        except (urllib.error.HTTPError, KeyError):
            pass
    for name in PROJECTS.PROJECTS:
        shutil.rmtree(stage.show / name, ignore_errors=True)
    (stage.show / "sessions.json").unlink(missing_ok=True)
    PROJECTS.make(stage.show)
    print(f"reset: {len(stage.data('/api/session?archived=false'))} sessions stay")
    return 0


def clear(stage):
    """Archives the sessions that aren't the sample projects'."""
    was_up = stage.file.exists()
    stage.up()
    show = str(stage.show)
    gone = 0
    for session in stage.data("/api/session?archived=false"):
        if not session["location"]["directory"].startswith(show):
            stage.call("PATCH", f"/api/session/{session['id']}", {"archived": True})
            gone += 1
    print(f"archived {gone} sessions; {len(stage.data('/api/session?archived=false'))} stay")
    if not was_up:
        stage.down()
    return 0


if __name__ == "__main__":
    sys.exit(main())
