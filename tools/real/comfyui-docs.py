#!/usr/bin/env python3
"""The ComfyUI page's pictures: one real conversation, shown in both colour modes.

    tools/real/comfyui-docs.py up              # ComfyUI, the server, a dark and a light window
    tools/real/comfyui-docs.py talk STAGE      # one of STAGES, typed into the dark window;
                                               # `card`: the download card alone, in a session
                                               # removed afterwards, under Harlo's stock rules
    tools/real/comfyui-docs.py shoot SCENE     # a scene (see `scene`), in both windows
    tools/real/comfyui-docs.py cut             # site/assets/comfyui-*.webp from the shots
    tools/real/comfyui-docs.py down [--comfyui]

It stands on tools/real/comfyui-e2e.py: the scratch server with the ChatGPT
plan's sign-in copied into a profile of its own
(~/scratch/harlo-dl-docs; `down` hands the newest sign-in back), the scratch ComfyUI on the graphics
card (~/scratch/comfyui-test, port 8188), a copy of the harlo-comfyui
checkout (`--plugin`, ../harlo-comfyui unless given), and GPT-6.2 Sol. The
plugin asks before each model download here, so the download card can be shown.

Two windows follow the server, drawn at twice their size in the website's
themes: the dark one is typed into, the light one opens the same session.
Each scene is shot in both, as target/real/comfyui-docs/shots/<scene>-<mode>.png.
Nothing outside the scratch folders is read or changed.

Build first: `cargo build -p harlo --features slint/mcp --target-dir target/mcp`.
"""

import argparse
import importlib.util
import json
import os
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent


def _load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


E2E = _load("comfyui_e2e", HERE / "comfyui-e2e.py")
SHOW = E2E.SHOW
# A profile of its own, with only the plan's sign-in: the sidebar shows this conversation alone.
DL = _load("comfyui_downloads", HERE / "comfyui-downloads.py")
PROFILE = Path.home() / "scratch/harlo-dl-docs"
DL.PROFILES["docs"] = PROFILE

OUT = ROOT / "target/real/comfyui-docs"
STATE = OUT / "state.json"
SIZE = (1440, 900)
TALL = (1440, 1100)  # the conversation's scenes, so a message and its whole picture fit
SCALE = 2
THEMES = {"dark": "harlo-dark", "light": "harlo-light"}
PROJECT = SHOW.SHOW / "lake-cabin"

STAGES = {
    "image": ("Make a storybook illustration of a small red cabin beside a still mountain lake at sunrise, in "
              "watercolour with loose ink outlines, pines on the far shore and soft paper texture. Use DreamShaper "
              "XL Turbo."),
    "edit": ("Change the cabin in that picture to bright blue with FLUX.2 Klein 4B. Keep the watercolour style, "
             "the lake, the mountains and the framing as they are."),
    "upscale": ("Download the 4x-UltraSharp upscale model and use it to make the blue cabin picture four times "
                "larger."),
    "video": ("Turn the blue cabin picture into a five-second video with Wan 2.2. Keep the watercolour look: "
              "gentle ripples on the lake, smoke drifting from the chimney, and the camera slowly pushing toward "
              "the cabin."),
}
E2E.YES.update({"upscale": "Yes, download it.", "edit": "Yes, go ahead.", "video": "Yes, go ahead."})
E2E.PROMPTS.update({f"docs-{k}": v for k, v in STAGES.items()})


class Stage(E2E.Stage):
    """The showcase's stage, which starts a server only when asked: a check that fails once
    mustn't start a second server on the same store."""

    starts = False

    def up(self):
        if self.file.exists():
            self.info = json.loads(self.file.read_text())
            for _ in range(5):
                try:
                    self.call("GET", "/api/info", timeout=20)
                    return self.info
                except OSError:
                    time.sleep(2)
        if not self.starts:
            raise SystemExit(f"no server answers for {PROFILE}: tools/real/comfyui-docs.py up")
        self.file.unlink(missing_ok=True)
        return super().up()


def stock_rules():
    """The server's config without the test's ask-everything rule: Harlo's own rules decide, and the
    plugin's "Ask before each model download" setting is what asks."""
    path = PROFILE / "config/harlo/harlo.json"
    config = json.loads(path.read_text())
    config.pop("permissions", None)
    path.write_text(json.dumps(config, indent=2))


