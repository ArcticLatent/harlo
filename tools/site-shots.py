#!/usr/bin/env python3
"""Takes the website's and the README's screenshots in the real Harlo window.

    python3 -I tools/site-shots.py [--modes dark,light] [--sizes wide,narrow]
                                   [--only scene,…] [--keep]
    python3 -I tools/site-shots.py cut

Each colour mode gets its own Harlo in its own sandbox (tools/gui-drive.py:
a private server with the scripted model, a scratch HOME, an invisible
display), in the theme THEMES names for it, drawn at twice its size: a 1440×900 window as 2880×1800 pictures,
and a 760×940 one with larger text for the pictures a phone shows.
The sessions are sample work in two scratch projects, `webapp` and `api`;
nothing outside the scratch folders is read or changed, and no request
leaves this computer.

The pictures go to target/site-shots/<mode>-<size>/. `cut` then writes the site's
pictures from them (site/assets/*.webp; site/README.md says which is which).

Build first: `cargo build -p harlo-server` and
`cargo build -p harlo --features slint/mcp --target-dir target/mcp`.
"""

import json
import os
import shutil
import subprocess
import sys
import time
import traceback

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
VERIFY = os.path.join(ROOT, "tools", "verify")
sys.path[:0] = [VERIFY, os.path.join(VERIFY, "scenarios")]

from driver import Failed, Harlo  # noqa: E402
from _common import composer, send, settings, sidebar  # noqa: E402

OUT = os.environ.get("HARLO_SHOTS_OUT") or os.path.join(ROOT, "target", "site-shots")
# The windows as a person sees them, and how many pixels draw each of their
# points. The narrow one, with larger text and no sidebar, is for pictures
# shown on a phone.
SIZES = {"wide": (1440, 900), "narrow": (760, 940)}
SCALE = 2

# Where the sample projects are while the pictures are taken. Settings' pages
# show the folder, so it has a plain name.
CODE = "/tmp/code"

# The colour theme each mode's pictures are taken in.
THEMES = {"dark": "harlo-dark", "light": "harlo-light"}

# The model the sample sessions name. The scripted model answers for it.
MODEL = "GPT-6.2 Sol"
PROVIDER = "OpenAI"

GUARD = """import { getSession } from "./session";

const LOGIN = "/login";

/** Sends a visitor who isn't signed in to the login page. */
export function guard(request: Request): Response | null {
  const url = new URL(request.url);
  if (getSession(request)) return null;

  const returnTo = url.searchParams.get("returnTo") ?? url.pathname;
  if (returnTo === LOGIN) return null;
  return Response.redirect(`${LOGIN}?returnTo=${returnTo}`);
}
"""

GUARD_OLD = """  const returnTo = url.searchParams.get("returnTo") ?? url.pathname;
  if (returnTo === LOGIN) return null;
  return Response.redirect(`${LOGIN}?returnTo=${returnTo}`);
}
"""

GUARD_NEW = """  const returnTo = safePath(url.searchParams.get("returnTo") ?? url.pathname);
  if (returnTo === LOGIN) return null;
  return Response.redirect(`${LOGIN}?returnTo=${encodeURIComponent(returnTo)}`);
}

/** A path on this site, decoded; anything else goes home. */
function safePath(raw: string): string {
  const path = decodeURIComponent(raw);
  return path.startsWith("/") && !path.startsWith("//") ? path : "/";
}
"""

GUARD_TEST = """import { expect, test } from "vitest";
import { guard } from "../src/auth/guard";

const visit = (path: string) => guard(new Request(`https://shop.test${path}`));

test("an encoded login path doesn't loop", () => {
  expect(visit("/login?returnTo=%2Flogin")).toBeNull();
});

test("another site's address goes home", () => {
  const to = visit("/cart?returnTo=//evil.test")?.headers.get("location");
  expect(to).toBe("/login?returnTo=%2F");
});
"""

FOUND = (
    "The guard compares the raw `returnTo` with `/login`, so an encoded path "
    "(`%2Flogin`) slips past it and the login page sends you to itself. Two ways to fix it:\n\n"
    "1. Decode `returnTo` before checking it.\n"
    "2. Allow same-site paths only, which also closes an open redirect.\n\n"
    "I'd do both."
)

