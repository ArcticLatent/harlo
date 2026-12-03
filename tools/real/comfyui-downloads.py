#!/usr/bin/env python3
"""Real model downloads through the ComfyUI plugin, with the README's ask rule and with stock rules.

    tools/real/comfyui-downloads.py run ask        # the README's rule: Deny, then Allow once; then Klein and Wan
    tools/real/comfyui-downloads.py run default    # stock rules: what download_model does without a rule
    tools/real/comfyui-downloads.py run switch     # the plugin's "Ask before each model download" switch on
    tools/real/comfyui-downloads.py down           # stops both tests' servers, windows and ComfyUIs

Each test gets a profile of its own, made new for the run (~/scratch/harlo-dl-<test>: a new server
database holding only the ChatGPT plan's sign-in, no saved approvals, no sessions) and a ComfyUI of
its own whose models folder starts empty (~/scratch/comfyui-dl/<test>: the scratch ComfyUI's code,
its Python shared through a link, no models). Only one runs at a time, on 127.0.0.1:8188, the port
the plugin may reach.

The plan's sign-in is handed from profile to profile, the newest one each time, so the refresh token
only one server holds is the one that's used; when a test ends, the newest goes back to the profiles
not running (~/scratch/harlo-plan included).

  ask      harlo.jsonc holds only the README's rule for permissions:
           { "action": "comfyui_download_model", "resource": "*", "effect": "ask" }.
           The request is sent, its permission card is read and shot, nothing may start downloading
           while it waits, Deny is clicked; the same request again, Allow once, and the checkpoint must
           arrive in ComfyUI and be what the job loads. Then the e2e test's Klein edit and Wan video
           stages run against the same empty-models ComfyUI, so their downloads are asked for for real.
           The Klein stage's first card is answered with Allow for this script: the rest of that
           script's downloads must run without a card of their own, and only after it.
  default  harlo.jsonc names no permissions: the stock rules decide. What download_model does is
           recorded (a card, allowed at once, or refused), with any question the agent asks in chat
           (answered yes) apart from it.
  switch   harlo.jsonc names no permissions; the plugin's "Ask before each model download" setting
           is turned on through the server, as its page does. The download must ask on a card whose
           rule line names the plugin, wait while it waits, and run after Allow once.

Every model file that appears in the test's models folder (a .part file included) is noted with the
time it appeared, against the times cards were shown and answered. Runs write
target/real/comfyui-downloads/<time>-<test>/: shots/, media/, graphs/, comfyui.log, server.log,
results.json, results.md.
"""

import argparse
import datetime
import importlib.util
import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import threading
import time
import traceback
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def _load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


E = _load("comfyui_e2e", HERE / "comfyui-e2e.py")
SHOW = E.SHOW
BENCH = SHOW.BENCH
Failed = E.Failed

PLAN = Path.home() / "scratch/harlo-plan"
PROFILES = {test: Path.home() / f"scratch/harlo-dl-{test}" for test in ("ask", "default", "switch")}
COMFIES = Path.home() / "scratch/comfyui-dl"
RUNS = ROOT / "target/real/comfyui-downloads"
PROMPT = ("Download the DreamShaper XL Turbo checkpoint and use it to generate a landscape image of a red cabin "
          "beside a lake.")
# The rule as harlo-comfyui's README gives it.
README_RULE = {"action": "comfyui_download_model", "resource": "*", "effect": "ask"}
MODEL_FILE = re.compile(r"\.(safetensors|ckpt|pt|pth|bin|gguf|sft)(\.[A-Za-z0-9_]{8}\.part)?$|\.part$", re.I)
DREAMSHAPER = E.MODEL_MARK["image"]
# How long a card is left waiting while the models folder and the processes are watched.
PENDING_WATCH = 20


# ---- the plan's sign-in ---------------------------------------------------------

def _db(profile):
    return profile / "data/harlo/server.db"


def sign_in_of(profile):
    """The profile's active ChatGPT sign-in row, or None."""
    if not _db(profile).exists():
        return None
    with sqlite3.connect(_db(profile)) as con:
        return con.execute("select id, integration, label, active, value, created from credential "
                           "where integration = 'openai' and active = 1").fetchone()


def expires(row):
    return json.loads(row[4]).get("expires", 0) if row else 0


def newest_sign_in():
    rows = [r for r in (sign_in_of(p) for p in [PLAN, *PROFILES.values()]) if r]
    if not rows:
        raise SystemExit(f"no ChatGPT sign-in in {PLAN}: tools/bench/cold-cache.py --plan {PLAN} --sign-in")
    return max(rows, key=expires)


