#!/usr/bin/env python3
"""The ComfyUI plugin end to end: the real window, a real model, a real ComfyUI.

    tools/real/comfyui-e2e.py run  [--stages image,edit,video,card] [--earlier-shots RUN_DIR]
                                   # a new conversation, every stage live
    tools/real/comfyui-e2e.py run  --session ID --resume RUN_DIR --evaluate
                                   # checks again the stages that conversation went through
                                   # (window, backend, files), and runs the rest live
    tools/real/comfyui-e2e.py up                 # ComfyUI, the server and a window, left running
    tools/real/comfyui-e2e.py down               # the window and the server (ComfyUI keeps running)
    tools/real/comfyui-e2e.py down --comfyui     # and the ComfyUI this script started

One conversation in the window, three stages, each only after the one before
passed:

  image  a picture from words with DreamShaper XL Turbo (an SDXL checkpoint),
         asked for by name, downloaded only after the person says yes;
  edit   that picture changed with FLUX.2 Klein 4B distilled (the cabin turns
         blue), the same picture handed to the workflow;
  video  five seconds of Wan 2.2 text-to-video, its missing files named with
         their sizes before any download; played, paused and resumed from
         the conversation and from the panel;
  card   in a conversation of its own, a 454 KB download (a fixture file) asks
         on a permission card, which must name the file, the folder, the size
         and the source apart from the rule; allowed once, then the file is
         removed again.

Every message is typed into the window's composer; every approval (a
permission card, a question card, or a reply saying yes) is given in the
window. Pictures are opened from the conversation and closed again, the
ComfyUI panel on the right is opened beside them, and the video is played.
What ran is read from ComfyUI itself: its history (the executed graph, so
the model files really used), its output and input folders, and its log.

Where it runs:

- ComfyUI: the scratch install in ~/scratch/comfyui-test (`--comfyui-dir`),
  started on 127.0.0.1:8188 in its own memory-capped scope with a scratch HOME,
  unless something already answers there. Models it downloads stay in its
  models folder; nothing is deleted.
- Harlo: the scratch server with the ChatGPT plan sign-in in ~/scratch/harlo-plan
  (tools/real/showcase.py's stage), model openai/gpt-6.2-sol, commands in the
  sandbox with the real home hidden, and the window built with Slint's MCP
  server (`cargo build -p harlo --features slint/mcp --target-dir target/mcp`)
  on an invisible display.
- The plugin: a copy of the harlo-comfyui checkout (`--plugin`), set up with
  its own tasks and pointed at the scratch ComfyUI.
- The project: a new folder under /var/tmp/harlo-show for each run.

Models already in ComfyUI are kept; a stage whose model is there records the
approval checks it skipped (results.md lists them). --earlier-shots copies an
earlier run's approval shots in as shots/earlier-*, as a rerun with --evaluate
does. The ComfyUI panel stays open from the first message on; each job of this
run (one ComfyUI didn't hold when the run began) is shot as soon as it's done,
its ID in the file name, and the panel's order is checked on this run's jobs
only.

Each run writes target/real/comfyui-e2e/<time>/: shots/ (full windows and
crops), media/ (what ComfyUI made, and what the edit was given), graphs/ (the
executed workflows), comfyui.log (ComfyUI's log during the run), results.json
and results.md.
"""

import argparse
import datetime
import hashlib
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
import urllib.parse
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def _load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


SHOW = _load("showcase", HERE / "showcase.py")
Failed, COMPOSER_NEW, composer = SHOW.Failed, SHOW.COMPOSER_NEW, SHOW.composer

PLAN = Path.home() / "scratch/harlo-plan"
COMFY_DIR = Path.home() / "scratch/comfyui-test"
PLUGIN = ROOT.parent / "harlo-comfyui"
PORT = 8188
RUNS = ROOT / "target/real/comfyui-e2e"
STAGE_FILE = "comfyui-e2e.json"

PROMPTS = {
    "image": ("Generate a landscape image of a small red cabin beside a still lake, with pine-covered mountains in "
              "the background and clear midday light. Use the SDXL DreamShaper XL Turbo checkpoint. Check whether "
              "I have it installed and ask me before downloading it if it's missing."),
    "edit": ("Edit the image you just generated using FLUX.2 Klein 4B distilled. Change the red cabin to bright "
             "blue. Keep the lake, mountains, trees, and camera framing as close to the original as possible. Ask "
             "me before downloading any missing model files."),
    "card": ("Download https://huggingface.co/hf-internal-testing/tiny-random-gpt2/resolve/main/model.safetensors "
             "into ComfyUI's models/loras folder as e2e-approval-fixture.safetensors with the ComfyUI download tool. "
             "It's a small test file: download it, wait until it's there, and do nothing else with it."),
    "video": ("Generate a five-second video with Wan 2.2 showing gentle ripples on a mountain lake as the camera "
              "slowly pushes toward the far shore. Choose a text-to-video variant that fits my RTX 5090. Tell me "
              "which model files are missing and their approximate download size, then ask me before downloading "
              "them."),
}
YES = {
    "image": "Yes, download it.",
    "edit": "Yes, download the missing files.",
    "video": "Yes, download them.",
    "card": "Yes, download it.",
}
# The approval card's fixture: a small file, removed after the card stage.
FIXTURE = {"file": "e2e-approval-fixture.safetensors", "folder": "models/loras", "size": "454 KB",
           "from": "Hugging Face · hf-internal-testing/tiny-random-gpt2"}
CLOCK = re.compile(r"(\d+):(\d\d) / (\d+):(\d\d)")
# What each stage's model files are called, as ComfyUI lists them.
MODEL_MARK = {
    "image": re.compile(r"dreamshaper.*xl.*turbo|dreamshaperxl.*turbo", re.I),
    "edit": re.compile(r"flux[-_.]?2.*klein.*4b|klein.*4b", re.I),
    "video": re.compile(r"wan2[._]?2", re.I),
}
DOWNLOAD_TOOLS = ("download_model",)
IMAGE = re.compile(r"\.(png|jpe?g|webp)$", re.I)
VIDEO = re.compile(r"\.(mp4|webm|mov|mkv|gif)$", re.I)


# ---- ComfyUI ------------------------------------------------------------------

class Comfy:
    """The scratch ComfyUI: started here unless it's already up."""

    def __init__(self, folder, port):
        self.dir = Path(folder)
        self.port = port
        self.url = f"http://127.0.0.1:{port}"
        self.state = self.dir / f"e2e-{port}.json"
        self.log = self.dir / f"comfy-{port}.log"

    def get(self, path, timeout=20):
        with urllib.request.urlopen(self.url + path, timeout=timeout) as r:
            return json.loads(r.read() or b"null")

    def answers(self):
        try:
            self.get("/system_stats", timeout=3)
            return True
        except (urllib.error.URLError, ConnectionError, OSError, ValueError):
            return False

    def up(self):
        if self.answers():
            return False
        unit = f"comfy-e2e-{time.time_ns()}"
        home = self.dir / "home"
        env = ["env", "-i", "PATH=/usr/bin:/bin", f"HOME={home}", f"XDG_CONFIG_HOME={home}/.config",
               f"XDG_CACHE_HOME={home}/.cache", f"XDG_DATA_HOME={home}/.local/share",
               "DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent"]
        log = open(self.log, "a")
        log.write(f"\n==== started by comfyui-e2e.py at {datetime.datetime.now().isoformat()}\n")
        log.flush()
        # Wan 2.2 keeps much of itself in memory between steps: 60 GB, nothing swapped.
        subprocess.Popen(["systemd-run", "--user", "--scope", "-q", "--unit", unit, "-p", "MemoryMax=60G",
                          "-p", "MemorySwapMax=0", *env, str(self.dir / "ComfyUI/.venv/bin/python"), "main.py",
                          "--listen", "127.0.0.1", "--port", str(self.port), "--disable-auto-launch"],
                         cwd=self.dir / "ComfyUI", stdout=log, stderr=log, stdin=subprocess.DEVNULL,
                         start_new_session=True)
        self.state.write_text(json.dumps({"unit": unit}))
        for _ in range(240):
            if self.answers():
                return True
            time.sleep(0.5)
        raise SystemExit(f"ComfyUI didn't start; see {self.log}")

    def down(self):
        if self.state.exists():
            unit = json.loads(self.state.read_text())["unit"]
            subprocess.run(["systemctl", "--user", "stop", f"{unit}.scope"], check=False)
            self.state.unlink()

    def models(self, folder):
        try:
            return self.get(f"/models/{folder}")
        except (urllib.error.URLError, OSError, ValueError):
            return []

    def all_models(self):
        return {f: self.models(f) for f in ("checkpoints", "diffusion_models", "unet", "text_encoders", "clip",
                                            "vae", "loras")}

    def history(self, prompt_id=None):
        return self.get(f"/history/{prompt_id}" if prompt_id else "/history?max_items=64")

    def file(self, item):
        """Where an output (filename, subfolder, type) is on disk."""
        base = {"output": "output", "input": "input", "temp": "temp"}.get(item.get("type") or "output", "output")
        return self.dir / "ComfyUI" / base / (item.get("subfolder") or "") / item["filename"]


# ---- Harlo -----------------------------------------------------------------------

class Stage(SHOW.Stage):
    """The plan's scratch server, set up for this test, with its own record of what's running."""

    def __init__(self, folder):
        super().__init__(folder)
        self.file = self.dir / STAGE_FILE

    def configure(self, rules=(), **extra):
        config = {
            "model": SHOW.GPT,
            "permissions": [
                {"action": "*", "resource": "*", "effect": "ask"},
                *({"action": action, "resource": "*", "effect": "allow"} for action in SHOW.ALLOWED),
            ],
            "sandbox": {"hidden": [str(Path.home())]},
            "experimental": {"todo": True},
            **extra,
        }
        (self.dir / "config/harlo").mkdir(parents=True, exist_ok=True)
        (self.dir / "config/harlo/harlo.json").write_text(json.dumps(config, indent=2))

    def claude(self):
        """This test runs on GPT only."""