FIXED = (
    "Fixed. `guard` now decodes `returnTo` and keeps only paths on this site, "
    "so an encoded `/login` no longer loops and another site's address goes home.\n\n"
    "- `src/auth/guard.ts`: `safePath` decodes and checks the path\n"
    "- `test/return-to.test.ts`: the loop, and an address on another site\n\n"
    "Both tests pass. The changes are in the Changes panel when you want to read them."
)


def sh(folder, *argv):
    subprocess.run(argv, cwd=folder, check=True, capture_output=True,
                   env=dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1"))


def write(folder, path, text):
    full = os.path.join(folder, path)
    os.makedirs(os.path.dirname(full), exist_ok=True)
    with open(full, "w") as f:
        f.write(text)


def project(parent, name, files):
    """A git project in `parent` with `files` committed."""
    folder = os.path.join(parent, name)
    os.makedirs(folder, exist_ok=True)
    for path, text in files.items():
        write(folder, path, text)
    sh(folder, "git", "init", "-q", "-b", "main")
    sh(folder, "git", "add", "-A")
    sh(folder, "git", "-c", "user.name=Sam", "-c", "user.email=sam@example.com",
       "commit", "-q", "-m", "Start")
    return folder


def name_model(sandbox):
    """Gives the scripted model the name the pictures show. The server reads
    the file again as it's saved."""
    path = os.path.join(sandbox, "config", "harlo", "harlo.json")
    with open(path) as f:
        config = json.load(f)
    fake = config["providers"]["fake"]
    fake["name"] = PROVIDER
    fake["models"]["fake-coder"]["name"] = MODEL
    with open(path, "w") as f:
        json.dump(config, f, indent=2)


# A step's tokens as the scripted model reports them: what it read, how much
# of that came from the provider's cache, and what it wrote.
USAGE = {"<prompt_tokens>": 11800, "<cached_tokens>": 10200, "<completion_tokens>": 220}
# The delay between an answer's pieces in the session the pictures read, so
# its speed is a model's and not a script's.
PACE = ("pace", "250")


def script(h, prompt, steps):
    """Keeps the scripted model's answer to `prompt` (tools/fake-model.py)."""
    path = os.path.join(h.info["sandbox"], "scripts.json")
    try:
        with open(path) as f:
            scripts = json.load(f)
    except (OSError, ValueError):
        scripts = {}
    scripts[prompt] = [[list(part) for part in step] for step in steps]
    # What each step says it read and wrote, so the row over the composer
    # shows a session's figures and not a test's.
    scripts.update(USAGE)
    with open(path, "w") as f:
        json.dump(scripts, f)


def session(h, folder, title):
    created = h.api("POST", "/api/session", {"location": {"directory": folder}})["data"]
    h.api("PATCH", f"/api/session/{created['id']}", {"title": title})
    return created["id"]


def ask(h, sid, prompt, steps):
    """Sends `prompt` to a session through the server, as another client would."""
    script(h, prompt, steps)
    h.api("POST", f"/api/session/{sid}/prompt", {"text": prompt})


def sidebar_shown(h):
    return bool(h.find("New session", role="Button", where=sidebar))


def open_session(h, title, narrow=False):
    """Opens a session from the sidebar; a narrow window shows the sidebar
    only for that."""
    if not sidebar_shown(h):
        h.click("Toggle sidebar")
        h.settle(0.6)
    h.wait(title, role=None, where=sidebar, timeout=20)
    h.settle(0.5)
    for attempt in range(2):
        h.click(title, role=None, where=sidebar)
        try:
            h.wait(None, role="TextInput", where=composer, timeout=8)
            break
        except Failed:
            if attempt:
                raise
    if narrow and sidebar_shown(h):
        h.click("Toggle sidebar")
        h.settle(0.6)


def leave_settings(h):
    """Closes Settings from any of its pages (Escape first leaves a page)."""
    for _ in range(4):
        if not h.find("Search settings", role="TextInput"):
            return
        h.key("Escape")
        h.settle(0.5)


def rail(h):
    # The row of panel tabs over the chat, or the bar along the bottom.
    return lambda e: (40 < e.y < 85 and e.x > 60) or e.y > h.size[1] - 45


class Sitting:
    """One Harlo in one colour mode, and the pictures it has taken."""

    def __init__(self, h, mode, size):
        self.h = h
        self.mode = mode
        self.narrow = size == "narrow"
        self.sandbox = h.info["sandbox"]

    def cap(self, name):
        self.h.settle(0.6)
        path = self.h.shot(name)
        final = os.path.join(os.path.dirname(path), f"{name}.png")
        os.replace(path, final)
        print(f"      {os.path.relpath(final, ROOT)}", flush=True)
        return final


def bring(h, label, y, role=None):
    """Scrolls a Settings page until `label` is at `y`, or the page ends."""
    e = h.element(label, role, 0, reveal=True)
    h.scroll(label, y - e.y, role=role)
    h.settle(0.6)


def scene_sessions(s):
    """The two projects and their sessions: one fixed, one at work, one
    waiting for a yes."""
    h = s.h
    name_model(s.sandbox)
    webapp = project(CODE, "webapp", {
        "package.json": '{\n  "name": "webapp",\n  "scripts": { "test": "node scripts/test.mjs" }\n}\n',
        "scripts/test.mjs": 'console.log("✓ test/return-to.test.ts (2 tests)\\n\\nTest Files  1 passed (1)\\n     Tests  2 passed (2)");\n',
        "src/auth/guard.ts": GUARD,
        "src/auth/session.ts": "export function getSession(request: Request) {\n"
                               "  return request.headers.get(\"cookie\")?.includes(\"session=\") ?? false;\n}\n",
        "README.md": "# webapp\n\nThe shop's front end.\n",
    })
    api = project(CODE, "api", {
        "README.md": "# api\n\nThe shop's API.\n",
        "CHANGELOG.md": "# Changelog\n\n## 2.3\n\n- Orders can be exported.\n",
        ".github/workflows/ci.yml": "name: ci\non: [push]\njobs:\n  test:\n    runs-on: ubuntu-latest\n"
                                    "    steps:\n      - uses: actions/checkout@v6\n      - run: cargo test\n",
    })
    s.webapp, s.api = webapp, api

    notes = session(h, api, "Write the 2.4 release notes")
    ask(h, notes, "Write the release notes for 2.4 from the commits since 2.3.",
        [[("say", "Here are the notes for 2.4, from the nine commits since 2.3.")]])
    cache = session(h, api, "Why is the CI cache missing?")
    ask(h, cache, "The CI cache misses on every run. Find out why.",
        [[("think", "The cache key first."), ("tool", 'read {"path":".github/workflows/ci.yml"}')],
         [("tool", 'shell {"command":"gh run list --limit 5","description":"List the last runs"}')],
         [("say", "The key has the run's number in it, so it never matches.")]])
    editor = session(h, webapp, "Upgrade the editor to React 19")
    s.editor = editor
    ask(h, editor, "Upgrade the editor package to React 19.",
        [[("say", "Upgraded. The editor builds and its tests pass on React 19.")]])
    limits = session(h, webapp, "Add rate limiting to the API client")
    s.limits = limits
    s.fix = session(h, webapp, "Fix the login redirect loop")


def scene_hero(s):
    """The fix, read back: the agent's turn, and its two files in the
    Changes panel, while another session works."""
    h = s.h
    open_session(h, "Fix the login redirect loop", s.narrow)
    first = "After signing in, the login page sends me back to itself. Find out why."
    script(h, first, [
        [PACE, ("think", "The redirect is built in the auth guard, so that's where to look."),
         ("tool", 'grep {"pattern":"returnTo"}')],
        [PACE, ("tool", 'read {"path":"src/auth/guard.ts"}')],
        [PACE, ("say", FOUND)]])
    send(h, first)
    h.wait_says("do both.", timeout=90)
    second = "Do both, and add tests for it."
    script(h, second, [
        [PACE, ("think", "Decode first, then keep only this site's paths. Then a test for each."),
         ("tool", "edit " + json.dumps({"path": "src/auth/guard.ts", "oldString": GUARD_OLD,
                                        "newString": GUARD_NEW}))],
        [PACE, ("tool", "write " + json.dumps({"path": "test/return-to.test.ts", "content": GUARD_TEST}))],
        [PACE, ("tool", 'shell {"command":"npm test -- auth","description":"Run the auth tests"}')],
        [PACE, ("say", FIXED)]])
    send(h, second)
    h.wait("Allow once", role="Button", timeout=120)
    s.cap("approval")
    h.click("Allow once")
    h.wait_says("Both tests pass.", timeout=90)
    # Another session at work while this one is read.
    ask(h, s.limits, "Add rate limiting to the API client, with a test.",
        [[("think", "Where requests are sent from."), ("pace", "900"), ("long", "40")]])
    h.settle(2)
    s.cap("chat")
    h.click("Changes", where=rail(h))
    h.wait("guard.ts", role=None, where=lambda e: e.x > h.size[0] / 2, timeout=15)
    h.settle(1)
    s.cap("hero")
    h.click("guard.ts", role=None, where=lambda e: e.x > h.size[0] / 2 and e.role != "Tab")
    h.settle(1)
    s.cap("diff")


def scene_diff(s):
    """The whole change, in the maximized Changes panel."""
    h = s.h
    if s.narrow:
        # The panel already has the window's width.
        h.click("Close Changes") if h.find("Close Changes") else None
        return
    h.click("Maximize")
    # The pointer off the button, so its name doesn't show.
    h.hover("Commit message", role="TextInput")
    h.settle(1.2)
    s.cap("diff-wide")
    h.click("Restore")
    h.settle(0.6)
    h.click("Close Changes", where=lambda e: e.y < 140) if h.find("Close Changes") else h.click(
        "Changes", where=rail(h))
    h.settle(0.6)


def scene_settings(s):
    h = s.h
    for section in ("Providers", "Local models", "Appearance", "Phone", "Server", "Git"):
        settings(h, section)
        h.settle(1.2)
        s.cap("settings-" + section.lower().replace(" ", "-"))
        if section == "Providers":
            # The providers there are to connect.
            h.click("Browse providers")
            h.wait("OpenRouter", role=None, timeout=10)
            h.settle(1.0)
            s.cap("settings-providers-browse")
            h.key("Escape")
            h.settle(0.6)
        if section == "Local models":
            # The list of models that fit, further down the page.
            bring(h, "Qwen3.6-35B-A3B", 150)
            s.cap("settings-local-models-list")
    leave_settings(h)


# The notes the webapp project's sessions keep: the text, the session it
# comes from, and whether it is a standing convention.
NOTES = [
    ("Every fix comes with a test in test/, and the tests run with npm test.", "fix", True),
    ("Redirects keep only paths on this site: returnTo is decoded, then checked.", "fix", False),
    ("The editor is on React 19. Don't add a library that still needs 18.", "editor", False),
    ("API calls go through src/api/client.ts, which retries twice before failing.", "editor", False),
]


def scene_memory(s):
    """Settings → Memory, with notes two sessions kept and one of them marked
    as a standing convention."""
    h = s.h
    h.api("PUT", "/harlo/memory", {"enabled": True})
    project_id = h.api("GET", f"/api/session/{s.fix}")["data"]["projectID"]
    kept = lambda: h.api("GET", f"/harlo/notes?projectID={project_id}")["data"]
    for n, (text, source, _) in enumerate(NOTES):
        ask(h, getattr(s, source), f"Keep that for later sessions ({n + 1}).",
            [[("tool", "memory_save " + json.dumps({"content": text, "scope": "project"}))], [("say", "Kept.")]])
        h.until(f"note {n + 1}", lambda: len(kept()) > n, timeout=40)
    for note in kept():
        if any(note["text"] == text and standing for text, _, standing in NOTES):
            h.api("PATCH", f"/harlo/notes/{note['id']}", {"standing": True})
    settings(h, "Memory")
    h.wait_says(NOTES[0][0], timeout=15)
    h.settle(1.2)
    bring(h, "Add note", 150, role="Button")
    s.cap("settings-memory")
    leave_settings(h)


def scene_servers(s):
    """The menu at the top of the sidebar, open on this computer's server and
    the two others Harlo follows."""
    h = s.h
    open_session(h, "Fix the login redirect loop")
    h.click("Location: Local")
    h.wait("gpu-box", role=None, timeout=10)
    s.cap("servers")
    h.key("Escape")
    h.settle(0.5)
    if s.narrow and sidebar_shown(h):
        h.click("Toggle sidebar")
        h.settle(0.6)


SCENES = [("sessions", scene_sessions), ("hero", scene_hero), ("diff", scene_diff), ("settings", scene_settings),
          ("memory", scene_memory), ("servers", scene_servers)]


def sitting(mode, size, only, keep):
    shots = os.path.join(OUT, f"{mode}-{size}")
    os.makedirs(shots, exist_ok=True)
    window = SIZES[size]
    physical = (window[0] * SCALE, window[1] * SCALE)
    # Two other computers are followed, so the sidebar's menu has them. (Their
    # addresses are documentation ones; nothing is contacted until one is chosen.)
    preferences = {"appearance": mode, "dark_theme": THEMES["dark"], "light_theme": THEMES["light"],
                   "computers": ["gpu-box", "buildbox"]}
    # A check of another text size: HARLO_SHOTS_TEXT=larger, with HARLO_SHOTS_OUT
    # naming another folder so the site's pictures stay as they are.
    if os.environ.get("HARLO_SHOTS_TEXT"):
        preferences["text_size"] = os.environ["HARLO_SHOTS_TEXT"]
    h = Harlo(f"site-{mode}-{size}", shots, size=physical, shared=True,
              env={"SLINT_SCALE_FACTOR": str(SCALE)}, preferences=preferences)
    failed = []
    os.mkdir(CODE)
    try:
        h.start()
        # Elements are measured in the window's own points.
        h.size = window
        s = Sitting(h, mode, size)
        for name, scene in SCENES:
            if only and name not in only and name != "sessions":
                continue
            started = time.time()
            try:
                scene(s)
                print(f"    {name} ({time.time() - started:.0f} s)", flush=True)
            except Exception as e:  # a scene that fails leaves the rest to run
                failed.append((name, str(e)))
                print(f"    {name} failed: {e}", flush=True)
                traceback.print_exc(limit=3)
                try:
                    s.cap(f"failed-{name}")
                    for _ in range(3):
                        h.key("Escape")
                except Exception:
                    pass
        if keep:
            print(f"    kept: HARLO_GUI_STATE={h.state_file} python3 tools/gui-drive.py stop", flush=True)
            return failed
    finally:
        if not keep:
            h.stop()
            shutil.rmtree(CODE)
    return failed


# The site's pictures: (file, size, shot, the part of the window in its own
# points or None for all of it, the widths to write or None for the cut's own).
# Each is written dark (`name.webp`) and light (`name-light.webp`).
PANE = (462, 1210)        # Settings' page, wide, with a little of the sheet around its rows
PANE_NARROW = (264, 719)  # and narrow
CHAT_NARROW = (36, 724)   # the conversation in the narrow window, without its empty edges
CUTS = [
    ("desktop-hero", "wide", "hero", None, {"": 1102, "-2x": 2204}),
    # The maximized Changes panel's diff alone.
    ("crop-diff", "wide", "diff-wide", (653, 134, 1440, 410), None),
    # The agent's new file and the question under it.
    ("crop-approval", "wide", "approval", (456, 172, 1256, 708), None),
    # The providers there are to connect: Settings -> Providers -> Browse providers.
    ("crop-providers", "wide", "settings-providers-browse", (PANE[0], 207, PANE[1], 585), None),
    # The front page's feature cards: each opens on the feature itself, without Settings' list
    # of pages. The Models card pairs `crop-providers` with `card-models`, cut to the same size.
    ("card-diff", "wide", "diff-wide", (272, 81, 1440, 445), None),
    ("card-models", "wide", "settings-local-models-list", (PANE[0], 143, PANE[1], 521), None),
    # The sidebar's top with its menu open on the servers Harlo follows.
    ("card-servers", "wide", "servers", (0, 56, 271, 450), None),
    # The whole approval card from the narrow window, for the text's column in its feature card.
    ("card-approval-col", "narrow", "approval", (48, 540, 712, 748), None),
    # On a phone, the approval alone: the question, the command and the answers.
    ("card-approval-narrow", "narrow", "approval", (56, 549, 578, 689), None),
    ("card-memory", "wide", "settings-memory", (PANE[0], 432, PANE[1], 752), None),
    ("card-memory-narrow", "narrow", "settings-memory", (PANE_NARROW[0], 340, PANE_NARROW[1], 698), None),
    ("crop-hero-narrow", "narrow", "chat", (CHAT_NARROW[0], 42, CHAT_NARROW[1], 940), None),
    ("crop-approval-narrow", "narrow", "approval", (CHAT_NARROW[0], 512, CHAT_NARROW[1], 748), None),
    ("crop-diff-narrow", "narrow", "diff", (410, 81, 760, 770), None),
    ("crop-providers-narrow", "narrow", "settings-providers-browse",
     (PANE_NARROW[0], 224, PANE_NARROW[1], 556), None),
]


# The README's pictures: (file, the wide window's shot, the width to write).
# Each is the whole window in a frame like the one the website draws around
# its first picture, since a README has no style sheet to draw one; written
# dark (`name.webp`) and light (`name-light.webp`) into docs/readme, which
# the website doesn't serve.
README_SHOTS = [
    ("hero", "hero", 2204),
    ("diff", "diff-wide", 1800),
    ("approval", "approval", 1800),
    ("models", "settings-local-models-list", 1800),
    ("memory", "settings-memory", 1800),
]
# The frame's colours, from the theme THEMES names for each mode, so the
# title bar belongs to the window under it: the sidebar's background, the
# border, quiet text, and the three dots in its red, yellow and green.
FRAME = {
    "dark": {"bg": "#15171b", "rule": "#343840", "muted": "#a4aab8",
             "lights": ("#f0a8b0", "#f3cc85", "#a6dab4")},
    "light": {"bg": "#f1f0f5", "rule": "#d9d6e1", "muted": "#5d586b",
              "lights": ("#9b4151", "#805518", "#296447")},
}
FRAME_DESIGN = 1102  # the width the website's frame is designed at: its sizes below are for it
FRAME_TITLE = ("Harlo", "·", "Workspace")


def framed(image, mode):
    """`image`, a whole window, in the website's window frame: a title bar
    with three dots and the title, a thin outline and rounded corners, clear
    outside them so it sits on any page."""
    from PIL import Image, ImageChops, ImageDraw, ImageFont

    look = FRAME[mode]
    unit = image.width / FRAME_DESIGN
    bar, radius, line, dot = round(36 * unit), round(14 * unit), max(1, round(unit)), round(9 * unit)
    size = (image.width + 2 * line, bar + line + image.height + line)
    window = Image.new("RGBA", size, look["bg"])
    window.paste(image, (line, bar + line))
    draw = ImageDraw.Draw(window)
    draw.rectangle((0, bar, size[0], bar + line - 1), fill=look["rule"])
    # Round shapes are drawn large and brought down, so their edges are smooth.
    large = Image.new("L", (dot * 4, dot * 4), 0)
    ImageDraw.Draw(large).ellipse((0, 0, dot * 4 - 1, dot * 4 - 1), fill=255)
    round_dot = large.resize((dot, dot), Image.LANCZOS)
    for at, colour in enumerate(look["lights"]):
        left = line + round(14 * unit) + at * round(17 * unit)
        window.paste(Image.new("RGBA", (dot, dot), colour), (left, line + round(13 * unit)), round_dot)
    font = ImageFont.truetype(
        os.path.join(ROOT, "crates", "harlo", "ui", "fonts", "Fredoka-Regular.ttf"), round(13 * unit))
    widths = [draw.textlength(word, font=font) for word in FRAME_TITLE]
    gap = round(8 * unit)
    x = (size[0] - sum(widths) - gap * (len(widths) - 1)) / 2
    for word, width in zip(FRAME_TITLE, widths):
        draw.text((x, line + bar / 2), word, font=font, fill=look["muted"], anchor="lm")
        x += width + gap
    up = 3
    outer = Image.new("L", (size[0] * up, size[1] * up), 0)
    ImageDraw.Draw(outer).rounded_rectangle((0, 0, size[0] * up - 1, size[1] * up - 1), radius * up, fill=255)
    inner = Image.new("L", outer.size, 0)
    ImageDraw.Draw(inner).rounded_rectangle(
        (line * up, line * up, (size[0] - line) * up - 1, (size[1] - line) * up - 1),
        (radius - line) * up, fill=255)
    outline = ImageChops.subtract(outer, inner).resize(size, Image.LANCZOS)
    window.paste(Image.new("RGBA", size, look["rule"]), (0, 0), outline)
    window.putalpha(outer.resize(size, Image.LANCZOS))
    return window


def readme_pictures():
    """Writes docs/readme/*.webp: the README's windows, framed."""
    from PIL import Image

    folder = os.path.join(ROOT, "docs", "readme")
    os.makedirs(folder, exist_ok=True)
    for name, shot, width in README_SHOTS:
        for mode, suffix in (("dark", ""), ("light", "-light")):
            image = Image.open(os.path.join(OUT, f"{mode}-wide", f"{shot}.png")).convert("RGB")
            out = framed(image, mode)
            out = out.resize((width, round(out.height * width / out.width)), Image.LANCZOS)
            path = os.path.join(folder, f"{name}{suffix}.webp")
            out.save(path, "WEBP", quality=84, method=6)
            print(f"{os.path.relpath(path, ROOT)}  {out.width}×{out.height}  {os.path.getsize(path) // 1024} KB")


# The phone app's pictures: the iOS workflow's `screenshots` artifact,
# downloaded into target/ios-shots (`gh run download <run> --name screenshots
# --dir target/ios-shots`), by the name each is written under.
PHONE = os.path.join(ROOT, "target", "ios-shots")
PHONES = {"05-dashboard": "iphone-dashboard"}
PHONE_WIDTH = 660
# The phone's edge around the README's picture, as site/style.css draws it
# (`.phone-stage .phone`: a 6 px edge and 30 px corners on a picture 173 px
# wide), as parts of the picture's width.
PHONE_EDGE = 6 / 173
PHONE_CORNER = 30 / 185
PHONE_EDGE_COLOUR = "#17141d"


def phone_framed(image):
    """`image`, a phone's screen, with the phone's edge around it and round
    corners, clear outside them."""
    from PIL import Image, ImageDraw

    edge = round(image.width * PHONE_EDGE)
    size = (image.width + 2 * edge, image.height + 2 * edge)
    radius = round(size[0] * PHONE_CORNER)
    # Round shapes are drawn large and brought down, so their edges are smooth.
    up = 3
    outer = Image.new("L", (size[0] * up, size[1] * up), 0)
    ImageDraw.Draw(outer).rounded_rectangle((0, 0, size[0] * up - 1, size[1] * up - 1), radius * up, fill=255)
    screen = Image.new("L", outer.size, 0)
    ImageDraw.Draw(screen).rounded_rectangle(
        (edge * up, edge * up, (size[0] - edge) * up - 1, (size[1] - edge) * up - 1),
        (radius - edge) * up, fill=255)
    phone = Image.new("RGBA", size, PHONE_EDGE_COLOUR)
    padded = Image.new("RGBA", size, PHONE_EDGE_COLOUR)
    padded.paste(image, (edge, edge))
    phone.paste(padded, (0, 0), screen.resize(size, Image.LANCZOS))
    phone.putalpha(outer.resize(size, Image.LANCZOS))
    return phone


def cut():
    """Writes site/assets/*.webp and the README's docs/readme/*.webp from the
    pictures in target/site-shots, and the phone's from target/ios-shots when
    they are there."""
    from PIL import Image

    assets = os.path.join(ROOT, "site", "assets")
    for shot, name in PHONES.items():
        for mode, suffix in (("dark", ""), ("light", "-light")):
            source = os.path.join(PHONE, f"{shot}-{mode}.png")
            if not os.path.exists(source):
                print(f"no {os.path.relpath(source, ROOT)}: {name}{suffix}.webp is left as it is")
                continue
            image = Image.open(source).convert("RGB")
            out = image.resize((PHONE_WIDTH, round(image.height * PHONE_WIDTH / image.width)), Image.LANCZOS)
            path = os.path.join(assets, f"{name}{suffix}.webp")
            out.save(path, "WEBP", quality=84, method=6)
            print(f"{os.path.relpath(path, ROOT)}  {out.width}×{out.height}  {os.path.getsize(path) // 1024} KB")
            # The README's, with the phone's edge: it has no style sheet to draw one.
            path = os.path.join(ROOT, "docs", "readme", f"{name}{suffix}.webp")
            os.makedirs(os.path.dirname(path), exist_ok=True)
            framed_phone = phone_framed(out)
            framed_phone.save(path, "WEBP", quality=84, method=6)
            print(f"{os.path.relpath(path, ROOT)}  {framed_phone.width}×{framed_phone.height}  "
                  f"{os.path.getsize(path) // 1024} KB")
    for name, size, shot, part, widths in CUTS:
        for mode, suffix in (("dark", ""), ("light", "-light")):
            source = os.path.join(OUT, f"{mode}-{size}", f"{shot}.png")
            image = Image.open(source).convert("RGB")
            if part:
                image = image.crop(tuple(v * SCALE for v in part))
            for tail, width in (widths or {"": image.width}).items():
                out = image
                if width != image.width:
                    out = image.resize((width, round(image.height * width / image.width)), Image.LANCZOS)
                path = os.path.join(assets, f"{name}{suffix}{tail}.webp")
                out.save(path, "WEBP", quality=84, method=6)
                print(f"{os.path.relpath(path, ROOT)}  {out.width}×{out.height}  "
                      f"{os.path.getsize(path) // 1024} KB")
    readme_pictures()
    link_preview(assets)
    return 0


def link_preview(assets):
    """The picture links to the site show (og.png): the banner, the logo
    among its mascots, on the dark site's black."""
    from PIL import Image

    card = Image.new("RGBA", (1200, 630), (0, 0, 0, 255))
    banner = Image.open(os.path.join(assets, "banner.webp")).convert("RGBA")
    banner = banner.resize((1080, round(banner.height * 1080 / banner.width)), Image.LANCZOS)
    card.alpha_composite(banner, ((card.width - banner.width) // 2, (card.height - banner.height) // 2))
    path = os.path.join(assets, "og.png")
    card.convert("RGB").save(path, "PNG", optimize=True)
    print(f"{os.path.relpath(path, ROOT)}  {card.width}×{card.height}  {os.path.getsize(path) // 1024} KB")


def main():
    args = sys.argv[1:]
    if args[:1] == ["cut"]:
        return cut()
    opts = {"--modes": "dark,light", "--sizes": "wide,narrow", "--only": ""}
    keep = False
    while args:
        a = args.pop(0)
        if a in opts:
            opts[a] = args.pop(0)
        elif a == "--keep":
            keep = True
        else:
            print(__doc__)
            return 0 if a in ("-h", "--help") else 2
    only = [x for x in opts["--only"].split(",") if x]
    failed = []
    for mode in opts["--modes"].split(","):
        for size in opts["--sizes"].split(","):
            print(f"  {mode}, {size}", flush=True)
            failed += [(f"{mode}-{size}", *f) for f in sitting(mode, size, only, keep)]
    for mode, name, why in failed:
        print(f"not taken: {mode} {name}: {why}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