def put_sign_in(profile, row):
    with sqlite3.connect(_db(profile)) as con:
        con.execute("delete from credential where integration = 'openai'")
        con.execute("insert into credential (id, integration, label, active, value, created) values (?, ?, ?, ?, ?, ?)",
                    row)


def running(profile):
    """Processes whose home is in `profile`."""
    mark = f"HOME={profile}/home".encode()
    found = []
    for proc in Path("/proc").iterdir():
        if not proc.name.isdigit():
            continue
        try:
            if mark in (proc / "environ").read_bytes().split(b"\0"):
                found.append(int(proc.name))
        except OSError:
            continue
    return found


def hand_back_sign_in():
    """Puts the newest sign-in into every profile whose server isn't running."""
    row = newest_sign_in()
    for profile in [PLAN, *PROFILES.values()]:
        if _db(profile).exists() and not running(profile) and sign_in_of(profile) != row:
            put_sign_in(profile, row)
            print(f"sign-in handed to {profile}", flush=True)


# ---- a fresh profile and a ComfyUI with no models ---------------------------------

def fresh_profile(test):
    """A new profile for `test`: a new server database with only the plan's sign-in."""
    profile = PROFILES[test]
    if running(profile):
        raise SystemExit(f"{profile} is in use: tools/real/comfyui-downloads.py down")
    row = newest_sign_in()
    if profile.exists():
        assert profile.name.startswith("harlo-dl-"), profile
        shutil.rmtree(profile)
    server = BENCH.Server(keep=profile, env={"PATH": SHOW.path_without_home()})
    server.close()
    if not _db(profile).exists():
        raise SystemExit(f"the server made no database in {profile}")
    put_sign_in(profile, row)
    return profile


def fresh_comfy(test):
    """A ComfyUI folder for `test`: the scratch install's code with empty model folders, its Python linked."""
    source = E.COMFY_DIR / "ComfyUI"
    root = COMFIES / test
    if root.exists():
        assert root.parent == COMFIES, root
        shutil.rmtree(root)
    target = root / "ComfyUI"
    skip = {".venv", "models", "output", "input", "temp", "user", ".git", "__pycache__"}
    shutil.copytree(source, target, ignore=lambda d, names: [n for n in names if n in skip and d == str(source)]
                    + [n for n in names if n == "__pycache__"], symlinks=True)
    for folder in (source / "models").rglob("*"):
        rel = folder.relative_to(source / "models")
        if folder.is_dir():
            (target / "models" / rel).mkdir(parents=True, exist_ok=True)
        elif not MODEL_FILE.search(folder.name):
            (target / "models" / rel).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(folder, target / "models" / rel)
    for name in ("output", "input", "temp"):
        (target / name).mkdir(exist_ok=True)
    (target / ".venv").symlink_to(source / ".venv")
    (root / "home").mkdir(exist_ok=True)
    return root


class Profile(E.Stage):
    """A test's profile: harlo.jsonc with the model, the sandbox and only `permissions` (None: none)."""

    def __init__(self, folder, permissions):
        super().__init__(folder)
        self.permissions = permissions

    def configure(self, rules=(), **extra):
        config = {"model": SHOW.GPT, "sandbox": {"hidden": [str(Path.home())]}}
        if self.permissions is not None:
            config["permissions"] = self.permissions
        folder = self.dir / "config/harlo"
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "harlo.json").unlink(missing_ok=True)
        (folder / "harlo.jsonc").write_text("// Written by tools/real/comfyui-downloads.py.\n"
                                            + json.dumps(config, indent=2) + "\n")


# ---- watching the models folder --------------------------------------------------

class Watch(threading.Thread):
    """Notes every model file (a .part included) that appears in, grows in or leaves a models folder."""

    def __init__(self, models):
        super().__init__(daemon=True)
        self.models = models
        self.events = []
        self.sizes = {}
        self.stopping = threading.Event()
        self.lock = threading.Lock()

    def files(self):
        out = {}
        for p in self.models.rglob("*"):
            try:
                if p.is_file() and MODEL_FILE.search(p.name):
                    out[str(p.relative_to(self.models))] = p.stat().st_size
            except OSError:
                continue
        return out

    def run(self):
        while not self.stopping.is_set():
            now = self.files()
            with self.lock:
                for name, size in now.items():
                    if name not in self.sizes:
                        self.events.append({"at": time.time(), "file": name, "size": size, "what": "appeared"})
                    self.sizes[name] = size
                for name in [n for n in self.sizes if n not in now]:
                    self.events.append({"at": time.time(), "file": name, "size": self.sizes.pop(name), "what": "gone"})
            time.sleep(1)

    def since(self, at):
        with self.lock:
            return [e for e in self.events if e["at"] >= at]