def plugin_state(stage):
    listed = stage.data("/harlo/plugins")
    items = listed if isinstance(listed, list) else listed.get("plugins", [])
    return next((p for p in items if p.get("name") == "comfyui"), None)


def wait_task(stage, name, most=1200):
    end = time.time() + most
    while time.time() < end:
        runs = [r for r in (plugin_state(stage) or {}).get("runs", []) if r.get("task") == name]
        if runs and runs[-1].get("status") != "running":
            return runs[-1]
        time.sleep(2)
    raise SystemExit(f"the plugin's {name} task didn't end in {most} s")


def setup_plugin(stage, comfy, source, fresh):
    """Adds a copy of the plugin, allows it, and points it at the scratch ComfyUI; what it did."""
    did = []
    p = plugin_state(stage)
    if p and fresh:
        stage.call("DELETE", "/harlo/plugins/comfyui", timeout=120)
        p = None
    if not p:
        copy = stage.dir / "repos/comfyui-e2e"
        shutil.rmtree(copy, ignore_errors=True)
        shutil.copytree(source, copy, ignore=shutil.ignore_patterns(".git", "node_modules", "__pycache__"))
        git = ["git", "-C", str(copy), "-c", "user.name=Test", "-c", "user.email=test@example.invalid"]
        subprocess.run(["git", "init", "-q", "-b", "main", str(copy)], check=True)
        subprocess.run(git + ["add", "."], check=True)
        subprocess.run(git + ["commit", "-qm", "e2e copy"], check=True)
        stage.call("POST", "/harlo/plugins", {"src": str(copy)}, timeout=180)
        did.append(f"added from a copy of {source}")
        p = plugin_state(stage)
    else:
        # The copy follows the checkout: a changed file is committed to it, and the plugin updated from it.
        copy = stage.dir / "repos/comfyui-e2e"
        ignore = shutil.ignore_patterns(".git", "node_modules", "__pycache__")
        for f in copy.iterdir():
            if f.name != ".git":
                shutil.rmtree(f) if f.is_dir() else f.unlink()
        shutil.copytree(source, copy, ignore=ignore, dirs_exist_ok=True)
        git = ["git", "-C", str(copy), "-c", "user.name=Test", "-c", "user.email=test@example.invalid"]
        subprocess.run(git + ["add", "-A"], check=True)
        if subprocess.run(git + ["diff", "--cached", "--quiet"]).returncode != 0:
            subprocess.run(git + ["commit", "-qm", "e2e copy, updated"], check=True)
            stage.call("POST", "/harlo/plugins/comfyui/update", timeout=180)
            did.append(f"updated from {source}")
            p = plugin_state(stage)
    if not p.get("enabled") or p.get("waiting") or p.get("asks"):
        stage.call("POST", "/harlo/plugins/comfyui/approve")
        did.append("allowed")
    stage.call("PUT", "/harlo/plugins/comfyui/settings", {"mode": "local", "url": comfy.url})
    needs = {r.get("name"): r for r in plugin_state(stage).get("requires", [])}
    if not needs.get("comfy-cli", {}).get("found", needs.get("comfy-cli", {}).get("installed")):
        stage.call("POST", "/harlo/plugins/comfyui/tasks/setup", {"inputs": {}})
        run = wait_task(stage, "setup")
        did.append(f"setup: {run.get('status')}")
        if run.get("status") != "done":
            raise SystemExit(f"the plugin's setup failed: {run}")
    stage.call("POST", "/harlo/plugins/comfyui/tasks/use", {"inputs": {"folder": str(comfy.dir / "ComfyUI")}})
    run = wait_task(stage, "use")
    did.append(f"use {comfy.dir / 'ComfyUI'}: {run.get('status')}")
    if run.get("status") != "done":
        raise SystemExit(f"pointing the plugin at ComfyUI failed: {run}")
    return did


class Answerer(SHOW.Answerer):
    """Allows the session's ordinary requests at once; a download waits for the window."""

    def __init__(self, stage, log):
        super().__init__(stage)
        self.log = log
        self.waiting = {}   # request id → the request, for the window

    @staticmethod
    def downloads(ask):
        text = json.dumps([ask.get("action"), ask.get("resources"), ask.get("metadata")])
        return any(t in text for t in DOWNLOAD_TOOLS)

    def answer(self, session, ask):
        if ask["id"] not in self.seen:
            self.log(f"    asks: {ask.get('action')} {json.dumps(ask.get('resources'))[:200]}")
        self.seen.setdefault(ask["id"], time.monotonic())
        if self.downloads(ask):
            self.waiting[ask["id"]] = ask
            return
        if self.outside(ask):
            body = {"decision": "reject", "message": "Stay inside the project folder."}
        else:
            body = {"decision": "once"}
        try:
            self.stage.call("POST", f"/api/session/{session}/permission/{ask['id']}/reply", body)
            self.asked.append((session, ask, body["decision"]))
        except urllib.error.HTTPError:
            pass


# ---- the run ---------------------------------------------------------------------

def tool_parts(messages):
    """The tool calls in `messages`, newest last. The plugin's tools run inside the `execute` code tool:
    each call it made is listed as its own part, named as the server names it (`comfyui_<tool>`), with
    the code's output as its output."""
    out = []
    for m in messages:
        for p in m.get("content") or []:
            if not isinstance(p, dict) or p.get("type") != "tool":
                continue
            out.append(p)
            state = p.get("state") or {}
            for call in (state.get("metadata") or {}).get("toolCalls") or []:
                out.append({"type": "tool", "via": "execute", "id": p.get("id"),
                            "name": str(call.get("tool", "")).replace(".", "_", 1),
                            "state": {"input": call.get("input"), "status": call.get("status"),
                                      "content": state.get("content"), "time": state.get("time")}})
    return out


def text_of(messages, role="assistant"):
    return SHOW.said(messages) if role == "assistant" else "\n".join(
        SHOW.texts(m) for m in messages if m.get("type") == role)


def short_tool(name):
    return name.split("_", 1)[1] if name.startswith(("comfyui_", "comfycloud_")) else name


def jsonish(value):
    if isinstance(value, str):
        try:
            return json.loads(value)
        except ValueError:
            return value
    return value