class Answerer(E2E.Answerer):
    """Allows what the agent asks besides downloads, its scratch files in /tmp too; downloads wait
    for the window."""

    def outside(self, ask):
        return False


def load_state():
    return json.loads(STATE.read_text()) if STATE.exists() else {}


def save_state(state):
    STATE.write_text(json.dumps(state, indent=2))


def driver(name, state_file, mode):
    """The driver for a window `up` left running."""
    h = SHOW.Harlo(f"docs-{mode}", str(OUT / "shots"))
    h.state_file = state_file
    for line in h.gui("env").splitlines():
        key, _, value = line.partition("=")
        h.info[key] = value
    h.mcp = f"http://127.0.0.1:{h.info['mcp_port']}/mcp"
    h.window = h.call("list_windows")["windowHandles"][0]
    h.size = SIZE
    return h


class Docs(E2E.Run):
    """The end-to-end run, with two windows at twice their size in the site's themes."""

    def __init__(self, args):
        super().__init__(args)
        self.light = None
        self.state = load_state()
        self.session = self.state.get("session")

    def window(self):
        stage = self.stage
        windows = self.state.setdefault("windows", {})
        for mode in ("dark", "light"):
            alive = windows.get(mode) and Path(windows[mode]).exists()
            if not alive:
                h = SHOW.Harlo(f"docs-{mode}", str(self.out / "shots"),
                               size=(TALL[0] * SCALE, TALL[1] * SCALE), shared=True,
                               env={"HARLO_GUI_ATTACH": json.dumps({"dir": str(stage.dir), "url": stage.info["url"],
                                                                    "password": stage.info["password"],
                                                                    "project": str(SHOW.SHOW)}),
                                    "SLINT_SCALE_FACTOR": str(SCALE)},
                               preferences={"appearance": mode, "dark_theme": THEMES["dark"],
                                            "light_theme": THEMES["light"]})
                h.start()
                windows[mode] = h.state_file
                save_state(self.state)
            h = driver(f"docs-{mode}", windows[mode], mode)
            fit(h, SIZE)
            if mode == "dark":
                self.h = h
            else:
                self.light = h
        if self.state.get("title"):
            for h in (self.h, self.light):
                open_in(h, self.state["title"])
        self.work = SHOW.Work(stage, self.h, None, "gpt", self.out / "shots")
        self.work.projects = {PROJECT.name: PROJECT}

    def setup(self):
        started = self.comfy.up()
        self.say(f"ComfyUI {'started' if started else 'already up'} at {self.comfy.url}")
        self.history_before = set(self.state.get("history_before") or self.comfy.history())
        self.state["history_before"] = sorted(self.history_before)
        self.results["models_before"] = self.comfy.all_models()
        self.stage.up()
        servers = [pid for pid in DL.running(PROFILE) if Path(f"/proc/{pid}/comm").read_text().strip() == "harlo-server"]
        if len(servers) > 1:
            raise SystemExit(f"{len(servers)} servers run on {PROFILE}: tools/real/comfyui-docs.py down")
        # (`up` also updates a plugin added before, so it follows the checkout.)
        if self.stage.starts or not self.state.get("plugin"):
            self.state["plugin"] = E2E.setup_plugin(self.stage, self.comfy, Path(self.args.plugin), False)
        self.stage.call("PUT", "/harlo/plugins/comfyui/settings", {"askDownloads": True})
        if not PROJECT.exists():
            PROJECT.mkdir(parents=True)
            (PROJECT / "README.md").write_text("# Lake cabin\n\nPictures and a video made with ComfyUI.\n")
            subprocess.run(["git", "init", "-q", str(PROJECT)], check=True)
        self.project = PROJECT
        if not self.session:
            # A folder with no conversation isn't offered by the folder menu: one is made, removed once
            # the conversation starts.
            if not self.state.get("placeholder"):
                made = self.stage.call("POST", "/api/session", {"location": {"directory": str(PROJECT)}})["data"]
                self.state["placeholder"] = made["id"]
            self.placeholder = self.state["placeholder"]
        self.window()
        save_state(self.state)
        self.answerer = Answerer(self.stage, self.say)
        self.answerer.start()

    def shot(self, name, crop=None):
        """The dark window's picture, and the light one's beside it."""
        path = super().shot(name, crop)
        if self.light and self.session:
            title = (self.stage.data(f"/api/session/{self.session}") or {}).get("title") or ""
            if title:
                open_in(self.light, title)
                close_panels(self.light)
        if self.light:
            self.light.settle(0.8)
            taken = self.light.gui("shot", path.stem + "-light").strip().splitlines()[-1]
            shutil.move(taken, path.with_name(path.stem + "-light.png"))
        return path

    def shoot_done(self, stage, ending=False):
        """The end-to-end run's evidence of each finished job: the scenes take the pictures here."""

    def panel(self):
        """The ComfyUI panel, opened in both windows (unless the run keeps it closed)."""
        if getattr(self, "no_panel", False):
            return
        for h in (self.h, self.light):
            if h and not h.find("Close ComfyUI", role="Button"):
                h.click("ComfyUI", role="Button", where=lambda e: 40 < e.y < 85 and e.x > 60)
                h.until("the ComfyUI panel", lambda h=h: h.find("Close ComfyUI", role="Button"), timeout=20)
        self.h.settle(2)

    def open_in_light(self):
        """Opens the session in the light window, by its title, once it has one."""
        title = ""
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline:
            title = (self.stage.data(f"/api/session/{self.session}") or {}).get("title") or ""
            if title and not title.lower().startswith("new session"):
                break
            time.sleep(2)
        self.state["title"] = title
        save_state(self.state)
        open_in(self.light, title)