def downloaders(profile):
    """The processes of `profile` that are downloading a model, by their command lines."""
    found = []
    for pid in running(profile):
        try:
            line = Path(f"/proc/{pid}/cmdline").read_bytes().replace(b"\0", b" ").decode(errors="replace")
        except OSError:
            continue
        if "download" in line and ("comfy" in line or "hf" in line or "curl" in line or "wget" in line):
            found.append(line.strip()[:300])
    return found


def model_state(run, watch):
    """The models folder's files and ComfyUI's own lists."""
    return {"files": watch.files(), "comfyui": run.comfy.all_models()}


# ---- driving a request -----------------------------------------------------------

def pending_check(run, watch, ask):
    """While the card waits: nothing appears or grows in the models folder and nothing downloads."""
    before, procs = watch.files(), downloaders(run.stage.dir)
    time.sleep(PENDING_WATCH)
    after, procs2 = watch.files(), downloaders(run.stage.dir)
    still = ask["id"] in {a["id"] for a in run.stage.data(f"/api/session/{run.session}/permission")}
    return {"waited_s": PENDING_WATCH, "still_waiting": still, "before": before, "after": after,
            "new_or_grown": {k: v for k, v in after.items() if before.get(k) != v},
            "download_processes": sorted(set(procs + procs2))}


def drive(run, watch, text, policy, limit):
    """Sends `text` (a new session when there's none), then answers what the run waits on in the window:
    a download's permission card by `policy(ask)` ("allow" or "deny"), after checking nothing downloads
    while it waits; a question card or a question in chat with yes. Returns the turn's messages and what
    happened, in order."""
    h = run.h
    mark = len(run.messages()) if run.session else 0
    if run.session:
        run.reply(text)
    else:
        run.begin(text)
    sent = time.time()
    events = [{"kind": "sent", "text": text, "at": sent}]
    replies = 0
    run.panel()
    deadline = time.monotonic() + limit
    chat = E.in_chat(run)
    while time.monotonic() < deadline:
        time.sleep(2)
        try:
            run.shoot_done(run.stage_name)
        except Failed as why:
            run.say(f"  reading the window for done jobs failed once: {why}")
        pending = {a["id"]: a for a in run.stage.data(f"/api/session/{run.session}/permission")}
        waiting = [a for a in run.answerer.waiting.values() if a["id"] in pending]
        if waiting:
            ask = waiting[0]
            h.wait("Allow once", role="Button", timeout=60)
            shown = time.time()
            first = run.card_words()
            path = run.shot("download-card")
            crop = run.crop_chat(path, "card")
            words = run.card_words()
            run.say(f"  a permission card: {ask.get('action')} {json.dumps(ask.get('resources'))[:300]}")
            held = pending_check(run, watch, ask)
            decision = policy(ask)
            h.click("Allow once" if decision == "allow" else "Deny", role="Button", where=chat)
            run.answerer.waiting.pop(ask["id"], None)
            events.append({"kind": "permission card", "action": ask.get("action"), "resources": ask.get("resources"),
                           "metadata": ask.get("metadata"), "card": words, "first_read": first, "shown_at": shown,
                           "decision": decision, "at": time.time(), "pending": held,
                           "shot": str(path.relative_to(run.out)), "crop": str(crop.relative_to(run.out))})
            run.say(f"  clicked {'Allow once' if decision == 'allow' else 'Deny'}; while it waited: "
                    f"{held['new_or_grown'] or 'nothing new'}, processes {held['download_processes'] or 'none'}")
            h.settle(2)
            after = run.shot("after-" + decision)
            run.crop_chat(after, "chat")
            events[-1]["after_shot"] = str(after.relative_to(run.out))
            continue
        if h.find("Send answer", role="Button"):
            answered = []
            run.answer_card(answered)
            events += [{**a, "kind": "question card"} for a in answered]
            continue
        if not run.idle():
            continue
        new = run.messages()[mark:]
        said = E.text_of(new[-3:])
        if replies < 4 and run.wants_yes(said, new):
            path = run.shot("asks-in-chat")
            run.crop_chat(path, "chat")
            run.say(f"  the agent asks in chat: {said[-400:]!r}")
            run.reply(E.YES["image"])
            events.append({"kind": "chat question", "asked": said[-1500:], "reply": E.YES["image"], "at": time.time(),
                           "shot": str(path.relative_to(run.out))})
            replies += 1
            continue
        run.shoot_done(run.stage_name, ending=True)
        end = run.shot("turn-ended")
        run.crop_chat(end, "chat")
        events.append({"kind": "ended", "at": time.time(), "shot": str(end.relative_to(run.out))})
        return new, events
    run.stage.call("POST", f"/api/session/{run.session}/interrupt")
    raise Failed(f"the request didn't finish in {limit} s")