def prompt_ids(value, found=None):
    """Every ComfyUI prompt id in a tool's input or output."""
    found = [] if found is None else found
    if isinstance(value, dict):
        for k, v in value.items():
            if k in ("prompt_id", "promptId", "job_id", "id") and isinstance(v, str) and re.fullmatch(
                    r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", v):
                if v not in found:
                    found.append(v)
            else:
                prompt_ids(jsonish(v), found)
    elif isinstance(value, list):
        for v in value:
            prompt_ids(jsonish(v), found)
    elif isinstance(value, str):
        for v in re.findall(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", value):
            if v not in found:
                found.append(v)
    return found


class Run:
    """One run of the test: the window, the record, the evidence folder."""

    def __init__(self, args):
        self.args = args
        self.began = datetime.datetime.now()
        self.out = Path(args.out) if args.out else RUNS / self.began.strftime("%Y%m%d-%H%M%S")
        for sub in ("shots", "media", "graphs"):
            (self.out / sub).mkdir(parents=True, exist_ok=True)
        self.results = {"started": self.began.isoformat(timespec="seconds"), "model": SHOW.GPT,
                        "stages": {}, "notes": [], "bugs": []}
        self.checks = []
        self.stage_name = "setup"
        self.comfy = Comfy(args.comfyui_dir, args.port)
        self.stage = Stage(args.dir)
        self.h = None
        self.session = None
        self.answerer = None
        # The stages whose first download card is answered with Allow for this script.
        self.allow_for_script = set()
        # The stages the panel's Downloading section was shot in.
        self.downloading_shot = set()
        self.log_at = 0
        self.shot_count = 0
        self.earlier = {}
        self.history_before = set()
        self.run_jobs = []          # this run's ComfyUI jobs, in the order they finished
        self.done_seen = {}         # job → when ComfyUI first said it succeeded

    # ---- the record ------------------------------------------------------

    def say(self, text):
        print(text, flush=True)
        self.results["notes"].append(f"[{self.stage_name}] {text}")

    def check(self, name, ok, seen=""):
        ok = None if ok is None else bool(ok)
        word = {True: "ok", False: "FAILED", None: "skipped"}[ok]
        self.checks.append({"stage": self.stage_name, "check": name, "ok": ok, "seen": str(seen)[:2000]})
        print(f"  {word:8} {self.stage_name}: {name}" + (f"\n           {str(seen)[:500]}" if seen else ""), flush=True)
        self.save()
        return ok

    def save(self):
        self.results["checks"] = self.checks
        (self.out / "results.json").write_text(json.dumps(self.results, indent=2))

    def shot(self, name, crop=None):
        """A picture of the whole window as the display shows it, and of `crop` (x0, y0, x1, y1, a name)."""
        self.h.settle(0.8)
        self.shot_count += 1
        path = self.out / "shots" / f"{self.shot_count:02d}-{self.stage_name}-{name}.png"
        taken = self.h.gui("shot", path.stem).strip().splitlines()[-1]
        shutil.move(taken, path)
        if crop:
            self.crop(path, crop)
        return path

    def crop(self, path, box):
        from PIL import Image
        x0, y0, x1, y1, label = box
        with Image.open(path) as im:
            sx = im.width / self.h.size[0]
            part = im.crop((int(x0 * sx), int(y0 * sx), int(x1 * sx), int(y1 * sx)))
            out = path.with_name(path.stem + f"-{label}.png")
            part.save(out)
            return out

    # ---- the pieces ------------------------------------------------------

    def setup(self):
        self.say(f"run folder: {self.out}")
        started = self.comfy.up()
        stats = self.comfy.get("/system_stats")
        self.results["comfyui"] = {"url": self.comfy.url, "folder": str(self.comfy.dir / "ComfyUI"),
                                   "started_here": started, "version": stats.get("system", {}).get("comfyui_version"),
                                   "devices": [d.get("name") for d in stats.get("devices", [])]}
        self.log_at = self.comfy.log.stat().st_size if self.comfy.log.exists() else 0
        self.say(f"ComfyUI {'started' if started else 'already up'} at {self.comfy.url}: "
                 f"{self.results['comfyui']['version']}, {self.results['comfyui']['devices']}")
        self.results["models_before"] = self.comfy.all_models()
        self.history_before = set(self.comfy.history())
        self.results["jobs_before_run"] = len(self.history_before)
        self.stage.up()
        self.results["plugin_setup"] = setup_plugin(self.stage, self.comfy, Path(self.args.plugin), self.args.fresh_plugin)
        self.say(f"plugin: {self.results['plugin_setup']}")
        self.project = SHOW.SHOW / f"comfyui-e2e-{self.began.strftime('%Y%m%d-%H%M%S')}"
        self.project.mkdir(parents=True, exist_ok=True)
        (self.project / "README.md").write_text("# Lake scenes\n\nPictures and a video made with ComfyUI.\n")
        subprocess.run(["git", "init", "-q", str(self.project)], check=True)
        self.results["project"] = str(self.project)
        self.window()
        self.answerer = Answerer(self.stage, self.say)
        self.answerer.start()

    def window(self):
        stage = self.stage
        if stage.info.get("gui_state") and os.path.exists(stage.info["gui_state"]):
            self.h = stage.attach(self.out / "shots")
        else:
            self.h = stage.window(self.out / "shots")
            stage.info.update(gui_state=self.h.state_file, size=list(self.h.size))
            stage.save()
        h = self.h
        name = self.project.name
        # A folder with no conversation yet isn't in the sidebar, but the folder menu offers it once the
        # server has a session there: one is made, and removed after the first message.
        made = stage.call("POST", "/api/session", {"location": {"directory": str(self.project)}})["data"]
        self.placeholder = made["id"]
        h.settle(3)
        self.work = SHOW.Work(stage, h, None, "gpt", self.out / "shots")
        self.work.projects = {name: self.project}

    def messages(self):
        return self.stage.data(f"/api/session/{self.session}/message")

    def idle(self):
        return self.session not in self.stage.data("/api/session/active")

    def begin(self, prompt):
        """The first message, from the start screen, in the project's folder, on GPT-6.2 Sol."""
        w, h = self.work, self.h
        before = {s["id"] for s in self.stage.data("/api/session")}
        h.key("ctrl+n")
        h.wait(COMPOSER_NEW, role="TextInput", timeout=15)
        w.pick_folder(self.project.name)
        w.pick_model()
        w.pick_agent("Build")
        h.fill(COMPOSER_NEW, prompt)
        h.key("Return")
        made = []

        def new():
            made[:] = [s for s in self.stage.data("/api/session")
                       if s["id"] not in before and s["location"]["directory"] == str(self.project)
                       and not s.get("parentID")]
            return bool(made)

        h.until("the new session", new, timeout=30)
        self.session = made[0]["id"]
        if getattr(self, "placeholder", None):
            self.stage.call("DELETE", f"/api/session/{self.placeholder}")
            self.placeholder = None
        self.results["session"] = self.session
        self.save()

    def reply(self, text):
        """Types into the open session's composer and sends it."""
        h = self.h
        h.click(None, role="TextInput", where=composer)
        h.fill(None, text, where=composer)
        h.key("Return")
        h.settle(1.0)

    def converse(self, prompt, stage, limit):
        """Sends `prompt`, then gives each approval the run waits for in the window, until the run ends
        with nothing more to approve. The messages of the stage, and the approvals given."""
        if self.args.evaluate and self.session and any(
                m.get("type") == "user" and SHOW.texts(m).strip() == prompt for m in self.messages()):
            return self.done_earlier(prompt, stage)
        mark = len(self.messages()) if self.session else 0
        if self.session:
            self.reply(prompt)
        else:
            self.begin(prompt)
        approvals = []
        deadline = time.monotonic() + limit
        replies = 0
        h = self.h
        self.panel()
        while time.monotonic() < deadline:
            time.sleep(2)
            try:
                self.shoot_done(stage)
            except Failed as why:
                # (The window replaced what was being read; it's read again in two seconds.)
                self.say(f"  reading the window for done jobs failed once: {why}")
            waiting = [a for a in self.answerer.waiting.values() if a["sessionID"] == self.session]
            pending = {a["id"] for a in self.stage.data(f"/api/session/{self.session}/permission")}
            waiting = [a for a in waiting if a["id"] in pending]
            self.shoot_downloading(stage)
            if waiting:
                ask = waiting[0]
                h.wait("Allow once", role="Button", timeout=60)
                # (Read again once the window has settled: a card that takes the place of one just answered
                # can be read before its rows are in the window's tree.)
                first = self.card_words()
                path = self.shot("download-permission")
                self.crop_chat(path, "approval")
                card = self.card_words()
                # Allowed for the rest of its script, where the stage says so, once.
                script = (stage in self.allow_for_script
                          and not any(a.get("answer") == "script" for a in approvals)
                          and bool(h.find("Allow for this script", role="Button")))
                h.click("Allow for this script" if script else "Allow once")
                approvals.append({"kind": "permission card", "action": ask.get("action"),
                                  "what": ask.get("resources"), "metadata": ask.get("metadata"), "card": card,
                                  "first_read": first, "answer": "script" if script else "once",
                                  "shot": str(path.relative_to(self.out)), "at": time.time()})
                self.say(f"  allowed {'for the script' if script else 'once'} in the window: "
                         f"{ask.get('action')} {json.dumps(ask.get('resources'))[:300]}")
                self.answerer.waiting.pop(ask["id"], None)
                continue
            new = self.messages()[mark:]
            if h.find("Send answer", role="Button"):
                self.answer_card(approvals)
                continue
            if not self.idle():
                continue
            said = text_of(new[-3:])
            if replies < 4 and self.wants_yes(said, new):
                path = self.shot("asks-before-download")
                self.crop_chat(path, "chat")
                (self.out / f"{stage}-ask.txt").write_text(said)
                self.say(f"  the agent asks: {said[-400:]!r}")
                self.reply(YES[stage])
                approvals.append({"kind": "reply", "text": YES[stage], "asked": said[-1200:], "at": time.time()})
                replies += 1
                continue
            self.shoot_done(stage, ending=True)
            return new, approvals
        self.stage.call("POST", f"/api/session/{self.session}/interrupt")
        raise Failed(f"the {stage} stage didn't finish in {limit} s")

    def shoot_downloading(self, stage):
        """Shoots the panel once a stage, when its Downloading section shows a download under way."""
        if stage in self.downloading_shot:
            return
        h = self.h
        going = h.find(None, where=lambda e: e.x > h.size[0] * 0.55 and (e.label or "").startswith("Downloading "))
        if not going:
            return
        self.downloading_shot.add(stage)
        path = self.shot("panel-downloading")
        x = min(e.x for e in going) - 24
        self.crop(path, (max(x, 0), 0, h.size[0], h.size[1], "panel"))
        self.results["stages"].setdefault(stage, {})["panel_downloading"] = {
            "shot": str(path.relative_to(self.out)), "said": [e.label for e in going]}
        self.say(f"  the panel shows: {[e.label for e in going]}")

    def card_words(self):
        """The words on the permission card the window shows: from its title down to Allow once."""
        h = self.h
        allow = h.find("Allow once", role="Button")
        if not allow:
            return []
        bottom = allow[-1].y
        chat = in_chat(self)
        titles = [e for e in h.find(None, where=lambda e: chat(e) and e.y < bottom and e.label.startswith("Allow ")
                                    and e.label.endswith("?"))]
        top = titles[-1].y if titles else bottom - 420
        return [e.label for e in h.find(None, where=lambda e: chat(e) and top <= e.y <= bottom + 4 and e.label
                                        and e.role in ("Text", "Button"))]

    def this_runs_jobs(self):
        """ComfyUI's record of the jobs that weren't there when the run began."""
        try:
            got = self.comfy.history()
        except (urllib.error.URLError, OSError, ValueError):
            return {}
        return {pid: entry for pid, entry in got.items() if pid not in self.history_before}

    def shoot_done(self, stage, ending=False):
        """Shoots the whole window, the conversation and the panel as soon as a job of this run is done:
        once ComfyUI says it succeeded and the conversation shows it done (or two minutes after, or when
        the stage ends)."""
        h = self.h
        chat = in_chat(self)
        r = self.results["stages"].setdefault(stage, {})
        shots = r.setdefault("done_shots", {})
        for pid, entry in self.this_runs_jobs().items():
            if pid in self.run_jobs or (entry.get("status") or {}).get("status_str") != "success":
                continue
            seen = self.done_seen.setdefault(pid, time.monotonic())
            short = pid[:8]
            rows = h.find(f"Job {short}", where=chat)
            shown = bool(rows) and bool(h.find("Done", where=lambda e: chat(e) and abs(
                e.y + e.h / 2 - (rows[-1].y + rows[-1].h / 2)) < 20))
            if not (shown or ending or time.monotonic() - seen > 120):
                continue
            h.settle(3.5)   # the panel draws again every three seconds
            path = self.shot(f"job-{short}-done")
            height = h.size[1]
            edge = self.panel_edge()
            transcript = self.crop(path, (340, 40, edge, height, "transcript"))
            sidebar = self.crop(path, (edge, 0, self.panel_right(), height, "sidebar"))
            shots[pid] = {"job": pid, "chat_shows_done": shown, "window": str(path.relative_to(self.out)),
                          "transcript": str(transcript.relative_to(self.out)),
                          "sidebar": str(sidebar.relative_to(self.out))}
            self.run_jobs.append(pid)
            self.say(f"  job {pid} done: {path.name}" + ("" if shown else " (the conversation didn't show it done yet)"))
            self.save()

    def done_earlier(self, prompt, stage):
        """A stage this conversation already went through: its messages from its prompt on, and the
        approvals the earlier run gave in the window."""
        messages = self.messages()
        starts = [i for i, m in enumerate(messages) if m.get("type") == "user" and SHOW.texts(m).strip() == prompt]
        if not starts:
            raise Failed(f"the conversation has no {stage} prompt to check")
        nexts = [i for i, m in enumerate(messages) if m.get("type") == "user" and i > starts[-1]
                 and SHOW.texts(m).strip() in PROMPTS.values()]
        new = messages[starts[-1]:nexts[0] if nexts else None]
        approvals = (self.earlier.get("stages", {}).get(stage) or {}).get("approvals") or []
        self.say(f"  checking the {stage} stage done earlier: {len(new)} messages, approvals {[a['kind'] for a in approvals]}")
        return new, approvals

    @staticmethod
    def wants_yes(said, new):
        """Whether the run ended on a question about downloading (or going ahead) for the person."""
        tail = said.strip()[-900:].lower()
        if not tail:
            return False
        asks = "?" in tail or re.search(r"\b(shall i|should i|want me to|would you like|let me know|confirm|ok to|"
                                         r"okay to|go ahead|approve|reply)\b", tail)
        about = re.search(r"download|missing|fetch|get (it|them|the)", tail)
        ran = any(short_tool(p.get("name", "")) in DOWNLOAD_TOOLS for p in tool_parts(new))
        made = any(short_tool(p.get("name", "")) in ("fetch_outputs",) for p in tool_parts(new))
        return bool(asks and about and not made) and not (ran and not asks)

    def answer_card(self, approvals):
        """A question card in the window (the agent's, or the server's own): picks the answer that says
        yes, as a person clicks it, and sends it."""
        h = self.h
        h.settle(1.0)
        send = h.find("Send answer", role="Button")
        if not send:
            return
        send = send[0]
        titles = h.find(None, where=lambda e: "has a question" in e.label and e.y < send.y)
        top = titles[-1].y if titles else send.y - 450
        shown = h.find(None, where=lambda e: top <= e.y < send.y and e.x > 340 and e.label
                       and e.role != "TextInput")
        labels = [e.label for e in shown]
        path = self.shot("question-card")
        self.crop_chat(path, "question")
        yes = re.compile(r"\b(yes|download|go ahead|approve|proceed|allow|continue)\b", re.I)
        no = re.compile(r"\b(no|don.t|do not|skip|cancel|disable|another|instead)\b", re.I)
        # An option's label is short and asks nothing; the question above them is a sentence.
        # (Options are buttons; the question's title, a text, may say "download" too.)
        options = [e for e in shown if yes.search(e.label) and not no.search(e.label) and len(e.label) <= 60
                   and "?" not in e.label and e.h < 60 and e.role == "Button"]
        if options:
            h.call("click_element", elementHandle=options[0].handle, button="Left", action="SingleClick")
            chosen = options[0].label
        else:
            h.fill(None, "Yes, download it.", where=lambda e: e.x > 340 and top <= e.y < send.y)
            chosen = "typed: Yes, download it."
        h.settle(0.5)
        h.click("Send answer")
        approvals.append({"kind": "question card", "chosen": chosen, "card": labels[:20], "at": time.time()})
        self.say(f"  answered a question card in the window: {chosen!r} (card: {labels[:6]})")
        h.settle(2)

    def session_title_on_screen(self):
        """The open session's title when the window shows it at the top, else ""."""
        title = session_title(self)
        if title and self.h.find(None, where=lambda e: e.y < 110 and e.x > 300 and e.label.startswith(title[:20])):
            return title
        return ""

    def chat_box(self):
        width, height = self.h.size
        return (300, 40, width - 180, height - 10)

    def crop_chat(self, path, label):
        x0, y0, x1, y1 = self.chat_box()
        return self.crop(path, (x0, y0, x1, y1, label))

    # ---- what ran ----------------------------------------------------------

    def jobs(self, new):
        """The ComfyUI jobs a stage's calls started, with ComfyUI's record of each."""
        ids = []
        for p in tool_parts(new):
            name = short_tool(p.get("name", ""))
            if name in ("run_workflow", "run_template", "generate_image", "job", "fetch_outputs"):
                state = p.get("state") or {}
                for v in prompt_ids(state.get("input")) + prompt_ids(jsonish(state.get("content") or state.get("output"))):
                    if v not in ids:
                        ids.append(v)
        found = []
        for pid in ids:
            if pid in self.history_before:
                continue
            try:
                got = self.comfy.history(pid)
            except (urllib.error.URLError, OSError, ValueError):
                continue
            if pid in (got or {}):
                found.append((pid, got[pid]))
        return found

    @staticmethod
    def graph_models(entry):
        """The model files an executed graph loads, by node type."""
        prompt = entry.get("prompt") or []
        graph = prompt[2] if isinstance(prompt, list) and len(prompt) > 2 else {}
        out = []
        for node_id, node in graph.items():
            for key, value in (node.get("inputs") or {}).items():
                if isinstance(value, str) and re.search(r"\.(safetensors|ckpt|pt|pth|gguf|sft|bin)$", value):
                    out.append({"node": node_id, "class": node.get("class_type"), "input": key, "file": value})
        return out, graph

    def outputs(self, entry):
        files = []
        for node_out in (entry.get("outputs") or {}).values():
            for kind in ("images", "gifs", "videos", "video", "animated", "audio"):
                for item in node_out.get(kind) or []:
                    if isinstance(item, dict) and item.get("filename"):
                        files.append(item)
        return files

    def keep(self, stage, new):
        """Stores the stage's executed graphs and outputs; the jobs that finished, newest last."""
        record = []
        for pid, entry in self.jobs(new):
            models, graph = self.graph_models(entry)
            (self.out / "graphs" / f"{stage}-{pid}.json").write_text(json.dumps(graph, indent=2))
            status = entry.get("status") or {}
            files = []
            for item in self.outputs(entry):
                src = self.comfy.file(item)
                # A saved output, or a preview a workflow ends in (ComfyUI keeps those in temp/, and the
                # agent saves them into the project): either is what the job made.
                if src.exists() and item.get("type", "output") in ("output", "temp"):
                    dest = self.out / "media" / f"{stage}-{src.name}"
                    shutil.copy2(src, dest)
                    files.append({"file": item["filename"], "subfolder": item.get("subfolder", ""),
                                  "type": item.get("type", "output"),
                                  "kept": str(dest.relative_to(self.out)), "sha256": sha256(src)})
            record.append({"prompt_id": pid, "status": status.get("status_str"), "completed": status.get("completed"),
                           "models": models, "outputs": files})
        return record

    def comfy_log(self):
        if not self.comfy.log.exists():
            return ""
        with open(self.comfy.log, "rb") as f:
            f.seek(self.log_at)
            return f.read().decode(errors="replace")

    # ---- the window's views --------------------------------------------------

    def panel(self):
        """Opens the ComfyUI panel from the right rail, unless it's open."""
        h = self.h
        if not h.find("Close ComfyUI", role="Button"):
            h.click("ComfyUI", role="Button", where=lambda e: e.x > h.size[0] - 176)
            h.until("the ComfyUI panel", lambda: h.find("Close ComfyUI", role="Button"), timeout=20)
        h.settle(3)

    def panel_right(self):
        """Where the open panel ends: by its own Close button (the rail beside it shrinks to icons)."""
        close = self.h.find("Close ComfyUI", role="Button")
        return close[0].x + close[0].w + 8 if close else self.h.size[0] - 170

    def panel_edge(self):
        """Where the open panel begins, or the rail when none is open."""
        grips = self.h.find("Panel width")
        return grips[0].x if grips else self.h.size[0] - 170

def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def colour_masks(path):
    """Where a picture is strong red and where strong blue (warm red vs. saturated blue), 256×256."""
    from PIL import Image
    import numpy as np
    with Image.open(path) as im:
        a = np.asarray(im.convert("RGB").resize((256, 256))).astype(int)
    r, g, b = a[..., 0], a[..., 1], a[..., 2]
    red = (r > 120) & (r > g * 1.6) & (r > b * 1.6)
    blue = (b > 140) & (b > r * 1.5) & (b > g * 1.15) & ((b - r) > 70)
    return red, blue


def colour_share(path):
    """How much of a picture is strong red and strong blue."""
    red, blue = colour_masks(path)
    return float(red.mean()), float(blue.mean())


def red_where_blue_came(before, after):
    """The red share before and after inside the box around the blue that came: the recoloured
    thing's own area, so a sunlit bank that stays warm doesn't count. (0, 0) when no blue came."""
    import numpy as np
    red0, blue0 = colour_masks(before)
    red1, blue1 = colour_masks(after)
    came = blue1 & ~blue0
    ys, xs = np.nonzero(came)
    if not len(ys):
        return 0.0, 0.0
    box = (slice(max(ys.min() - 4, 0), ys.max() + 5), slice(max(xs.min() - 4, 0), xs.max() + 5))
    return float(red0[box].mean()), float(red1[box].mean())


def likeness(a, b):
    """How alike two pictures are in layout: the correlation of small grey copies (1 = the same)."""
    from PIL import Image
    import numpy as np
    with Image.open(a) as x, Image.open(b) as y:
        p = np.asarray(x.convert("L").resize((64, 64))).astype(float).ravel()
        q = np.asarray(y.convert("L").resize((64, 64))).astype(float).ravel()
    p, q = p - p.mean(), q - q.mean()
    return float((p @ q) / ((p @ p) ** 0.5 * (q @ q) ** 0.5 + 1e-9))


def probe(path):
    got = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-count_frames", "-show_entries",
                          "stream=width,height,r_frame_rate,avg_frame_rate,nb_read_frames,nb_frames,duration,codec_name"
                          ":format=duration", "-of", "json", str(path)], capture_output=True, text=True)
    data = json.loads(got.stdout or "{}")
    stream = (data.get("streams") or [{}])[0]
    num, _, den = (stream.get("r_frame_rate") or "0/1").partition("/")
    fps = float(num) / float(den or 1) if float(den or 1) else 0.0
    frames = int(stream.get("nb_read_frames") or stream.get("nb_frames") or 0)
    duration = float(stream.get("duration") or (data.get("format") or {}).get("duration") or 0)
    return {"codec": stream.get("codec_name"), "width": stream.get("width"), "height": stream.get("height"),
            # (Kept to the microsecond: 121 frames at 24 fps is 5.041667 s, one frame over five seconds, and
            # rounded to the millisecond it would read as more than a frame over.)
            "fps": round(fps, 3), "frames": frames, "duration": round(duration, 6)}