def open_in(h, title):
    """Shows the session called `title` in window `h`, unless it's open."""
    if h.find(None, role="Text", where=lambda e: e.label == title and e.x > 300 and 40 < e.y < 140):
        return
    h.fill("Filter sessions", title[:24])
    h.settle(1.0)
    h.click(title, role="Button", where=lambda e: e.x < 340)
    h.settle(1.5)
    h.fill("Filter sessions", "")
    h.settle(1.0)


def card(docs):
    """The download card on its own: a session that only downloads the upscaler, removed afterwards."""
    stock_rules()
    kept = docs.session
    for model in (Path(docs.args.comfyui_dir) / "ComfyUI/models/upscale_models").glob("4x-UltraSharp.*"):
        model.unlink()
    for h in (docs.h, docs.light):
        for _ in range(3):
            h.key("Escape")
        close_panels(h)
    docs.no_panel = True
    docs.session = None
    docs.stage_name = "card"
    E2E.YES["card"] = "Yes, download it."
    try:
        docs.converse("Download the 4x-UltraSharp upscale model into ComfyUI.", "card", limit=1800)
    finally:
        made, docs.session = docs.session, kept
        if made and made != kept:
            docs.stage.call("DELETE", f"/api/session/{made}")
        for h in (docs.h, docs.light):
            open_in(h, docs.state["title"])
    # The waiting card, as `cut` looks for it.
    waiting = max((docs.out / "shots").glob("*-card-download-permission.png"), key=lambda f: f.stat().st_mtime)
    for mode, suffix in (("dark", ""), ("light", "-light")):
        shutil.copyfile(waiting.with_name(waiting.stem + suffix + ".png"), OUT / "shots" / f"card-{mode}.png")
    print("card: done")


def talk(docs, name):
    if name == "card":
        return card(docs)
    docs.stage_name = name
    new, approvals = docs.converse(STAGES[name], name, limit=5400)
    docs.state["session"] = docs.session
    docs.state.pop("placeholder", None)
    docs.state.setdefault("stages", {})[name] = {"approvals": [a.get("kind") for a in approvals],
                                                "said": E2E.text_of(new)[-1500:]}
    save_state(docs.state)
    if not docs.state.get("title"):
        docs.open_in_light()
    print(f"{name}: done; {len(approvals)} approvals; said: {E2E.text_of(new)[-600:]!r}")


# ---- the scenes ------------------------------------------------------------

def transcript(h):
    """The conversation's scroll view: the largest one right of the sidebar."""
    found = [f for f in h.scrollers() if 260 < f.x < h.size[0] - 300 and f.h > 400]
    return max(found, key=lambda f: f.w * f.h)


def bring_to_top(h, text):
    """Scrolls the conversation until the message reading `text` starts near its top."""
    top = transcript(h).y + 44
    mine = lambda: h.find(text, where=lambda e: 300 < e.x < h.size[0] - 200)
    if not mine():
        h.seek(mine, turns=30)
    for _ in range(6):
        found = mine()
        if not found:
            raise SHOW.Failed(f"no message reads {text[:40]!r}")
        e = found[0]
        if abs(e.y - top) < 4:
            break
        h.call("scroll_element", elementHandle=transcript(h).handle, deltaX=0, deltaY=-(e.y - top))
        h.settle(0.6)