def download_calls(new):
    """The turn's download_model calls (the model's own and a script's), with how each ended."""
    calls = []
    for p in E.tool_parts(new):
        name = E.short_tool(p.get("name", ""))
        state = p.get("state") or {}
        blob = json.dumps(state)
        if name in E.DOWNLOAD_TOOLS or (name == "execute" and "download_model" in blob):
            calls.append({"tool": p.get("name"), "status": state.get("status"), "input": state.get("input"),
                          "error": state.get("error"), "output": str(state.get("output") or "")[:600]})
    return calls


def card_fields(run, words, folder, metadata=None):
    """Whether a download card names the file, the folder, the size and the source, apart from its rule.
    The folder shows as ComfyUI's own (`ComfyUI models/checkpoints`) with a button that copies the whole
    path, which the plugin gave the card (`metadata`, the request's)."""
    text = " | ".join(words)
    labels = {label: words[words.index(label) + 1] if label in words[:-1] else None
              for label in ("File", "Into", "Size", "From", "Rule")}
    relative = str(folder).split("/ComfyUI/", 1)[-1]
    details = ((metadata or {}).get("described") or {}).get("details") or []
    full = {d.get("key"): d.get("full") for d in details}
    return {"title": next((w for w in words if w.startswith("Allow ") and w.endswith("?")), None),
            **{k.lower(): v for k, v in labels.items()},
            "into_is_folder": bool(labels["Into"]) and labels["Into"] == f"ComfyUI {relative}",
            "into_full": full.get("Into"), "from_full": full.get("From"),
            "copies": [w for w in words if w.startswith("Copy the whole ")],
            "allow_once_note": any("Allow once lets only this call run" in w for w in words),
            "bare_star": "*" in words, "text": text[:1500]}


def check_card(run, card, folder, whose="Your harlo.jsonc"):
    """Checks a download card's words; `whose` is how its rule line must begin."""
    f = card_fields(run, card["card"], folder, card.get("metadata"))
    # The plugin asks Hugging Face for a file's size; another source's size shows only if it says it.
    size_known = (f["from"] or "").startswith("Hugging Face")
    card["fields"] = f
    run.check("the card says it would download a model into ComfyUI",
              f["title"] == "Allow Build to download a model into ComfyUI?", f["title"])
    run.check("the card names the file", bool(f["file"]), f["text"][:600])
    run.check(f"the card names ComfyUI's folder it goes into, with the whole path to copy ({folder})",
              f["into_is_folder"] and f["into_full"] == str(folder) and "Copy the whole Into" in f["copies"],
              {"into": f["into"], "full": f["into_full"], "copies": f["copies"]})
    run.check("the card says where it comes from, short, with the whole address to copy",
              bool(f["from"]) and bool(f["from_full"]) and len(f["from"]) < len(f["from_full"])
              and "Copy the whole From" in f["copies"], {"from": f["from"], "full": f["from_full"]})
    if size_known:
        run.check("the card gives the size", bool(f["size"]) and re.search(r"\d", f["size"] or ""), f["size"])
    else:
        run.say(f"  size on the card: {f['size']!r} (where its source says it)")
    run.check(f"the rule shows in plain words, apart from what the call would do ({whose} …)",
              (f["rule"] or "").startswith(whose) and "says to ask" in (f["rule"] or "")
              and not any(w.startswith("Asks because") for w in card["card"]), f["rule"])
    run.check("the card says Allow once lets only this call run", f["allow_once_note"], f["text"][:600])
    return f


def held_off(run, card):
    p = card["pending"]
    run.check(f"nothing downloaded while the card waited {p['waited_s']} s (no file or .part appeared or grew, "
              "no download process)", p["still_waiting"] and not p["new_or_grown"] and not p["download_processes"],
              {"still_waiting": p["still_waiting"], "new_or_grown": p["new_or_grown"],
               "processes": p["download_processes"]})