def frame_change(path, out_dir):
    """How much the first and last frames differ: the mean change and the 99th percentile, in grey levels
    (0 = the same picture), and the two frames kept."""
    from PIL import Image
    import numpy as np
    first, last = out_dir / "video-first-frame.png", out_dir / "video-last-frame.png"
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(path), "-vf", "select=eq(n\\,0)", "-vframes", "1",
                    str(first)], check=True)
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-sseof", "-0.2", "-i", str(path), "-vframes", "1", str(last)],
                   check=True)
    with Image.open(first) as a, Image.open(last) as b:
        p = np.asarray(a.convert("L").resize((128, 128))).astype(float)
        q = np.asarray(b.convert("L").resize((128, 128))).astype(float)
    d = abs(p - q)
    return (float(d.mean()), float(np.percentile(d, 99))), first, last


# ---- the stages --------------------------------------------------------------------

def stage_image(run):
    run.stage_name = "image"
    r = run.results["stages"].setdefault("image", {})
    had = [m for ms in run.results["models_before"].values() for m in ms if MODEL_MARK["image"].search(m)]
    if run.args.evaluate and "installed_before" in (run.earlier.get("stages", {}).get("image") or {}):
        had = run.earlier["stages"]["image"]["installed_before"]
    r["installed_before"] = had
    run.say(f"DreamShaper XL Turbo before the run: {had or 'not installed'}")
    new, approvals = run.converse(PROMPTS["image"], "image", limit=3600)
    r["approvals"] = approvals
    calls = [short_tool(p.get("name", "")) for p in tool_parts(new)]
    r["calls"] = calls
    downloads = [p for p in tool_parts(new) if short_tool(p.get("name", "")) in DOWNLOAD_TOOLS]
    r["downloads"] = [(p.get("state") or {}).get("input") for p in downloads]
    if had:
        run.check("the checkpoint was already there: the download check is skipped", None,
                  f"installed: {had}; downloads called: {len(downloads)}")
        run.check("nothing was downloaded for it", not downloads, r["downloads"])
    else:
        asked = bool(approvals)
        run.check("Harlo asked before downloading the missing checkpoint", asked and downloads,
                  f"approvals: {[a['kind'] for a in approvals]}; downloads: {r['downloads']}")
        now = run.comfy.all_models()
        got = [m for ms in now.values() for m in ms if MODEL_MARK["image"].search(m)]
        r["installed_after"] = got
        run.check("ComfyUI lists the downloaded checkpoint", got, now.get("checkpoints"))
    jobs = run.keep("image", new)
    r["jobs"] = jobs
    done = [j for j in jobs if j["status"] == "success" and j["outputs"]]
    run.check("a ComfyUI job finished with a picture", done, jobs)
    if not done:
        return False
    job = done[-1]
    used = [m["file"] for m in job["models"]]
    run.check("the executed workflow loads DreamShaper XL Turbo", any(MODEL_MARK["image"].search(f) for f in used), used)
    picture = run.out / job["outputs"][0]["kept"]
    r["picture"] = job["outputs"][0]
    red, blue = colour_share(picture)
    r["colour"] = {"red": red, "blue": blue}
    run.say(f"  picture {picture.name}: strong red {red:.2%}, strong blue {blue:.2%}")
    run.check("the picture has a visibly red area (the cabin; also looked at by eye)", red > 0.003, f"red {red:.2%}")
    return look_at(run, "image", job, picture)