def to_end(h):
    f = transcript(h)
    for _ in range(12):
        h.call("scroll_element", elementHandle=f.handle, deltaX=0, deltaY=-f.h * 3)
    h.settle(1.0)


def close_panels(h):
    for close in h.find(None, role="Button", where=lambda e: e.label.startswith("Close ") and e.x > 600 and 80 < e.y < 130):
        h.click(close.label, role="Button")
    h.settle(0.6)


def leave_settings(h):
    for _ in range(3):
        if not h.find("Search settings", role="TextInput"):
            return
        h.key("Escape")
        h.settle(0.8)


def rest_mouse(h):
    """Leaves the mouse on the session's title, where it lights nothing up."""
    title = h.find(None, role="Text", where=lambda e: 300 < e.x < 900 and 110 < e.y < 140 and e.w > 300)
    if title:
        h.hover(title[0].label, where=lambda e, t=title[0]: e.handle == t.handle)
        h.settle(0.5)


def fit(h, size):
    """Gives the window `size`, in its own points."""
    h.gui("resize", str(size[0] * SCALE), str(size[1] * SCALE))
    h.size = size
    h.settle(1.0)


def shoot(h, scene, mode):
    from PIL import Image
    path = OUT / "shots" / f"{scene}-{mode}.png"
    path.parent.mkdir(parents=True, exist_ok=True)
    rest_mouse(h)
    h.settle(1.0)
    taken = h.gui("shot", path.stem).strip().splitlines()[-1]
    # (The display is as tall as the tallest scene: what's under the window is left out.)
    with Image.open(taken) as im:
        im.crop((0, 0, h.size[0] * SCALE, h.size[1] * SCALE)).save(path)
    print(f"  {path.relative_to(ROOT)}")


def scene(h, name, mode):
    if name != "settings" and not name.startswith("plugin-"):
        leave_settings(h)
    fit(h, TALL if name.startswith("chat-") or name in ("video", "end") else SIZE)
    if name.startswith("chat-"):
        close_panels(h)
        bring_to_top(h, STAGES[name[5:]])
    elif name == "panel":
        if not h.find("Close ComfyUI", role="Button"):
            h.click("ComfyUI", role="Button", where=lambda e: 40 < e.y < 85 and e.x > 60)
            h.wait("Close ComfyUI", role="Button", timeout=20)
        to_end(h)
        h.settle(3.5)
    elif name == "video":
        # The request, the answer and the first player under it, playing.
        close_panels(h)
        bring_to_top(h, STAGES["video"])
        play = h.find("Play", role="Button", where=lambda e: 300 < e.x < 520 and e.y > 600)
        if play:
            h.click(None, role="Button", where=lambda e, p=play[0]: e.handle == p.handle)
            h.settle(2.2)
    elif name == "settings":
        close_panels(h)
        if not h.find("Search settings", role="TextInput"):
            h.click("Settings", where=lambda e: e.y > h.size[1] - 45)
            h.wait("Search settings", role="TextInput")
        # Plugins is one of the pages of the Extensions group, folded until it's clicked.
        page = lambda: h.find("Plugins", role="Button", where=lambda e: 200 < e.x < 440)
        if not page():
            h.click("Extensions", role="Button", where=lambda e: 200 < e.x < 440)
            h.until("the Plugins page's row", page, timeout=10)
        h.click("Plugins", role="Button", where=lambda e: 200 < e.x < 440)
        h.settle(2.0)
    elif name.startswith("plugin-") and name != "plugin-needs":
        # The plugin's page, from Settings → Plugins, at one of its tabs.
        if not h.find("Setup", role="Tab") and not h.find("Setup", role="Button"):
            scene(h, "settings", None)
            h.click("ComfyUI", role="Button", where=lambda e: 440 < e.x < 900 and e.y > 260)
            h.settle(2.0)
        tab = {"setup": "Setup", "permissions": "Permissions", "about": "About"}[name[7:]]
        found = h.find(tab, role="Tab") or h.find(tab, role="Button", where=lambda e: e.y < 200)
        if found:
            h.click(None, role=found[0].role, where=lambda e, f=found[0]: e.handle == f.handle)
            h.settle(1.5)
    elif name == "plugin-needs":
        scene(h, "plugin-setup", None)
        page = max((f for f in h.scrollers() if 430 < f.x < 480 and f.h > 400), key=lambda f: f.w * f.h)
        heading = lambda: h.find("What it needs", where=lambda e: e.x > 440)
        for _ in range(8):
            found = heading()
            if found and abs(found[0].y - (page.y + 16)) < 6:
                break
            dy = (found[0].y - (page.y + 16)) if found else page.h * 0.6
            h.call("scroll_element", elementHandle=page.handle, deltaX=0, deltaY=-dy)
            h.settle(0.6)
    elif name == "end":
        close_panels(h)
        to_end(h)
    else:
        raise SystemExit(f"no scene {name}")
    if mode:
        shoot(h, name, mode)
    if name == "video":
        pause = h.find("Pause", role="Button")
        if pause:
            h.click(None, role="Button", where=lambda e, p=pause[-1]: e.handle == p.handle)