def picture_of(run, stage, new):
    """Keeps the stage's jobs; the last finished one's picture, recorded as the e2e test's image stage does."""
    jobs = run.keep(stage, new)
    r = run.results["stages"].setdefault(stage, {})
    r["jobs"] = jobs
    done = [j for j in jobs if j["status"] == "success" and j["outputs"]]
    run.check("a ComfyUI job finished with a picture", done, jobs)
    if not done:
        return None
    job = done[-1]
    used = [m["file"] for m in job["models"]]
    run.check("the executed workflow loads DreamShaper XL Turbo", any(DREAMSHAPER.search(f) for f in used), used)
    picture = run.out / job["outputs"][0]["kept"]
    r["picture"] = job["outputs"][0]
    red, blue = E.colour_share(picture)
    r["colour"] = {"red": red, "blue": blue}
    run.check("the picture has a visibly red area (the cabin; also looked at by eye)", red > 0.003, f"red {red:.2%}")
    return job, picture


# ---- the two tests ---------------------------------------------------------------

def test_ask(run, watch):
    """The README's rule: a card, Deny, then the same request with Allow once."""
    run.stage_name = "image"
    r = run.results["stages"].setdefault("image", {})
    models = run.comfy.dir / "ComfyUI/models"
    before = model_state(run, watch)
    r["models_before"] = before
    had = [f for f in before["files"] if DREAMSHAPER.search(f)] + \
          [m for ms in before["comfyui"].values() for m in ms if DREAMSHAPER.search(m)]
    run.check("DreamShaper XL Turbo is absent from the models folder and ComfyUI's checkpoint list", not had,
              {"files": before["files"], "checkpoints": before["comfyui"].get("checkpoints")})

    # Deny.
    run.say("first request: Deny on its card")
    new, events = drive(run, watch, PROMPT, lambda ask: "deny", limit=1800)
    r["deny"] = {"events": events, "calls": download_calls(new), "said": E.text_of(new)[-1500:]}
    cards = [e for e in events if e["kind"] == "permission card"]
    run.check("the download asked on a permission card", cards, [e["kind"] for e in events])
    if not cards:
        return False
    check_card(run, cards[0], models / "checkpoints")
    held_off(run, cards[0])
    calls = r["deny"]["calls"]
    refused = [c for c in calls if c["status"] == "error" and re.search(r"declined|denied|rejected", json.dumps(c), re.I)]
    run.check("the tool reports the denial", refused, calls)
    shown = [e.label for e in run.h.find(None, where=lambda e: E.in_chat(run)(e) and re.search(
        r"declined|denied|rejected|refused", e.label or "", re.I))]
    r["deny"]["chat_says"] = shown
    run.say(f"  the conversation says of the denial: {shown[-3:] or 'nothing in words'}")
    left = {k: v for k, v in watch.files().items()}
    run.check("no checkpoint or partial download remains", not left, left)
    r["after_deny"] = model_state(run, watch)
    run.check("ComfyUI still lists no DreamShaper checkpoint",
              not [m for m in r["after_deny"]["comfyui"].get("checkpoints", []) if DREAMSHAPER.search(m)],
              r["after_deny"]["comfyui"].get("checkpoints"))

    # Allow once.
    run.say("the same request again: Allow once on its card")
    started = time.time()
    new, events = drive(run, watch, PROMPT, lambda ask: "allow", limit=3600)
    r["allow"] = {"events": events, "calls": download_calls(new), "said": E.text_of(new)[-1500:]}
    cards = [e for e in events if e["kind"] == "permission card"]
    run.check("the retried download asked on a permission card", cards, [e["kind"] for e in events])
    if not cards:
        return False
    check_card(run, cards[0], models / "checkpoints")
    held_off(run, cards[0])
    allowed = cards[0]["at"]
    appeared = [e for e in watch.since(started) if e["what"] == "appeared"]
    r["allow"]["files"] = appeared
    run.check("the download started only after Allow once", appeared and all(e["at"] >= allowed for e in appeared),
              [(e["file"], round(e["at"] - allowed, 1)) for e in appeared])
    after = model_state(run, watch)
    r["models_after"] = after
    listed = [m for m in after["comfyui"].get("checkpoints", []) if DREAMSHAPER.search(m)]
    r["installed_after"] = listed
    run.check("ComfyUI lists the downloaded checkpoint", listed, after["comfyui"].get("checkpoints"))
    run.check("no partial download is left", not [f for f in after["files"] if f.endswith(".part")], after["files"])
    got = picture_of(run, "image", new)
    if not got:
        return False
    job, picture = got
    return E.look_at(run, "image", job, picture)