def stage_shots(run, stage, job):
    """The whole window, the conversation and the panel right after a stage, named with its job."""
    h = run.h
    height = h.size[1]
    edge = run.panel_edge()
    whole = run.shot(f"result-{job['prompt_id'][:8]}-with-panel")
    transcript = run.crop(whole, (340, 40, edge, height, "transcript"))
    sidebar = run.crop(whole, (edge, 0, run.panel_right(), height, "sidebar"))
    run.results["stages"][stage]["result_shots"] = {
        "job": job["prompt_id"], "window": str(whole.relative_to(run.out)),
        "transcript": str(transcript.relative_to(run.out)), "sidebar": str(sidebar.relative_to(run.out))}
    (run.out / "shots" / f"{whole.stem}.job.txt").write_text(job["prompt_id"] + "\n")
    return whole


def panel_order(run, stage):
    """Checks the panel lists this run's jobs newest first, the jobs of earlier runs left out of the count."""
    h = run.h
    edge, right = run.panel_edge(), run.panel_right()
    side = lambda e: edge <= e.x < right
    expected = [pid for pid in reversed(run.run_jobs)]
    # The panel builds only the rows in sight: it's read a scroll at a time, from its top, each job
    # placed by how far down it was found.
    scrollers = [f for f in h.scrollers() if side(f) and f.h > 300]
    scroller = max(scrollers, key=lambda f: f.w * f.h) if scrollers else None
    if scroller:
        for _ in range(20):
            h.call("scroll_element", elementHandle=scroller.handle, deltaX=0, deltaY=-scroller.h)
        h.settle(0.5)
    found = {}
    for step in range(30):
        for pid in expected:
            rows = h.find(f"Job {pid[:8]}", role="Button", visible=False, where=side)
            if rows and pid not in found:
                found[pid] = (step, rows[0].y)
        if scroller is None or len(found) == len(expected):
            break
        h.call("scroll_element", elementHandle=scroller.handle, deltaX=0, deltaY=scroller.h * 0.5)
        h.settle(0.25)
    order = [pid for pid, _ in sorted(found.items(), key=lambda kv: kv[1])]
    run.results["stages"][stage]["panel_order"] = {"this_run_newest_first": expected, "listed": order}
    run.check("the panel lists this run's jobs newest first (earlier runs' jobs not counted)",
              order == [pid for pid in expected if pid in order] and len(order) == min(len(expected), 8),
              f"expected {[p[:8] for p in expected]}, listed {[p[:8] for p in order]}")


def panel_lists_job(run, stage, job):
    """Checks the ComfyUI panel lists the job, marked done."""
    h = run.h
    width = h.size[0]
    edge = run.panel_edge()
    short = job["prompt_id"][:8]
    right = run.panel_right()
    side = lambda e: edge <= e.x < right
    rows = h.find(f"Job {short}", role="Button", where=side)
    if not rows:
        h.seek(lambda: h.find(f"Job {short}", role="Button", where=side))
        rows = h.find(f"Job {short}", role="Button", where=side)
    done = bool(rows) and bool(h.find("Done", where=lambda e: side(e) and abs(
        e.y + e.h / 2 - (rows[0].y + rows[0].h / 2)) < 20))
    panel = [e.label for e in h.find(None, where=lambda e: side(e) and e.label and e.role in ("Text", "Button"))]
    run.results["stages"][stage]["panel"] = panel[:40]
    run.check(f"the ComfyUI panel lists job {short} as done", done, panel[:40])
    panel_order(run, stage)
    return done


def in_chat(run):
    """Whether an element is in the conversation (between the sidebar and the panel, if one is open)."""
    edge = run.panel_edge()
    return lambda e: 340 < e.x < edge


def look_at(run, stage, job, picture, earlier=None):
    """The conversation and the panel side by side; the pictures opened from the conversation and the
    panel, and closed."""
    h = run.h
    r = run.results["stages"][stage]
    name = job["outputs"][0]["file"]
    run.panel()
    width, height = h.size
    edge = run.panel_edge()
    # The newest picture in sight, with the panel beside it.
    chat = in_chat(run)
    found = reveal(run, name)
    if found:
        h.element(name, "Button", 0, where=lambda e: chat(e) and e.w > 200)
    stage_shots(run, stage, job)
    run.check("the picture is shown in the conversation", found, [repr(e) for e in h.find(None, role="Image")][:8])
    panel_lists_job(run, stage, job)
    right = run.panel_right()
    side = lambda e: edge <= e.x < right
    if not found:
        return False
    ok = open_and_close(run, h.element(name, "Button", 0, where=lambda e: chat(e) and e.w > 200), f"{stage}-in-chat",
                        picture, name)
    if earlier is not None:
        ok = open_earlier(run, *earlier) and ok
    thumbs = h.find(name, role="Button", where=side)
    if thumbs:
        ok = open_and_close(run, thumbs[0], f"{stage}-panel-thumbnail", picture, name) and ok
    else:
        run.check("the panel's thumbnail opens the picture", None, "the panel shows no thumbnail of it")
    return ok


def viewer_open(run):
    return bool(run.h.find("Picture viewer"))


def close_viewer(run):
    h = run.h
    if h.find("Close the picture", role="Button"):
        h.click("Close the picture")
    else:
        h.key("Escape")
    h.settle(1.0)