# ---- the site's pictures ------------------------------------------------------

# Each figure: the scene it's cut from, the part of the window (in its own points), and its
# caption and description.
FIGURES = {
    "settings": ("settings", (438, 133, 1232, 655)),
    "setup": ("plugin-setup", (438, 133, 1232, 740)),
    "needs": ("plugin-needs", (438, 152, 1232, 753)),
    "picture": ("chat-image", (458, 176, 1262, 828)),
    "edit": ("chat-edit", (458, 197, 1262, 850)),
    "upscale": ("chat-upscale", (458, 197, 1262, 885)),
    # Taken while the download waited, in a session of its own (`talk card`).
    "card": ("card", (458, 378, 1254, 707)),
    "video": ("video", (458, 197, 1262, 861)),
    "panel": ("panel", (0, 0, 1440, 900)),
}
SITE = ROOT / "site"


def cut():
    """Writes site/assets/comfyui-*.webp from the shots, both modes, and prints each figure's sizes."""
    from PIL import Image
    for name, (scene, box) in FIGURES.items():
        for mode in ("dark", "light"):
            shot = OUT / "shots" / f"{scene}-{mode}.png"
            with Image.open(shot) as im:
                part = im.crop(tuple(v * SCALE for v in box))
                suffix = "" if mode == "dark" else "-light"
                out = SITE / "assets" / f"comfyui-{name}{suffix}.webp"
                part.save(out, "WEBP", quality=88, method=6)
                print(f"{out.relative_to(ROOT)} {part.width}x{part.height} {out.stat().st_size // 1024} KB")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", choices=["up", "talk", "shoot", "cut", "down"])
    ap.add_argument("name", nargs="?")
    ap.add_argument("--comfyui", action="store_true")
    ap.add_argument("--plugin", default=str(E2E.PLUGIN))
    a = ap.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    if a.what == "cut":
        cut()
        return 0
    args = argparse.Namespace(out=str(OUT / "run"), comfyui_dir=str(E2E.COMFY_DIR), port=E2E.PORT,
                              dir=str(PROFILE), plugin=a.plugin, fresh_plugin=False, evaluate=False)
    if a.what == "down":
        state = load_state()
        for mode, file in (state.get("windows") or {}).items():
            if Path(file).exists():
                driver(mode, file, mode).stop()
        state.pop("windows", None)
        save_state(state)
        Stage(args.dir).down()
        # (A server that outlived its stage file would keep the profile's store open beside the next.)
        for pid in DL.running(PROFILE):
            try:
                os.kill(pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
        deadline = time.monotonic() + 20
        while DL.running(PROFILE) and time.monotonic() < deadline:
            time.sleep(0.5)
        DL.hand_back_sign_in()
        if a.comfyui:
            E2E.Comfy(args.comfyui_dir, args.port).down()
        return 0
    if not (PROFILE / "data/harlo/server.db").exists():
        DL.fresh_profile("docs")
    docs = Docs(args)
    docs.stage = Stage(args.dir)
    docs.stage.starts = a.what == "up"
    docs.setup()
    if a.what == "talk":
        talk(docs, a.name)
    elif a.what == "shoot":
        for mode, h in (("dark", docs.h), ("light", docs.light)):
            scene(h, a.name, mode)
    return 0


if __name__ == "__main__":
    sys.exit(main())