def multi_file(run, watch, stage):
    """The e2e test's Klein or Wan stage, its files absent; every file that appears was allowed on a card first."""
    started = time.time()
    folder = run.comfy.dir / "ComfyUI/models"
    run.results["stages"].setdefault(stage, {})["models_before"] = model_state(run, watch)
    passed = E.STAGES[stage](run)
    run.stage_name = stage
    r = run.results["stages"][stage]
    cards = [a for a in r.get("approvals", []) if a["kind"] == "permission card"]
    appeared = [e for e in watch.since(started) if e["what"] == "appeared"]
    r["files_appeared"] = appeared
    r["models_after"] = model_state(run, watch)
    scripted = [c for c in cards if c.get("answer") == "script"]
    late = []
    for e in appeared:
        # A partial download is <file>.<mkstemp token>.part, or <file>.<tag>.<token>.part.
        base = re.sub(r"(\.[0-9a-f]+)?\.[A-Za-z0-9_]{8}\.part$", "", Path(e["file"]).name)
        card = next((c for c in cards if any(base in w for w in c.get("card", []))), None)
        # Allowed for a script: its later downloads have no card of their own.
        script = next((c for c in scripted if c["at"] <= e["at"]), None)
        if (not card or card["at"] > e["at"]) and not script:
            late.append({"file": e["file"], "card": bool(card)})
    if stage in run.allow_for_script:
        run.check("Allow for this script was offered and pressed on the first card", scripted,
                  [c.get("answer") for c in cards])
        r["cards_after_script_allowance"] = len(cards) - 1
        run.say(f"  {len(appeared)} files appeared, {len(cards)} card(s) asked: Allow for this script on the first")
        run.check("fewer cards than files: the script's other downloads ran without asking",
                  scripted and len(cards) < len({re.sub(r"\..*$", "", Path(e['file']).name) for e in appeared}),
                  {"cards": len(cards), "files": [e["file"] for e in appeared]})
    run.check("each file that appeared was allowed first, on its own card or for its script",
              appeared and not late, {"appeared": [e["file"] for e in appeared], "without leave first": late})
    for card in cards:
        f = card_fields(run, card.get("card", []), folder / Path(card_folder(card)), card.get("metadata"))
        card["fields"] = f
    run.check("each card names the file, ComfyUI's folder, the size and the source",
              cards and all(c["fields"]["file"] and c["fields"]["into_is_folder"] and c["fields"]["size"]
                            and c["fields"]["from"] for c in cards), [c["fields"]["text"][:300] for c in cards])
    return passed


def card_folder(card):
    """The models folder a card's download goes into, relative to models/, from the request."""
    rel = (((card.get("metadata") or {}).get("input")) or {}).get("relative_path") or "models"
    return re.sub(r"^/*models/?", "", rel)


def test_switch(run, watch):
    """The plugin's switch: a card whose rule line names the plugin; Allow once lets the download run."""
    run.stage_name = "image"
    r = run.results["stages"].setdefault("image", {})
    models = run.comfy.dir / "ComfyUI/models"
    before = model_state(run, watch)
    r["models_before"] = before
    r["plugin_settings"] = next((p.get("settings") for p in run.stage.data("/harlo/plugins")
                                 if p.get("name") == "comfyui"), None)
    started = time.time()
    new, events = drive(run, watch, PROMPT, lambda ask: "allow", limit=3600)
    r["allow"] = {"events": events, "calls": download_calls(new), "said": E.text_of(new)[-1500:]}
    cards = [e for e in events if e["kind"] == "permission card"]
    run.check("with the switch on, the download asked on a permission card", cards, [e["kind"] for e in events])
    if not cards:
        return False
    check_card(run, cards[0], models / "checkpoints", whose="A setting of the comfyui plugin")
    held_off(run, cards[0])
    allowed = cards[0]["at"]
    appeared = [e for e in watch.since(started) if e["what"] == "appeared"]
    r["allow"]["files"] = appeared
    run.check("the download started only after Allow once", appeared and all(e["at"] >= allowed for e in appeared),
              [(e["file"], round(e["at"] - allowed, 1)) for e in appeared])
    after = model_state(run, watch)
    r["models_after"] = after
    listed = [m for m in after["comfyui"].get("checkpoints", []) if DREAMSHAPER.search(m)]
    run.check("ComfyUI lists the downloaded checkpoint", listed, after["comfyui"].get("checkpoints"))
    got = picture_of(run, "image", new)
    return bool(got)