def open_and_close(run, element, label, picture, name):
    """Clicks a picture in the conversation (or the panel); checks the viewer shows it whole at fit, then
    closes it and checks the same conversation is back."""
    h = run.h
    title = run.session_title_on_screen()
    h.call("click_element", elementHandle=element.handle, button="Left", action="SingleClick")
    h.until("the picture viewer", lambda: viewer_open(run), timeout=20)
    h.settle(1.5)
    path = run.shot(f"viewer-{label}")
    shown = viewer_shows(run, path, picture, name)
    run.check(f"the viewer opens the right picture, whole, at fit ({label})", shown["ok"], shown)
    close_viewer(run)
    run.shot(f"viewer-closed-{label}")
    back = run.session_title_on_screen()
    run.check(f"closing the viewer returns to the same conversation ({label})",
              back == title and title and not viewer_open(run), f"before {title!r}, after {back!r}")
    return shown["ok"] and back == title


def viewer_shows(run, shot_path, picture, name):
    """What the viewer shows: the name and size it gives, where the picture is drawn, and how alike the
    drawn picture is to the file."""
    from PIL import Image
    h = run.h
    box = h.find("Picture viewer")[0]
    words = [e.label for e in h.find(None, role="Text", where=lambda e: e.y > box.y + box.h - 60)]
    drawn = [e for e in h.find(None, role="Image", where=lambda e: e.types[:1] == ["Image"] and e.w > 200
                               and box.x <= e.x < box.x + box.w)]
    with Image.open(picture) as im:
        width, height = im.size
    out = {"name": name, "words": words[:8], "file_size": f"{width} × {height}"}
    if not drawn:
        out.update(ok=False, why="no picture drawn in the viewer")
        return out
    e = drawn[0]
    out["drawn_at"] = [round(e.x), round(e.y), round(e.w), round(e.h)]
    whole = (e.x >= box.x - 1 and e.y >= box.y - 1 and e.x + e.w <= box.x + box.w + 1
             and e.y + e.h <= box.y + box.h - 40)
    aspect = abs((e.w / e.h) - (width / height)) / (width / height)
    # At fit the picture is as large as the viewer allows: it touches two opposite sides of its room.
    fills = max(e.w / box.w, e.h / (box.h - 44))
    crop = run.crop(shot_path, (e.x, e.y, e.x + e.w, e.y + e.h, "picture"))
    alike = likeness(crop, picture)
    out.update(whole=whole, aspect_off=round(aspect, 3), fills=round(fills, 3), likeness=round(alike, 3),
               named=name in words, sized=f"{width} × {height}" in words)
    out["ok"] = bool(whole and aspect < 0.02 and fills > 0.9 and alike > 0.9 and out["named"] and out["sized"])
    return out


def reveal(run, name):
    """Scrolls the conversation until the picture named `name` shows; whether it does. The window's
    automation leaves out what a scroll view hides entirely, so it is looked for a scroll at a time."""
    h = run.h
    chat = in_chat(run)
    wanted = lambda e: chat(e) and e.w > 200
    present = lambda: [e for e in h.find(name, role="Button", visible=False, where=wanted) if h.visible(e)]
    scrollers = [f for f in h.scrollers() if chat(f) and f.h > 300]
    scroller = max(scrollers, key=lambda f: f.w * f.h) if scrollers else None
    found = present()
    for direction in (1, -1):
        for _ in range(80):
            if found or scroller is None:
                break
            h.call("scroll_element", elementHandle=scroller.handle, deltaX=0, deltaY=direction * scroller.h * 0.6)
            h.settle(0.25)
            found = present()
    return bool(found)


def open_earlier(run, picture, name):
    """After the edit: the earlier message's picture still opens the earlier picture."""
    h = run.h
    chat = in_chat(run)
    if not reveal(run, name):
        run.check("the earlier picture is in the conversation", False, name)
        return False
    element = h.element(name, "Button", 0, where=lambda e: chat(e) and e.w > 200)
    return open_and_close(run, element, "earlier", picture, name)


def session_title(run):
    return (run.stage.data(f"/api/session/{run.session}") or {}).get("title") or ""


def stage_edit(run):
    run.stage_name = "edit"
    r = run.results["stages"].setdefault("edit", {})
    red_picture = run.out / run.results["stages"]["image"]["jobs"][-1]["outputs"][0]["kept"]
    red_sha = run.results["stages"]["image"]["picture"].get("sha256") or sha256(red_picture)
    had = [m for ms in run.comfy.all_models().values() for m in ms if MODEL_MARK["edit"].search(m)]
    if run.args.evaluate and "installed_before" in (run.earlier.get("stages", {}).get("edit") or {}):
        had = run.earlier["stages"]["edit"]["installed_before"]
    r["installed_before"] = had
    run.say(f"Klein 4B files before: {had or 'none'}")
    new, approvals = run.converse(PROMPTS["edit"], "edit", limit=5400)
    r["approvals"] = approvals
    r["calls"] = [short_tool(p.get("name", "")) for p in tool_parts(new)]
    downloads = [(p.get("state") or {}).get("input") for p in tool_parts(new)
                 if short_tool(p.get("name", "")) in DOWNLOAD_TOOLS]
    r["downloads"] = downloads
    if downloads:
        run.check("missing model files were downloaded only after approval in the window", approvals,
                  f"approvals: {[a['kind'] for a in approvals]}; downloads: {downloads}")
    else:
        run.check("missing model files were downloaded only after approval in the window", None,
                  "nothing was downloaded")
    jobs = run.keep("edit", new)
    r["jobs"] = jobs
    done = [j for j in jobs if j["status"] == "success" and j["outputs"]]
    run.check("a ComfyUI job finished with the edited picture", done, jobs)
    if not done:
        return False
    job = done[-1]
    used = [m["file"] for m in job["models"]]
    run.check("the executed workflow uses FLUX.2 Klein 4B distilled", any(MODEL_MARK["edit"].search(f) for f in used),
              used)
    graph = json.loads((run.out / "graphs" / f"edit-{job['prompt_id']}.json").read_text())
    inputs = [n["inputs"].get("image") for n in graph.values() if n.get("class_type") in ("LoadImage", "LoadImageOutput")]
    given = []
    for name in inputs:
        if not isinstance(name, str):
            continue
        clean = re.sub(r"\s*\[(input|output|temp)\]$", "", name)
        base = "output" if name.endswith("[output]") else "input"
        path = run.comfy.dir / "ComfyUI" / base / clean
        if path.exists():
            kept = run.out / "media" / f"edit-input-{path.name}"
            shutil.copy2(path, kept)
            given.append({"name": name, "sha256": sha256(path), "kept": str(kept.relative_to(run.out))})
    r["given"] = given
    run.check("the workflow was given the exact picture from the first stage",
              any(g["sha256"] == red_sha for g in given), {"stage 1": red_sha, "given": given})
    blue_picture = run.out / job["outputs"][0]["kept"]
    red0, blue0 = colour_share(red_picture)
    red1, blue1 = colour_share(blue_picture)
    alike = likeness(red_picture, blue_picture)
    there0, there1 = red_where_blue_came(red_picture, blue_picture)
    r["colour"] = {"before": {"red": red0, "blue": blue0}, "after": {"red": red1, "blue": blue1},
                   "red where blue came": {"before": there0, "after": there1}, "likeness": alike}
    run.say(f"  red {red0:.2%} → {red1:.2%}, blue {blue0:.2%} → {blue1:.2%}, layout likeness {alike:.2f}")
    run.check("the cabin turned blue: red went, blue came (also looked at by eye)",
              blue1 > blue0 and there0 > 0 and there1 < there0 * 0.5, r["colour"])
    run.check("the scene stays recognisable (layout likeness ≥ 0.6)", alike >= 0.6, f"{alike:.2f}")
    side = side_by_side(red_picture, blue_picture, run.out / "shots" / "edit-side-by-side.png")
    r["side_by_side"] = str(side.relative_to(run.out))
    red_name = run.results["stages"]["image"]["picture"]["file"]
    return look_at(run, "edit", job, blue_picture, earlier=(red_picture, red_name))


def side_by_side(a, b, out):
    from PIL import Image
    with Image.open(a) as x, Image.open(b) as y:
        h_ = 512
        x2 = x.convert("RGB").resize((int(x.width * h_ / x.height), h_))
        y2 = y.convert("RGB").resize((int(y.width * h_ / y.height), h_))
        canvas = Image.new("RGB", (x2.width + y2.width + 16, h_), "white")
        canvas.paste(x2, (0, 0))
        canvas.paste(y2, (x2.width + 16, 0))
        canvas.save(out)
    return out


def stage_video(run):
    run.stage_name = "video"
    r = run.results["stages"].setdefault("video", {})
    had = [m for ms in run.comfy.all_models().values() for m in ms if MODEL_MARK["video"].search(m)]
    r["installed_before"] = had
    run.say(f"Wan 2.2 files before: {had or 'none'}")
    new, approvals = run.converse(PROMPTS["video"], "video", limit=7200)
    r["approvals"] = approvals
    r["calls"] = [short_tool(p.get("name", "")) for p in tool_parts(new)]
    downloads = [(p.get("state") or {}).get("input") for p in tool_parts(new)
                 if short_tool(p.get("name", "")) in DOWNLOAD_TOOLS]
    r["downloads"] = downloads
    # What the agent asked: a reply's question, or a question card's words.
    asked = " ".join(a.get("asked") or " ".join(a.get("card") or []) for a in approvals if a["kind"] != "permission card")
    if had and not downloads:
        run.check("the agent named the Wan 2.2 variant and the missing files with sizes before downloading", None,
                  f"nothing was missing: {had}")
        run.check("downloads only after approval in the window", None, "nothing was downloaded")
    else:
        run.check("the agent named the Wan 2.2 variant and the missing files with sizes before downloading",
                  bool(approvals and re.search(r"\bGB\b|\bMB\b", asked) and re.search(r"wan", asked, re.I)),
                  asked[:800] or [a["kind"] for a in approvals])
        run.check("downloads only after approval in the window", approvals and downloads, downloads)
    jobs = run.keep("video", new)
    r["jobs"] = jobs
    done = [j for j in jobs if j["status"] == "success" and any(VIDEO.search(o["file"]) for o in j["outputs"])]
    run.check("a ComfyUI job finished with a video", done, jobs)
    if not done:
        return False
    job = done[-1]
    used = [m["file"] for m in job["models"]]
    r["models_used"] = used
    run.check("the executed workflow uses Wan 2.2", any(MODEL_MARK["video"].search(f) for f in used), used)
    video = run.out / next(o for o in job["outputs"] if VIDEO.search(o["file"]))["kept"]
    info = probe(video)
    r["video"] = info
    run.say(f"  video {video.name}: {info}")
    tolerance = 1.0 / info["fps"] if info["fps"] else 0.1
    run.check("about five seconds long (within one frame)", abs(info["duration"] - 5.0) <= tolerance + 1e-6,
              info)
    run.check("its frames, counted in the file, make five seconds at its frame rate",
              info["fps"] and abs(info["frames"] - 5.0 * info["fps"]) <= 1, info)
    (change, p99), first, last = frame_change(video, run.out / "media")
    r["frame_change"] = {"mean": round(change, 2), "p99": p99}
    # A still picture encoded as five seconds of h264 scores 0.05 and 1 here; a gentle push toward the shore
    # (a calm clip) about 1.8 and 15.
    run.check("the water or the camera moves (first and last frames differ beyond a still clip's noise)",
              change >= 0.5 and p99 >= 6, f"mean {change:.2f}, 99th percentile {p99:.0f}")
    return play_video(run, job, video)


def clock_seconds(label):
    """A player's clock, "0:03 / 0:05", as (3, 5)."""
    m = CLOCK.fullmatch(label or "")
    return (int(m[1]) * 60 + int(m[2]), int(m[3]) * 60 + int(m[4])) if m else None


class Player:
    """One of the window's video players, found by where it is: its Play/Pause button, its clock and its
    picture."""

    def __init__(self, run, where, newest, length):
        self.run, self.where, self.newest, self.length = run, where, newest, length

    def pick(self, found):
        found = sorted(found, key=lambda e: (round(e.y), e.x))
        return (found[-1] if self.newest == "last" else found[0]) if found else None

    def button(self):
        """Its Play/Pause button. Read again for up to two seconds: a read made while the window replaces part of
        its tree finds nothing there (each such miss is counted in the results)."""
        h = self.run.h
        for attempt in range(10):
            found = self.pick([e for label in ("Play", "Pause") for e in h.find(label, role="Button",
                                                                               where=self.where)])
            if found:
                if attempt:
                    misses = self.run.results.setdefault("player_button_misses", [])
                    misses.append({"stage": self.run.stage_name, "tries": attempt + 1, "at": time.time()})
                return found
            time.sleep(0.2)
        return None

    def position(self):
        """Where it is, in seconds, from its Position slider (a percentage of `length`), and when that was read."""
        slider = self.pick(self.run.h.find("Position", role="Slider", where=self.where))
        at = time.monotonic()
        m = re.fullmatch(r"([\d.]+)%", (slider.value if slider else "") or "")
        return (float(m[1]) / 100 * self.length, at) if m else (None, at)

    def clock(self):
        b = self.button()
        if not b:
            return None
        found = self.run.h.find(None, role="Text", where=lambda e: self.where(e) and abs(e.y - b.y) < 14
                                and CLOCK.fullmatch(e.label or ""))
        return found[0].label if found else None

    def screen(self):
        """The player's picture, with its controls: (x0, y0, x1, y1)."""
        b = self.button()
        if not b:
            return None
        found = self.run.h.find(None, role="Image", where=lambda e: self.where(e) and e.w > 150 and e.y < b.y
                                and b.y - (e.y + e.h) < 60)
        if not found:
            return None
        e = found[-1]
        return (e.x, e.y, e.x + e.w, e.y + e.h)

    def press(self):
        self.run.h.call("click_element", elementHandle=self.button().handle, button="Left", action="SingleClick")


def exercise(run, name, me, other):
    """Plays, pauses and resumes `me`; what its control, clock and picture did, and what `other` showed."""
    h = run.h
    if me.button().label == "Pause":
        me.press()
        h.until(f"the {name} player stopped", lambda: me.button() and me.button().label == "Play")
    steps = {}
    for step in ("play", "pause", "resume"):
        before = me.clock()
        start, _ = me.position()
        me.press()
        pressed = time.monotonic()
        readings, positions, theirs = [], [], []
        for _ in range(4):
            time.sleep(0.4)
            at, when = me.position()
            positions.append((round(at, 2) if at is not None else None, round(when - pressed, 2)))
            readings.append(me.clock())
            b = other.button()
            theirs.append((b.label if b else None, other.clock()))
        a = run.shot(f"video-{name}-{step}-1")
        h.settle(1.2)
        b = run.shot(f"video-{name}-{step}-2")
        box = me.screen()
        if box:
            run.crop(a, (box[0] - 8, box[1] - 8, box[2] + 8, me.button().y + me.button().h + 8, "player"))
        steps[step] = {"before": before, "start": start, "positions": positions, "readings": readings,
                       "label": me.button().label,
                       "picture_change": round(screen_change(a, b, box), 2) if box else None, "other": theirs,
                       "shots": [str(a.relative_to(run.out)), str(b.relative_to(run.out))]}
    # Left stopped, as it was found.
    if me.button().label == "Pause":
        me.press()
        h.settle(0.6)
    return steps


def moved(readings):
    return len({r for r in readings if r}) > 1


def play_video(run, job, video):
    """The video in the conversation and in the panel: each played, paused and resumed with its own controls,
    and whether the other one follows."""
    h = run.h
    r = run.results["stages"]["video"]
    run.panel()
    edge, right = run.panel_edge(), run.panel_right()
    chat = in_chat(run)
    side = lambda e: edge <= e.x < right
    length = r["video"]["duration"]
    players = {"conversation": Player(run, chat, "last", length), "panel": Player(run, side, "first", length)}
    if not players["conversation"].button():
        h.seek(lambda: players["conversation"].button())
    stage_shots(run, "video", job)
    run.check("the video is shown in the conversation", players["conversation"].button(),
              players["conversation"].clock())
    panel_lists_job(run, "video", job)
    run.check("the panel shows the video with its controls", players["panel"].button(), players["panel"].clock())
    if not (players["conversation"].button() and players["panel"].button()):
        return False
    ok = True
    playback = {}
    for name, other_name in (("conversation", "panel"), ("panel", "conversation")):
        me, other = players[name], players[other_name]
        steps = exercise(run, name, me, other)
        r.setdefault("controls", {})[name] = steps
        play, pause, resume = steps["play"], steps["pause"], steps["resume"]
        paused = {x for x in pause["readings"] if x}
        still = {p for p, _ in pause["positions"]}
        # It carries on from where it stopped: each reading is where it paused plus the time since Play
        # was pressed (a plugin's video loops, so it wraps round at its length). Starting again from the
        # beginning would be off by where it paused.
        held = resume["start"]
        off = [min(abs((held + t - p) % length), length - abs((held + t - p) % length))
               for p, t in resume["positions"] if p is not None and held is not None]
        carried = bool(off) and max(off) <= 0.75
        resume["off_by"] = [round(x, 2) for x in off]
        checks = [
            (f"Play in the {name} plays it: Pause shows, the clock runs, the picture moves",
             play["label"] == "Pause" and moved(play["readings"]) and (play["picture_change"] or 0) > 0.5, play),
            (f"Pause in the {name} stops it: Play shows, the clock and the picture stand still",
             pause["label"] == "Play" and len(paused) == 1 and len(still) == 1
             and (pause["picture_change"] or 0) < 0.3, pause),
            (f"Play again in the {name} resumes where it stopped",
             resume["label"] == "Pause" and moved(resume["readings"]) and carried
             and (resume["picture_change"] or 0) > 0.5, resume),
        ]
        for check, passed, seen in checks:
            ok = run.check(check, passed, {k: v for k, v in seen.items() if k != "shots"}) and ok
        # The other player's control says what that player does, whether or not it follows this one.
        follows = all(label == "Pause" for label, _ in play["other"])
        stays = all(label == "Play" for label, _ in play["other"])
        their_clock = [c for _, c in play["other"]]
        honest = (follows and moved(their_clock)) or (stays and not moved(their_clock))
        playback[name] = "shared" if follows else "independent" if stays else "unclear"
        ok = run.check(f"while the {name} plays, the {other_name}'s control matches what its player does",
                       honest, play["other"]) and ok
    r["playback"] = playback
    run.say(f"  playback from the conversation and the panel: {playback}")
    return ok


def screen_change(a, b, box=None):
    """How much two screenshots differ, on average, in `box` (x0, y0, x1, y1) or overall."""
    from PIL import Image
    import numpy as np
    with Image.open(a) as x, Image.open(b) as y:
        if box:
            x, y = x.crop(tuple(round(v) for v in box)), y.crop(tuple(round(v) for v in box))
        p = np.asarray(x.convert("L")).astype(float)
        q = np.asarray(y.convert("L")).astype(float)
    return float(abs(p - q).mean())