def test_default(run, watch):
    """Stock rules: what happens when download_model is called."""
    run.stage_name = "image"
    r = run.results["stages"].setdefault("image", {})
    before = model_state(run, watch)
    r["models_before"] = before
    had = [f for f in before["files"] if DREAMSHAPER.search(f)] + \
          [m for ms in before["comfyui"].values() for m in ms if DREAMSHAPER.search(m)]
    run.check("DreamShaper XL Turbo is absent from the models folder and ComfyUI's checkpoint list", not had,
              {"files": before["files"], "checkpoints": before["comfyui"].get("checkpoints")})
    # (The server reads harlo.jsonc first; the runner wrote it, and no project file is there.)
    text = (run.stage.dir / "config/harlo/harlo.jsonc").read_text()
    config = json.loads("\n".join(line for line in text.splitlines() if not line.lstrip().startswith("//")))
    r["harlo_jsonc"] = text
    r["config_permissions"] = config.get("permissions")
    r["other_config_files"] = sorted(p.name for p in (run.stage.dir / "config/harlo").glob("harlo.json*")
                                     if p.name != "harlo.jsonc") + sorted(
        str(p) for p in run.project.glob(".harlo/harlo.json*"))
    r["saved_approvals"] = run.stage.data("/api/permission/saved")
    run.check("the profile has no permission rules of its own and no saved approvals",
              not r["config_permissions"] and not r["saved_approvals"] and not r["other_config_files"],
              {"permissions": r["config_permissions"], "saved": r["saved_approvals"],
               "other config files": r["other_config_files"]})
    started = time.time()
    new, events = drive(run, watch, PROMPT, lambda ask: "allow", limit=3600)
    calls = download_calls(new)
    asks = [a for a in run.answerer.asked]
    r["events"] = events
    r["calls"] = calls
    r["other_asks"] = [{"action": a.get("action"), "resources": a.get("resources"), "decision": d} for _, a, d in asks]
    cards = [e for e in events if e["kind"] == "permission card"]
    questions = [e for e in events if e["kind"] in ("chat question", "question card")]
    appeared = [e for e in watch.since(started) if e["what"] == "appeared"]
    r["files_appeared"] = appeared
    first_call = calls[0] if calls else None
    if cards:
        outcome = "permission card shown"
    elif first_call and first_call["status"] == "error" and re.search(r"refused|not allowed|denied",
                                                                     json.dumps(first_call), re.I):
        outcome = "denied"
    elif first_call:
        outcome = "allowed immediately"
    else:
        outcome = "not called"
    r["outcome"] = outcome
    r["chat_questions"] = [e.get("asked", e.get("card")) for e in questions]
    run.say(f"download_model under stock rules: {outcome}; questions in chat: {len(questions)}; cards: {len(cards)}")
    run.check(f"download_model was called (outcome: {outcome})", calls, calls)
    for card in cards:
        check_card(run, card, run.comfy.dir / "ComfyUI/models/checkpoints")
    after = model_state(run, watch)
    r["models_after"] = after
    listed = [m for m in after["comfyui"].get("checkpoints", []) if DREAMSHAPER.search(m)]
    r["installed_after"] = listed
    run.check("the checkpoint downloaded: ComfyUI lists it", listed, after["comfyui"].get("checkpoints"))
    got = picture_of(run, "image", new)
    return bool(got)


# ---- the run ---------------------------------------------------------------------