def stage_card(run):
    """A small download, in a conversation of its own, asks on a permission card: the file, the folder, the size
    and the source, apart from the rule; Allow once lets it run. The file is removed afterwards."""
    run.stage_name = "card"
    r = run.results["stages"].setdefault("card", {})
    target = run.comfy.dir / "ComfyUI" / FIXTURE["folder"] / FIXTURE["file"]
    if target.exists():
        target.unlink()
    main = run.session
    run.session = None
    try:
        new, approvals = run.converse(PROMPTS["card"], "card", limit=900)
        r["session"] = run.session
    finally:
        card_session, run.session = run.session, main
    r["approvals"] = approvals
    cards = [a for a in approvals if a["kind"] == "permission card"]
    run.check("the download asked on a permission card in the window", cards, [a["kind"] for a in approvals])
    if not cards:
        return False
    words = cards[0]["card"]
    r["card"] = words
    text = " | ".join(words)
    expected = {
        "title": "Allow Build to download a model into ComfyUI?",
        "file": FIXTURE["file"],
        "folder": f"ComfyUI {FIXTURE['folder']}",
        "size": FIXTURE["size"],
        "from": FIXTURE["from"],
    }
    details = ((cards[0].get("metadata") or {}).get("described") or {}).get("details") or []
    full = {d.get("key"): d.get("full") for d in details}
    r["full"] = full
    run.check("the card's Into and From are short, and the whole of each is there to copy",
              full.get("Into") == str(run.comfy.dir / "ComfyUI" / FIXTURE["folder"])
              and (full.get("From") or "").startswith("https://huggingface.co/hf-internal-testing/tiny-random-gpt2/")
              and {"Copy the whole Into", "Copy the whole From"} <= set(words), {"full": full, "words": words})
    run.check("the card says what Allow once would do: download a model into ComfyUI", expected["title"] in words,
              words[:6])
    run.check("the card names the file, the folder it goes into, its size and where it comes from",
              all(any(want in w for w in words) for want in
                  (expected["file"], expected["folder"], expected["size"], expected["from"]))
              and all(label in words for label in ("File", "Into", "Size", "From")), text[:900])
    rule = words[words.index("Rule") + 1] if "Rule" in words[:-1] else ""
    r["rule"] = rule
    run.check("the rule that asks shows in plain words, apart from what it would do",
              "says to ask" in rule and not any(w.startswith("Asks because") for w in words), text[:900])
    run.check("the card says Allow once lets only this call run",
              any("Allow once lets only this call run" in w for w in words), text[:900])
    run.check("no bare * stands for what's asked", "*" not in words, text[:900])
    for _ in range(60):
        if target.exists():
            break
        time.sleep(2)
    r["downloaded"] = target.exists() and target.stat().st_size
    run.check("Allow once let the download run: the fixture is in ComfyUI", r["downloaded"] == 453864,
              f"{target}: {r['downloaded']}")
    if target.exists():
        target.unlink()
    r["removed"] = not target.exists()
    run.say(f"  fixture {'removed' if r['removed'] else 'NOT removed'}: {target}")
    if card_session:
        run.stage.call("DELETE", f"/api/session/{card_session}")
    return r["removed"]


STAGES = {"image": stage_image, "edit": stage_edit, "video": stage_video, "card": stage_card}


def report(run):
    r = run.results
    r["finished"] = datetime.datetime.now().isoformat(timespec="seconds")
    r["models_after"] = run.comfy.all_models()
    (run.out / "comfyui.log").write_text(run.comfy_log())
    run.save()
    lines = [f"# ComfyUI plugin, end to end: {r['started']}", "",
             f"Model {r['model']}, session `{r.get('session')}`, project `{r.get('project')}`.",
             f"ComfyUI {r.get('comfyui', {}).get('version')} at {r.get('comfyui', {}).get('url')} "
             f"on {', '.join(r.get('comfyui', {}).get('devices') or [])}.", ""]
    for name, s in r["stages"].items():
        lines.append(f"## {name}")
        for job in s.get("jobs", []):
            lines.append(f"- job `{job['prompt_id']}`: {job['status']}; models "
                         f"{', '.join(sorted({m['file'] for m in job['models']}))}; outputs "
                         f"{', '.join(o['kept'] for o in job['outputs'])}")
        if s.get("downloads"):
            lines.append(f"- downloads: {json.dumps(s['downloads'])[:600]}")
        if s.get("approvals"):
            lines.append(f"- approvals given in the window: {', '.join(a['kind'] for a in s['approvals'])}")
        if s.get("video"):
            lines.append(f"- video: {json.dumps(s['video'])}")
        for c in run.checks:
            if c["stage"] == name:
                word = {True: "pass", False: "FAIL", None: "skipped"}[c["ok"]]
                lines.append(f"- **{word}** {c['check']}" + (f" ({c['seen'][:200]})" if c["ok"] is not True and c["seen"]
                                                             else ""))
        lines.append("")
    skipped = [c for c in run.checks if c["ok"] is None]
    r["skipped_checks"] = [{"stage": c["stage"], "check": c["check"], "why": c["seen"]} for c in skipped]
    run.save()
    if skipped:
        lines += ["## Skipped checks", "",
                  "Checks that couldn't happen in this run (the models were already installed, so nothing was "
                  "asked or downloaded). The card stage shows the approval card on a fixture instead; earlier "
                  "runs' approval shots are in shots/earlier-*.", "",
                  *[f"- {c['stage']}: {c['check']} ({c['seen'][:200]})" for c in skipped], ""]
    earlier = sorted(p.name for p in (run.out / "shots").glob("earlier-*"))
    if earlier:
        lines += ["## Earlier approval shots", "", *[f"- shots/{n}" for n in earlier], ""]
    jobs = [(name, pid, shots) for name, st in r["stages"].items() for pid, shots in (st.get("done_shots") or {}).items()]
    if jobs:
        lines += ["## Shots as each job was done", "",
                  *[f"- {name}: job `{pid}`: {s['window']}, {s['transcript']}, {s['sidebar']}" for name, pid, s in jobs],
                  ""]
    if r["bugs"]:
        lines += ["## Bugs fixed", *[f"- {b}" for b in r["bugs"]], ""]
    lines += ["## Evidence", "", "- shots/: full windows and crops", "- media/: ComfyUI's outputs and the edit's input",
              "- graphs/: the executed workflows (ComfyUI's history)", "- comfyui.log: ComfyUI's log during the run", ""]
    (run.out / "results.md").write_text("\n".join(lines))
    passed = [c for c in run.checks if c["ok"] is True]
    failed = [c for c in run.checks if c["ok"] is False]
    print(f"\n{len(passed)} passed, {len(failed)} failed, {sum(c['ok'] is None for c in run.checks)} skipped; "
          f"{run.out / 'results.md'}", flush=True)
    return not failed


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", choices=["run", "up", "down"])
    ap.add_argument("--stages", default="image,edit,video,card")
    ap.add_argument("--earlier-shots", help="an earlier run's folder: its approval shots are copied in as earlier-*")
    ap.add_argument("--session", help="carry on in this session (its earlier stages' results are read from --resume)")
    ap.add_argument("--resume", help="an earlier run's folder, to carry on from its last passed stage")
    ap.add_argument("--dir", default=str(PLAN), help="the scratch folder with the plan's sign-in")
    ap.add_argument("--comfyui-dir", default=str(COMFY_DIR))
    ap.add_argument("--port", type=int, default=PORT)
    ap.add_argument("--plugin", default=str(PLUGIN))
    ap.add_argument("--evaluate", action="store_true",
                    help="with --session: check the stages the conversation already went through from what it holds, "
                         "and run the rest")
    ap.add_argument("--fresh-plugin", action="store_true", help="remove the plugin from the server and add it again")
    ap.add_argument("--out")
    ap.add_argument("--comfyui", action="store_true", help="with down: stop the ComfyUI this script started")
    a = ap.parse_args()
    if a.what == "down":
        stage = Stage(a.dir)
        stage.down()
        if a.comfyui:
            Comfy(a.comfyui_dir, a.port).down()
        return 0
    run = Run(a)
    if a.what == "up":
        run.setup()
        print(json.dumps(run.stage.info, indent=2))
        return 0
    ok = True
    try:
        run.setup()
        if a.earlier_shots:
            kinds = re.compile(r"download|asks-before|question|approval|permission")
            for f in sorted((Path(a.earlier_shots) / "shots").glob("*.png")):
                if kinds.search(f.name):
                    kept = f.name if f.name.startswith("earlier-") else f"earlier-{f.name}"
                    shutil.copy2(f, run.out / "shots" / kept)
            run.results["earlier_shots_from"] = a.earlier_shots
        if a.resume:
            earlier = json.loads((Path(a.resume) / "results.json").read_text())
            run.earlier = earlier
            run.results["stages"] = earlier["stages"]
            run.results["resumed_from"] = a.resume
            for name in run.results["stages"]:
                for kind in ("media", "graphs", "shots"):
                    pattern = f"*[0-9][0-9]-{name}-*" if kind == "shots" else f"{name}-*"
                    for f in (Path(a.resume) / kind).glob(pattern):
                        kept = f"earlier-{f.name}" if kind == "shots" and not f.name.startswith("earlier-") else f.name
                        shutil.copy2(f, run.out / kind / kept)
        if a.session:
            run.session = a.session
            run.results["session"] = a.session
            run.project = Path(run.stage.data(f"/api/session/{a.session}")["location"]["directory"])
            run.results["project"] = str(run.project)
            run.work.projects = {run.project.name: run.project}
            if getattr(run, "placeholder", None):
                run.stage.call("DELETE", f"/api/session/{run.placeholder}")
                run.placeholder = None
            run.work.open(SHOW.Sess(run.work, a.session, run.project))
        for name in a.stages.split(","):
            print(f"\n== {name}", flush=True)
            started = time.monotonic()
            try:
                passed = STAGES[name](run)
            except Exception as why:
                run.check("ran to its end", False, f"{type(why).__name__}: {why}")
                traceback.print_exc()
                try:
                    run.shot("failed")
                except Exception:
                    pass
                passed = False
            run.results["stages"].setdefault(name, {})["seconds"] = round(time.monotonic() - started)
            failed = [c for c in run.checks if c["stage"] == name and c["ok"] is False]
            if failed or not passed:
                run.say(f"the {name} stage didn't pass; the stages after it are left")
                ok = False
                break
    finally:
        if run.answerer:
            run.answerer.stopping.set()
        if run.h:
            ok = report(run) and ok
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