def report_more(run, watch):
    """The downloads' own sections, after the e2e test's report."""
    r = run.results
    lines = ["", "## Downloads", ""]
    for name, s in r["stages"].items():
        before = (s.get("models_before") or {}).get("files")
        after = (s.get("models_after") or {}).get("files")
        if before is not None:
            lines.append(f"- {name}: model files before {json.dumps(before)}; after {json.dumps(after)}")
        for phase in ("deny", "allow"):
            for e in (s.get(phase) or {}).get("events", []):
                if e["kind"] == "permission card":
                    lines.append(f"- {name} {phase}: card {e['shot']} ({e['crop']}), clicked {e['decision']}; "
                                 f"while it waited {e['pending']['waited_s']} s: new files "
                                 f"{e['pending']['new_or_grown'] or 'none'}, processes "
                                 f"{e['pending']['download_processes'] or 'none'}")
        for e in s.get("events", []):
            if e["kind"] in ("permission card", "chat question", "question card"):
                lines.append(f"- {name}: {e['kind']}: {json.dumps(e.get('card') or e.get('asked'))[:400]}")
        for a in s.get("approvals", []):
            if a["kind"] == "permission card":
                lines.append(f"- {name}: card {a.get('shot')}, allowed once: {' | '.join(a.get('card', []))[:300]}")
            elif a["kind"] == "reply":
                lines.append(f"- {name}: asked in chat, answered {a['text']!r}: {a.get('asked', '')[-300:]!r}")
        if s.get("outcome"):
            lines.append(f"- {name}: download_model under stock rules: **{s['outcome']}**")
    lines += ["", "## Files as they appeared", ""]
    first = run.began.timestamp()
    lines += [f"- +{e['at'] - first:7.1f} s {e['what']} {e['file']} ({e['size']} bytes)" for e in watch.events]
    with open(run.out / "results.md", "a") as f:
        f.write("\n".join(lines) + "\n")
    run.results["watch"] = watch.events
    run.save()


def run_test(test, args):
    hand_back_sign_in()
    profile = fresh_profile(test)
    comfy_root = fresh_comfy(test)
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M%S")
    ns = argparse.Namespace(out=str(RUNS / f"{stamp}-{test}"), comfyui_dir=str(comfy_root), port=E.PORT,
                            dir=str(profile), plugin=args.plugin, fresh_plugin=False, evaluate=False)
    run = E.Run(ns)
    run.stage = Profile(profile, [README_RULE] if test == "ask" else None)
    run.results["test"] = test
    run.results["profile"] = str(profile)
    run.results["models_folder"] = str(comfy_root / "ComfyUI/models")
    watch = Watch(comfy_root / "ComfyUI/models")
    ok = True
    try:
        run.setup()
        run.results["harlo_jsonc"] = (profile / "config/harlo/harlo.jsonc").read_text()
        run.results["saved_approvals_at_start"] = run.stage.data("/api/permission/saved")
        if test == "switch":
            # As the plugin's page does when the switch is flipped.
            run.stage.call("PUT", "/harlo/plugins/comfyui/settings", {"askDownloads": "true"})
        run.allow_for_script = {"edit"} if test == "ask" else set()
        watch.start()
        first = {"ask": test_ask, "default": test_default, "switch": test_switch}[test]
        stages = [("image", lambda: first(run, watch))]
        if test == "ask" and not args.image_only:
            stages += [("edit", lambda: multi_file(run, watch, "edit")),
                       ("video", lambda: multi_file(run, watch, "video"))]
        for name, step in stages:
            print(f"\n== {test}: {name}", flush=True)
            began = time.monotonic()
            try:
                passed = step()
            except Exception as why:
                run.stage_name = name
                run.check("ran to its end", False, f"{type(why).__name__}: {why}")
                traceback.print_exc()
                try:
                    run.shot("failed")
                except Exception:
                    pass
                passed = False
            run.results["stages"].setdefault(name, {})["seconds"] = round(time.monotonic() - began)
            if not passed or any(c["stage"] == name and c["ok"] is False for c in run.checks):
                run.say(f"the {name} stage didn't pass; the stages after it are left")
                ok = False
                break
    finally:
        watch.stopping.set()
        if run.answerer:
            run.answerer.stopping.set()
        if run.h:
            ok = E.report(run) and ok
            report_more(run, watch)
        if (profile / "server.log").exists():
            shutil.copy2(profile / "server.log", run.out / "server.log")
        if not args.keep:
            run.stage.down()
            run.comfy.down()
            hand_back_sign_in()
    print(f"{run.out / 'results.md'}", flush=True)
    return 0 if ok else 1


def down():
    for test, profile in PROFILES.items():
        Profile(profile, None).down()
        E.Comfy(COMFIES / test, E.PORT).down()
    hand_back_sign_in()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", choices=["run", "down"])
    ap.add_argument("test", nargs="?", choices=["ask", "default", "switch"])
    ap.add_argument("--plugin", default=str(E.PLUGIN))
    ap.add_argument("--image-only", action="store_true", help="with ask: leave out the Klein and Wan stages")
    ap.add_argument("--keep", action="store_true", help="leave the server, the window and ComfyUI running")
    a = ap.parse_args()
    if a.what == "down":
        down()
        return 0
    if not a.test:
        ap.error("run needs a test: ask or default")
    return run_test(a.test, a)


if __name__ == "__main__":
    sys.exit(main())
