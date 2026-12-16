"""Harlo's screenshot gallery: every view a person sees while using Harlo,
taken in the real window, for design critiques.

    python3 -I tools/verify/gallery.py [label] [--modes dark,light]
                                       [--sizes wide,narrow] [--only scene,…]

HARLO_GALLERY_THEMES=harlo-dark,harlo-light takes them in those themes.

Each mode and size gets its own Harlo, in its own sandbox (the scripted
model, a scratch HOME, attached as to the shared server), which walks
through the scenes below: the start screen and setup guide, a session with
every kind of card, the menus, each panel, the terminal and editor, every
Settings section, the pages, phone pairing and schedules, subagents and
worktrees.

The pictures go to .impeccable/critique/shots/<date>-<label>/<mode>-<size>/
(local-only), with INDEX.md listing each picture and what it shows, and
index.html to browse them. Nothing is sent anywhere: the critique itself is
run by hand, with these pictures and PRODUCT.md and DESIGN.md as context.
"""

import base64
import datetime
import html
import json
import os
import re
import subprocess
import sys
import time
import traceback
import urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path[:0] = [HERE, os.path.join(HERE, "scenarios")]

from driver import Failed, Harlo  # noqa: E402
from _common import close_sheet, composer, open_project_session, send, settings  # noqa: E402

SIZES = {"wide": (1588, 947), "narrow": (1000, 760)}
MODES = ("dark", "light")

# The themes the pictures are taken in, where HARLO_GALLERY_THEMES names
# them as "dark-id,light-id"; Harlo's starting themes otherwise.
THEMES = dict(zip(("dark_theme", "light_theme"),
                  filter(None, os.environ.get("HARLO_GALLERY_THEMES", "").split(","))))

SECTIONS = ["General", "Appearance", "Notifications", "Shortcuts", "Voice", "Browser", "About",
            "Projects", "Git", "Schedules", "Providers", "Models", "Local models",
            "Agents", "Tools for agents", "Memory", "Experimental", "MCP", "Skills", "Plugins",
            "Server", "Phone"]

# A reply with every kind of Markdown block the transcript draws.
MARKDOWN = (
    "# Release notes\n\nThe **0.4** release brings *steering* and the `/` menu. "
    "See [the changelog](https://example.com).\n\n## What changed\n\n"
    "- Queued messages can be steered\n- The composer offers commands\n  - and files after @\n\n"
    "1. Bump the version\n2. Tag the release\n\n"
    "```rust\nfn main() {\n    println!(\"Hello, Harlo\");\n}\n```\n\n"
    "| Step | Status |\n|------|--------|\n| Build | done |\n| Tests | 405 passed |\n\n"
    "> Keep the changelog in plain words.\n\n---\n\nThat's everything for this release."
)


def counted(e):
    """Whether `e` is the line counting a turn's steps, such as "2 steps · 4 s"."""
    return re.match(r"\d+ steps?( ·|$)", e.label)


def ask(h, prompt, steps):
    """Sends `prompt` as a person would type it, with the scripted model's
    answer kept for it in the sandbox: `steps`, each a list of
    (word, text) parts (see tools/fake-model.py)."""
    path = os.path.join(h.info["sandbox"], "scripts.json")
    try:
        with open(path) as f:
            scripts = json.load(f)
    except (OSError, ValueError):
        scripts = {}
    scripts[prompt] = [[list(part) for part in step] for step in steps]
    with open(path, "w") as f:
        json.dump(scripts, f)
    send(h, prompt)


class Gallery:
    """One sitting: a Harlo in one mode and size, and what it has taken."""

    def __init__(self, h, folder):
        self.h = h
        self.folder = folder
        self.taken = []
        self.scene = ""

    def cap(self, name, what):
        """Takes a picture of the window now, saying what it shows."""
        # Letters, digits and dashes only, so the files travel anywhere.
        name = re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")
        path = self.h.shot(f"{self.scene}-{name}")
        self.taken.append({"scene": self.scene, "file": os.path.relpath(path, self.folder),
                           "what": what})

    def rail(self, e):
        """Whether an element is on the tools row, or the footer: not in the
        sidebar, a tab or the content."""
        return (40 < e.y < 85 and e.x > 60) or e.y > self.h.size[1] - 45

    def recover(self):
        for _ in range(3):
            self.h.key("Escape")
        self.h.settle(0.5)


# ---- the scenes ---------------------------------------------------------------
# Each takes the sitting and leaves the window much as it found it.


def scene_home(g):
    h = g.h
    g.cap("empty", "The start screen with no sessions yet: the composer, folder and model chips")
    for title in ("Fix the login redirect", "Write the release notes", "Tidy the settings page"):
        created = h.api("POST", "/api/session", {"location": {"directory": h.project}})["data"]
        h.api("PATCH", f"/api/session/{created['id']}", {"title": title})
    h.wait("Write the release notes", timeout=15)
    h.settle(1)
    g.cap("sidebar", "The start screen with a project and three sessions in the sidebar")
    # A footer button's name, after the pointer rests on it.
    h.hover("Usage", role="Button")
    h.settle(0.8)
    g.cap("footer-tip", "The pointer resting on a footer button: its name over it")
    h.hover("Settings", role="Button")
    h.settle(0.8)
    g.cap("footer-tip-keys", "A footer button's name with the keys that do the same")
    h.hover("New session", role="Button")
    h.settle(0.3)


def scene_chat(g):
    h = g.h
    open_project_session(h, title="Release notes")
    ask(h, "Write the release notes for 0.4, with the steps and where the build is.",
        [[("think", "Looking at what the release needs: the changelog, the version and a tag."),
          ("say", MARKDOWN)]])
    h.wait_says("everything for this release", timeout=40)
    h.settle(1)
    # The end and the top are one frame when the whole answer fits.
    asked = h.find("Write the release notes for 0.4, with the steps and where the build is.")
    if not (asked and h.visible(asked[0])):
        g.cap("markdown-end", "The end of an answer: code, a table, a quote and a rule")
        for _ in range(4):
            h.scroll("Timeline", 300)
        h.settle(0.8)
    g.cap("markdown", "The prompt, the thought, and the answer's headings, emphasis, link and lists")
    todos = {"todos": [{"content": "Bump the version", "status": "completed", "priority": "high"},
                       {"content": "Tag the release", "status": "in_progress", "priority": "high"},
                       {"content": "Post the notes", "status": "pending", "priority": "medium"}]}
    ask(h, "Look at the text files, mark the first one edited, and plan the rest of the release.",
        [[("tool", 'glob {"pattern":"*.txt"}')], [("tool", 'read {"path":"a.txt"}')],
         [("tool", 'read {"path":"b.txt"}')],
         [("tool", 'edit {"path":"a.txt","oldString":"alpha","newString":"alpha, edited"}')],
         [("tool", "todowrite " + json.dumps(todos))],
         [("say", "Edited a.txt and planned the rest.")]])
    h.wait_says("planned the rest", timeout=40)
    h.settle(1)
    g.cap("tools", "What a turn changed and its steps counted under the answer, and a todo list")
    summary = h.find(None, role="Button", where=counted)
    if summary:
        h.click(summary[0].label)
        h.settle(0.8)
        g.cap("tools-open", "The steps opened: what was done, and to what")
        h.click(summary[0].label)
    # An icon button's name, over it, and a prompt mark's, beside it.
    h.hover("Permissions", role="Button")
    h.settle(0.8)
    g.cap("composer-tip", "The pointer resting on the composer's shield: its name and mode above it")
    marks = h.find(None, role="Button", where=lambda e: e.label.startswith("Prompt 1 of"))
    if marks:
        h.hover(marks[0].label, role="Button")
        h.settle(0.6)
        g.cap("prompt-mark-tip", "The pointer on a prompt mark: its number and first words")
    h.hover("New session", role="Button")
    h.settle(0.3)
    prompt = h.find(None, role="Groupbox")
    if prompt:
        h.hover(prompt[-1].label, role="Groupbox")
        h.settle(0.6)
        g.cap("prompt-hover", "A prompt under the pointer, with its Fork and Undo buttons")
        if h.find("Undo", role="Button"):
            h.click("Undo")
            h.settle(0.8)
            g.cap("undo-card", "A staged undo: files back, Cancel undo or Undo")
            h.click("Cancel undo")
            h.settle(0.5)


def scene_pictures(g):
    """A pasted picture in the composer, thumbnails under the prompt and the
    tool that read a picture, the viewer and the session's grid."""
    h = g.h
    with_sidebar(h)
    shots = os.path.join(ROOT, ".impeccable", "critique", "shots")
    pasted = os.path.join(ROOT, "packaging", "app-store", "en-US", "screenshots", "03-approval.png")
    for root, _, files in os.walk(shots):
        found = [f for f in files if f.endswith("home-empty.png")]
        if found:
            pasted = os.path.join(root, found[0])
            break
    plot = os.path.join(h.project, "plot.png")
    with open(os.path.join(ROOT, "packaging", "app-store", "en-US", "screenshots",
                           "07-changes.png"), "rb") as src, open(plot, "wb") as dst:
        dst.write(src.read())
    open_project_session(h, title="Pictures")
    h.gui("clip-image", pasted)
    h.click(None, role="TextInput", where=composer)
    h.key("ctrl+v")
    h.wait("Open pasted-image-1.png", role="Button", timeout=15)
    h.settle(0.8)
    g.cap("pasted", "A pasted picture in the composer, as a thumbnail")
    ask(h, "Here's the empty screen. Read plot.png too and tell me what you see.",
        [[("tool", 'read {"path":"plot.png"}')],
         [("say", "Both pictures came through: the empty start screen and a penguin.")]])
    h.wait_says("Both pictures came through", timeout=40)
    h.settle(1.2)
    g.cap("thumbnails", "Thumbnails under the prompt and under the read that returned a picture")
    h.click("Open pasted-image-1.png", role="Button")
    h.wait("Picture viewer", role="Groupbox", timeout=10)
    h.settle(1)
    g.cap("viewer", "The viewer: who sent it, its size, zoom, 1:1, fit, turn, folder, close")
    h.click("Zoom in", role="Button")
    h.click("Zoom in", role="Button")
    h.settle(0.6)
    g.cap("viewer-zoomed", "The viewer zoomed in past the fit")
    h.key("Escape")
    h.settle(0.5)
    h.click("Pictures", role="Button")
    h.settle(1)
    g.cap("grid", "Every picture in the session, each saying who sent it")
    h.key("Escape")
    h.settle(0.5)


def scene_approval(g):
    h = g.h
    open_project_session(h, title="Run the tests")
    ask(h, "Run the test suite.",
        [[("tool", 'shell {"command":"cargo test --workspace","description":"Run the tests"}')],
         [("say", "Tests ran.")]])
    h.wait("Allow once", role="Button", timeout=30)
    h.settle(0.8)
    g.cap("waiting", "A command waiting for approval: Allow once, Always allow, Deny, Deny with a reason")
    h.click("Deny with a reason…")
    h.settle(0.6)
    g.cap("reason", "Denying with a reason: the field for what to do instead")
    h.key("Escape")
    h.click("Deny")
    h.settle(1)


def scene_question(g):
    h = g.h
    open_project_session(h, title="Pick a colour")
    question = {"questions": [
        {"question": "Which colour should the accent be?", "header": "Accent",
         "options": [{"label": "Blue", "description": "calm, the default"},
                     {"label": "Green", "description": "fresh"},
                     {"label": "Orange", "description": "warm"}]},
        {"question": "Which extras?", "header": "Extras", "multiple": True,
         "options": [{"label": "Tests", "description": ""}, {"label": "Docs", "description": ""}]}]}
    ask(h, "Ask me what accent colour I'd like.",
        [[("tool", "question " + json.dumps(question))], [("say", "Thanks, Blue it is.")]])
    h.wait("Which colour should the accent be?", timeout=30)
    h.settle(0.8)
    g.cap("waiting", "A question card with options, and a second question choosing several")
    h.click("Blue")
    h.settle(0.4)
    g.cap("chosen", "The question card with an option chosen")
    if h.find("Send answer", role="Button"):
        h.click("Send answer")
    h.settle(1)


def scene_busy(g):
    h = g.h
    open_project_session(h, title="Long answer")
    ask(h, "Explain how the transcript stays readable, section by section.",
        [[("think", "planning a long answer"), ("pace", "120"), ("long", "8")]])
    h.wait("Stop", role="Button", timeout=20)
    h.settle(1.5)
    g.cap("streaming", "An answer streaming in, the session marked working")
    send(h, "And then update the changelog")
    h.settle(0.8)
    g.cap("queued", "A message queued while the session works, with Steer and cancel")
    h.click("Stop")
    h.settle(1.5)
    g.cap("stopped", "The run stopped")


def scene_states(g):
    """A long session with many kinds of tool call, a run that ends in the
    provider's error, and the session summarized."""
    h = g.h
    with_sidebar(h)
    open_project_session(h, title="Parser refactor")
    parser = "\n".join(f"fn rule_{n}(input: &str) -> Option<Token> {{ None }}" for n in range(1, 13))
    edited = parser.replace("{ None }", "{ lex(input) }", 4)
    todos = {"todos": [{"content": "Split the lexer out", "status": "completed", "priority": "high"},
                       {"content": "Give every rule a test", "status": "in_progress", "priority": "high"},
                       {"content": "Update the docs", "status": "pending", "priority": "low"}]}
    ask(h, "Refactor the parser: split out the lexer and make every rule use it.",
        [[("think", "First, where the rules live and what calls them."),
          ("tool", 'glob {"pattern":"**/*.txt"}')],
         [("tool", 'grep {"pattern":"alpha"}')],
         [("tool", 'read {"path":"a.txt"}')],
         [("tool", 'read {"path":"b.txt"}')],
         [("tool", "write " + json.dumps({"path": "src/parser.rs", "content": parser}))],
         [("tool", "edit " + json.dumps({"path": "src/parser.rs", "oldString": parser,
                                         "newString": edited}))],
         [("tool", 'read {"path":"src/lexer.rs"}')],
         [("tool", "todowrite " + json.dumps(todos))],
         [("say", "Split the lexer out of the parser. The first four rules now call `lex`; "
                  "the rest keep their stubs until each has a test.\n\n"
                  "## What changed\n\n- `src/parser.rs` holds the rules\n"
                  "- `lex` turns input into tokens\n- `src/lexer.rs` doesn't exist yet, "
                  "so the read failed; I'll create it next.\n\n"
                  "```rust\nfn rule_1(input: &str) -> Option<Token> { lex(input) }\n```")]])
    h.wait_says("create it next", timeout=60)
    h.settle(1)
    g.cap("long-end", "A long run's end: the answer, the file it changed and the todo strip")
    summary = h.find(None, role="Button", where=counted)
    if summary:
        h.click(summary[-1].label)
        h.settle(0.8)
        g.cap("long-tools", "The run's steps opened: search, reads, a new file, an edit, a failed read")
        for _ in range(3):
            h.scroll("Timeline", 250)
        h.settle(0.6)
        g.cap("long-tools-edit", "Further down the opened steps")
        h.click(summary[-1].label)
        h.settle(0.5)
    h.click(None, role="TextInput", where=composer)
    h.type("/compact")
    h.settle(0.6)
    # The first Enter picks the command from the menu, the second sends it.
    h.key("Return")
    h.settle(0.6)
    h.key("Return")
    h.settle(6)
    g.cap("summarized", "The session after /compact: the summary in the transcript")
    ask(h, "Now create the lexer and run its tests.",
        [[("tool", 'read {"path":"src/lexer.rs"}')],
         [("fail", "400 The model's provider refused the request: the context is too long.")]])
    h.settle(6)
    g.cap("failed-run", "A run that ended in the provider's error, and how it says so")


def scene_menus(g):
    h = g.h
    open_project_session(h, title="Menus")
    h.click(None, role="TextInput", where=composer)
    h.type("/")
    h.wait("/compact", timeout=10)
    g.cap("slash", "The / menu: commands and skills over the composer")
    h.key("Escape")
    h.key("ctrl+a", "BackSpace")
    h.type("@")
    h.wait("@a.txt", timeout=10)
    g.cap("at", "The @ menu: files to mention")
    h.key("Escape")
    h.key("ctrl+a", "BackSpace")
    for chip, what in (("Build", "The agent menu"), ("Effort: default", "The effort (model variant) menu"),
                       ("Fake Coder", "The model menu, with its filter"),
                       ("Permissions", "The permissions (shield) menu")):
        found = h.find(chip, role="Button", where=lambda e: e.y > h.size[1] - 120)
        if not found:
            continue
        h.click(chip, where=lambda e: e.y > h.size[1] - 120)
        h.settle(0.8)
        g.cap(chip.lower().replace(" ", "-"), what)
        h.key("Escape")
        h.settle(0.4)
    # A mode other than the agent's own is named beside the shield.
    foot = lambda e: e.y > h.size[1] - 120
    if h.find("Permissions", role="Button", where=foot):
        h.click("Permissions", where=foot)
        h.settle(0.5)
        h.click("Don't ask")
        h.wait_says("Don't ask", timeout=10)
        h.settle(0.5)
        g.cap("dont-ask", "Don't ask chosen: the mode is named beside the shield")
        h.click("Permissions", where=foot)
        h.settle(0.5)
        h.click("Agent's own rules")
        h.settle(0.5)


def long_change(h):
    """Commits a long workflow file to the sandbox's project, then changes
    lines near its top, a run of fifty and some far down, so Changes has
    long lines, more lines than it shows and three-digit numbers."""
    lines = [f"# step {n}: build, test and package the release for every platform we ship to" for n in range(1, 241)]
    h.file("release.yml", "\n".join(lines) + "\n")
    numbers = [f"entry {n}" for n in range(1, 10501)]
    h.file("numbers.txt", "\n".join(numbers) + "\n")
    git = ["git", "-C", h.project, "-c", "user.name=Gallery", "-c", "user.email=gallery@example.com",
           "-c", "commit.gpgsign=false"]
    env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
    subprocess.run(git + ["add", "release.yml", "numbers.txt"], check=True, env=env)
    subprocess.run(git + ["commit", "-q", "-m", "A long workflow"], check=True, env=env)
    lines[1] = "# step 2: build on the oldest supported system so the binary runs everywhere it can"
    lines[2] = "# step 3: test the packages on a clean machine before anything is published"
    lines[118] = "  QT_VERSION: removed"
    lines[205] = "# step 206: sign the update manifest that the app reads to offer updates"
    for n in range(20, 70):
        lines[n] = f"# step {n + 1}: run the platform's packaging tool, then check every file it wrote is signed"
    del lines[150:153]
    h.file("release.yml", "\n".join(lines) + "\n")
    numbers[10230:10233] = ["entry 10231, changed", "entry 10232, changed", "entry 10233, changed"]
    h.file("numbers.txt", "\n".join(numbers) + "\n")


def scene_panels(g):
    h = g.h
    long_change(h)
    # The chat's session: it has an edit, todos and context to show.
    h.click("Release notes", role=None, where=lambda e: e.y < 34)
    h.wait(None, role="Text", where=lambda e: e.y < 180 and e.label == "Release notes" and e.y > 80,
           timeout=10)
    h.settle(1)
    for panel, what in (("Context", "The Context panel: how full the context window is, usage and files"),
                        ("Todos", "The Todos panel: the session's todo list"),
                        ("Changes", "The Changes panel: this session's and uncommitted changes"),
                        ("Files", "The Files panel: the project's tree"),
                        ("Notes", "The Notes panel: the project's note")):
        h.click(panel, where=g.rail)
        h.settle(1)
        if panel == "Changes" and h.find("a.txt"):
            g.cap("changes", what)
            h.click("a.txt", role=None, where=lambda e: e.x > h.size[0] / 2 and e.role != "Tab")
            h.settle(0.8)
            g.cap("changes-diff", "The Changes panel with a file's diff open")
            h.click("Refresh", role="Button", where=lambda e: e.x > h.size[0] / 2)
            # The files not yet committed, behind the panel's switch.
            h.click("Uncommitted", role="Button")
            h.wait("release.yml", role=None, where=lambda e: e.x > h.size[0] / 2, timeout=10)
            g.cap("changes-uncommitted", "The Changes panel's uncommitted files, with the commit foot")
            h.click("release.yml", role=None, where=lambda e: e.x > h.size[0] / 2 and e.role != "Tab")
            h.settle(0.8)
            g.cap("changes-long", "A long file's changes: only the changed lines, long ones wrapped")
            h.click(None, role=None, where=lambda e: (e.label or "").endswith(" more lines"))
            h.settle(1.2)
            g.cap("changes-more", "More lines open the whole diff in the maximized panel")
            h.key("Escape")
            h.settle(0.8)
            h.click("release.yml", role=None, where=lambda e: e.x > h.size[0] / 2 and e.role != "Tab")
            h.click("numbers.txt", role=None, where=lambda e: e.x > h.size[0] / 2 and e.role != "Tab")
            h.settle(0.8)
            h.hover("Comment on line 10232", role="Button")
            h.settle(0.6)
            g.cap("changes-numbers", "Five-digit line numbers fit, and the comment button covers one exactly")
            continue
        if panel == "Notes":
            h.fill("Note", "Release checklist\n- [x] bump the version\n- [ ] tag the release\n- [ ] post the notes\n")
            h.settle(1)
        g.cap(panel.lower(), what)
    if h.find("Maximize", role="Button"):
        h.click("Maximize")
        h.settle(1)
        g.cap("maximized", "A panel maximized over the session")
        h.key("Escape")
        h.settle(0.8)
    h.click("Notes", where=g.rail)
    h.settle(0.8)
    h.click("Toggle sidebar")
    h.settle(0.8)
    g.cap("no-sidebar", "The session with the sidebar hidden")
    h.click("Toggle sidebar")
    h.settle(0.5)


def scene_terminal(g):
    h = g.h
    h.click("Terminal", where=g.rail)
    h.settle(1.5)
    h.type("ls -la && git --no-pager log --oneline --stat\n")
    h.settle(1.5)
    g.cap("open", "The terminal under the session, with a command's output")
    if h.find("New terminal", role="Button"):
        h.click("New terminal")
        h.settle(1)
        g.cap("tabs", "Two terminal tabs")
    if h.find("Hide terminals", role="Button"):
        h.click("Hide terminals")
        h.settle(0.6)


def scene_editor(g):
    h = g.h
    h.file("src/main.rs", "use std::env;\n\n/// Says hello.\nfn main() {\n    let name = env::args().nth(1)"
                          ".unwrap_or_else(|| \"Harlo\".into());\n    println!(\"Hello, {name}\");\n}\n")
    h.click("Files", where=g.rail)
    h.settle(1)
    if h.find("src"):
        h.click("src", role=None, where=lambda e: e.x > h.size[0] / 2)
        h.settle(0.6)
    h.click("main.rs", role=None, where=lambda e: e.x > h.size[0] / 2)
    h.wait(None, role="TextInput", where=lambda e: e.role == "TextInput" and "main.rs" in e.label, timeout=15)
    h.settle(1)
    g.cap("open", "A file open in the editor tab, beside the Files panel")
    h.fill(None, "use std::env;\n\nfn main() {}\n",
           where=lambda e: e.role == "TextInput" and "main.rs" in e.label)
    h.settle(0.6)
    g.cap("unsaved", "The editor with unsaved changes")
    h.key("ctrl+s")
    h.settle(0.8)


def scene_settings(g):
    h = g.h
    for section in SECTIONS:
        settings(h, section)
        h.settle(0.8)
        g.cap(section.lower().replace(" ", "-"), f"Settings → {section}")
    settings(h, "About")
    h.click("Licence: Colour themes")
    h.settle(0.6)
    g.cap("about-licence", "Settings → About with the colour themes' licence shown")
    h.click("Hide licence: Colour themes")
    # The pages under the sections' own, each by its row.
    for section, row, name, back, what in [
        ("Appearance", "Browse themes", "theme-library", "Appearance", "the Theme library"),
        ("Notifications", "Run finished", "event", "Notifications", "one event's page"),
        ("Notifications", "Quiet hours", "quiet-hours", "Notifications", "quiet hours"),
        ("Shortcuts", "Without a mouse", "keyboard-navigation", "Shortcuts", "keyboard navigation"),
        ("Shortcuts", "Session, editor and terminal", "session-shortcuts", "Shortcuts",
         "the session's shortcuts"),
        ("Git", "Accounts", "git-hosting", "Git", "Git hosting"),
        ("Agents", "Saved approvals", "saved-approvals", "Agents", "saved approvals"),
    ]:
        settings(h, section)
        h.settle(0.5)
        if not h.find(row, role="Button"):
            g.skip(name, f"no {row} row on {section}") if hasattr(g, "skip") else None
            continue
        h.click(row, role="Button")
        h.wait(f"Back to {back}", role="Button", timeout=10)
        h.settle(0.6)
        g.cap(name, f"Settings → {section}: {what}")
        if name == "event":
            h.click("Change")
            h.settle(0.8)
            g.cap("sound-menu", "Settings → Notifications: an event's sound menu")
            h.key("Escape")
            h.settle(0.4)
        h.click(f"Back to {back}", role="Button")
        h.settle(0.3)
    settings(h, "Appearance")
    h.fill("Search settings", "theme")
    h.settle(0.6)
    g.cap("search", "Settings searched for “theme”")
    h.fill("Search settings", "")
    close_sheet(h)


def scene_providers(g):
    """Settings → Providers: the short list and the pages under it."""
    h = g.h
    settings(h, "Providers")
    h.settle(0.8)
    g.cap("list", "Settings → Providers: what's connected, and the ways on")
    for button, name, what in [
            ("Browse providers", "directory", "The providers to connect"),
            ("Plan and provider limits", "usage", "What the connected accounts tell of their limits")]:
        h.click(button)
        h.settle(0.8)
        g.cap(name, f"Settings → Providers: {what}")
        h.click("Back to Providers")
        h.settle(0.5)
    h.click("Browse providers")
    h.click("Connect: Claude plan (Pro or Max)")
    h.settle(0.8)
    g.cap("claude", "Settings → Providers: a Claude plan, from the providers to connect")
    h.click("Back to Providers")
    for name in ("OpenAI", "Anthropic", "OpenRouter"):
        h.click(f"Connect: {name}")
        h.settle(0.8)
        g.cap(f"connect-{name.lower()}", f"Settings → Providers: connecting {name}")
        if name == "OpenAI":
            h.click("Sign-in method: API key")
            h.settle(0.6)
            g.cap("connect-openai-key", "Settings → Providers: connecting OpenAI with a key")
        h.click("Back to Providers")
        h.settle(0.4)
    close_sheet(h)


def scene_fonts(g):
    """The font menus, and the window in a font of the computer's."""
    h = g.h
    settings(h, "Appearance")
    h.fill("Search settings", "font")
    h.settle(0.6)
    h.click("Change")
    h.settle(1.5)
    g.cap("font-menu", "Settings → Appearance: the interface font menu")
    h.fill("Filter fonts", "Adwaita Sans")
    h.settle(0.5)
    h.key("Return")
    h.settle(0.8)
    h.click("Change", index=1)
    h.settle(1.0)
    g.cap("code-font-menu", "The code font menu lists monospaced fonts, with the interface in Adwaita Sans")
    h.fill("Filter fonts", "Adwaita Mono")
    h.key("Return")
    h.fill("Search settings", "")
    h.settle(0.6)
    g.cap("adwaita", "Settings → Appearance in Adwaita Sans")
    close_sheet(h)
    h.click("Terminal", where=g.rail)
    h.settle(1.5)
    h.type("ls -la\n")
    h.settle(1.2)
    g.cap("adwaita-terminal", "The terminal in Adwaita Mono")
    h.click("Terminal", where=g.rail)
    h.settle(0.6)
    settings(h, "Appearance")
    h.fill("Search settings", "font")
    h.click("Change")
    h.settle(0.6)
    h.fill("Filter fonts", "Inter")
    h.key("Return")
    h.click("Change", index=1)
    h.fill("Filter fonts", "JetBrains")
    h.key("Return")
    h.fill("Search settings", "")
    close_sheet(h)


def scene_pages(g):
    h = g.h
    left = lambda e: e.y > h.size[1] - 45
    h.click("Keyboard shortcuts", where=left)
    h.settle(1)
    g.cap("shortcuts", "The keyboard shortcuts page")
    h.key("Escape")
    h.click("Stats", where=left)
    h.settle(1.5)
    g.cap("stats", "The stats page")
    h.key("Escape")
    h.settle(0.5)


def scene_phone(g):
    h = g.h
    settings(h, "Phone")
    h.click("Phone access", role="Checkbox")
    h.wait_says("Listening", timeout=15)
    h.click("Show a code")
    h.wait("Pairing QR code", timeout=10)
    h.settle(0.6)
    g.cap("pairing", "Settings → Phone: access on and a pairing QR code")
    h.click("Phone access", role="Checkbox")
    h.settle(0.5)

    # A phone saved as paired, where the server keeps them: the footer's
    # phone button pauses notifications.
    folder = os.path.join(h.info["sandbox"], "state", "harlo", "phone")
    os.makedirs(folder, exist_ok=True)
    devices = os.path.join(folder, "devices.json")
    key = base64.b64encode(os.urandom(32)).decode()
    with open(devices, "w") as f:
        json.dump({"devices": [{"id": "gallery", "name": "Test phone", "publicKey": key,
                                "pairedAt": int(time.time()) - 86400,
                                "lastSeen": int(time.time()) - 7200}]}, f)
    h.click("Phone access", role="Checkbox")
    h.wait("Phone notifications", role="Button", timeout=15)
    h.key("Escape")
    h.settle(0.5)
    h.hover("Phone notifications", role="Button")
    h.settle(0.9)
    g.cap("phone-on", "The footer's phone button with a phone paired: notifications on")
    h.click("Phone notifications", role="Button")
    h.hover("Toggle sidebar", role="Button")
    h.settle(0.3)
    h.hover("Phone notifications", role="Button")
    h.settle(0.9)
    g.cap("phone-paused", "Phone notifications paused: the amber pause mark and what a click does")
    h.click("Phone notifications", role="Button")
    settings(h, "Phone")
    h.click("Phone access", role="Checkbox")
    h.settle(0.5)
    os.remove(devices)
    g.recover()


def scene_schedules(g):
    h = g.h
    settings(h, "Schedules")
    if not h.find("New schedule"):
        h.click("Allow schedules", role="Checkbox")
    h.wait("New schedule", timeout=15)
    h.click("New schedule")
    h.fill("Name", "Morning build check", where=lambda e: e.role == "TextInput")
    h.click("Runs: Every")
    h.fill("Time", "1 day")
    h.fill("Prompt", "Check that the build and tests pass, and say what broke.")
    h.settle(0.6)
    g.cap("form", "A new schedule's form")
    h.click("Create schedule")
    h.wait_gone("Create schedule", role="Button", timeout=15)
    h.wait("Morning build check", where=lambda e: e.x > h.size[0] * 0.3 and e.role != "TextInput",
           timeout=15)
    h.settle(0.6)
    g.cap("detail", "A schedule just made: when it runs, what it sends, its runs, Pause and Delete")
    h.click("Back to Schedules")
    h.wait("New schedule", timeout=10)
    h.settle(0.6)
    g.cap("list", "The schedules list")
    h.click("New schedule")
    h.fill("Name", "Disk check", where=lambda e: e.role == "TextInput")
    h.click("Runs: Every")
    h.fill("Time", "1 hour")
    h.click("Does: A shell command")
    h.fill("Command", "df -h .")
    h.settle(0.6)
    g.cap("shell-form", "A schedule that runs a shell command, in a session of its own")
    h.click("Create schedule")
    h.wait_gone("Create schedule", role="Button", timeout=15)
    h.wait("Disk check", where=lambda e: e.x > h.size[0] * 0.3 and e.role != "TextInput",
           timeout=15)
    h.settle(0.6)
    g.cap("shell-detail", "A shell command's schedule: what it runs and the session that allows it")
    g.recover()


def scene_long_list(g):
    """Enough sessions that the sidebar scrolls: its thin bar at rest and
    under the pointer."""
    h = g.h
    with_sidebar(h)
    for n in range(1, 31):
        created = h.api("POST", "/api/session", {"location": {"directory": h.project}})["data"]
        h.api("PATCH", f"/api/session/{created['id']}", {"title": f"Session number {n}"})
    h.wait("Session number 30", timeout=20)
    h.settle(1)
    shown = h.find(None, role=None, where=lambda e: e.x < 340 and e.label.startswith("Show ") and e.label.endswith(" more"))
    if shown:
        h.click(shown[0].label, role=None, where=lambda e: e.x < 340)
        h.settle(0.8)
    g.cap("sessions", "A long session list: the sidebar's thin scrollbar, no track")
    h.hover("Session number 30", role=None, where=lambda e: e.x < 340)
    h.settle(0.6)
    g.cap("sessions-hover", "The sidebar's scrollbar with the pointer over the list")


def scene_window(g):
    h = g.h
    h.restart()
    h.settle(2)
    g.cap("reopened", "After a restart: the tabs and panels that were open")


def with_sidebar(h):
    """Closes an open side panel and shows the sidebar: at narrow widths a
    panel takes the sidebar's room."""
    panel = h.find(None, role="Button", where=lambda e: e.label.startswith("Close ")
                   and e.y < 40 and e.x > h.size[0] / 2)
    if panel:
        h.click(panel[0].label, role="Button")
        h.settle(0.6)
    if not h.find("New session", role="Button", where=lambda e: e.x < 340):
        h.click("Toggle sidebar")
        h.settle(0.6)


def scene_worktrees(g):
    """A worktree made from Settings → Projects, its row in the sidebar,
    and a session in it, among the project's."""
    h = g.h
    with_sidebar(h)
    settings(h, "Projects")
    h.settle(0.6)
    h.press("project", where=lambda e: e.x > h.size[0] / 4)
    h.wait("Worktrees", role=None, timeout=10)
    h.fill("New", "fix-tabs", where=lambda e: e.x > h.size[0] / 4)
    h.press("Make New")
    h.wait("fix-tabs", role=None, where=lambda e: e.x > h.size[0] / 4 and e.role != "TextInput",
           timeout=90)
    h.settle(1)
    for _ in range(3):
        h.scroll("Worktrees", -300)
    h.settle(0.6)
    g.cap("settings", "Settings → Projects: the project's worktree, Make for another, and its setup command")
    h.press("Close")
    h.wait_gone("Search settings", role="TextInput")
    # A session in the worktree, made through the server and titled, as the
    # other scenes give theirs: the scripted model names none.
    projects = h.api("GET", "/api/project")
    projects = projects.get("data", projects) if isinstance(projects, dict) else projects
    project = next(p["id"] for p in projects if p.get("canonical") == h.project)
    folders = h.api("GET", "/api/worktree?projectID=" + urllib.parse.quote(project, safe=""))
    folders = folders.get("data", folders) if isinstance(folders, dict) else folders
    tree = next(f["directory"] for f in folders if f["directory"].endswith("fix-tabs"))
    created = h.api("POST", "/api/session", {"location": {"directory": tree}})["data"]
    h.api("PATCH", f"/api/session/{created['id']}", {"title": "Tab order"})
    h.wait("Tab order", role=None, where=lambda e: e.x < 340, timeout=15)
    h.settle(0.8)
    g.cap("sidebar", "The sidebar: the worktree's session among its project's")
    h.click("Tab order", role=None, where=lambda e: e.x < 340)
    h.wait(None, role="TextInput", where=composer, timeout=15)
    ask(h, "Fix the tab order in the settings dialog.",
        [[("tool", 'glob {"pattern":"*.txt"}')],
         [("say", "Fixed the tab order on the **fix-tabs** branch; the main checkout is untouched.")]])
    h.wait_says("main checkout is untouched", timeout=40)
    h.settle(1)
    g.cap("session", "A session working in the worktree: the header names the worktree and its branch")


# What the explorer is asked, and what it does: a search, a read, then a
# slow report, so it can be seen at work.
SUBAGENT_TASK = "Find where the tests live and what they cover."
SUBAGENT_REPORT = (
    "The tests live next to the code they cover. **a.txt** is checked by the first "
    "group and **b.txt** by the second; nothing covers the release script yet, so "
    "that is the gap to fill before tagging."
)


def scene_subagents(g):
    """Work handed to a subagent: its card while it works, its report, its
    own session and the way back."""
    h = g.h
    with_sidebar(h)
    open_project_session(h, title="Test coverage")
    path = os.path.join(h.info["sandbox"], "scripts.json")
    try:
        with open(path) as f:
            scripts = json.load(f)
    except (OSError, ValueError):
        scripts = {}
    scripts[SUBAGENT_TASK] = [[["tool", 'glob {"pattern":"*.txt"}']],
                              [["tool", 'read {"path":"a.txt"}']],
                              [["pace", "120"], ["say", SUBAGENT_REPORT]]]
    with open(path, "w") as f:
        json.dump(scripts, f)
    task = json.dumps({"description": "Find the tests", "prompt": SUBAGENT_TASK,
                       "agent": "explore"})
    ask(h, "Check what the tests cover before we tag the release.",
        [[("think", "An explorer can look through the project while I keep the release open."),
          ("tool", "subagent " + task)],
         [("say", "The explorer found the tests: both text files are covered, the release "
                  "script isn't. I'll add a test for it next.")]])
    h.wait("Open", role=None, where=lambda e: e.x > 340, timeout=40)
    h.settle(1.2)
    g.cap("working", "A subagent at work: its agent, its task, and Open to follow it")
    h.wait_says("add a test for it next", timeout=60)
    h.settle(1)
    g.cap("done", "The subagent's report back, and the answer that uses it")
    h.click("Open", role=None, where=lambda e: e.x > 340)
    h.wait("Subagent of Test coverage", role=None, timeout=15)
    h.settle(1)
    g.cap("child", "The subagent's own session: its task, its tool calls and report, and the way back")
    h.click("Subagent of Test coverage", role=None)
    h.settle(0.8)
    h.click("Subagents", role=None, where=g.rail)
    h.settle(1.2)
    g.cap("panel", "The Subagents panel: the session's subagents, each opening its own session")
    h.click("Subagents", role=None, where=g.rail)
    h.settle(0.8)


CODEMODE_SCRIPT = """// Check the schedules and pause the stale one
const all = await tools.automation.list({});
const stale = all.automations.filter((a) => a.status === "active");
const results = await Promise.allSettled([
  tools.automation.pause({ id: "aut_stale_nightly" }),
  tools.automation.list({}),
]);
const failed = results.filter((r) => r.status === "rejected");
return {
  schedules: all.automations.length,
  active: stale.length,
  failed: failed.length,
};"""


def scene_codemode(g):
    """A Code Mode script: what it did on one line, then its code and each
    tool it called, with how that went, on asking."""
    h = g.h
    open_project_session(h, title="Schedules check")
    ask(h, "Check the schedules and pause the stale nightly one.",
        [[("think", "One script can look at every schedule and pause the stale one."),
          ("tool", "execute " + json.dumps({"code": CODEMODE_SCRIPT}))],
         [("say", "There are no schedules yet, so there was nothing stale to pause.")]])
    h.wait_says("nothing stale to pause", timeout=60)
    h.settle(1)
    h.click(None, where=counted)
    h.settle(0.6)
    g.cap("script", "A script among the steps: what it's for, on one line")
    script = lambda e: e.label.startswith("Ran ")
    h.click(None, where=script)
    h.settle(0.8)
    g.cap("whole", "The script and each tool it called, shown on asking")
    h.click(None, where=script)
    h.settle(0.5)


def scene_btw(g):
    """A side question: the /btw entry in the slash menu, the question
    waiting, then answered in the Side questions panel."""
    h = g.h
    open_project_session(h, title="Lexer")
    ask(h, "What does the lexer return?",
        [[("say", "The lexer returns a list of tokens, each with its span.")]])
    h.wait_says("each with its span", timeout=60)
    question = "Which file holds the token kinds?"
    path = os.path.join(h.info["sandbox"], "scripts.json")
    try:
        with open(path) as f:
            scripts = json.load(f)
    except (OSError, ValueError):
        scripts = {}
    scripts[question] = [[["pace", "400"], ["say", "They're in `src/token.rs`, as the "
                                                     "**`Kind`** enum:\n\n- `Ident` and "
                                                     "`Number`\n- one per operator"]]]
    with open(path, "w") as f:
        json.dump(scripts, f)
    send(h, "/btw " + question)
    h.settle(0.5)
    g.cap("waiting", "The Side questions panel opens with the question being answered")
    for _ in range(60):
        if not h.find("Answering…", role=None):
            break
        time.sleep(0.5)
    h.settle(0.8)
    g.cap("answered", "The answer, kept out of the conversation")
    h.click(None, role="TextInput", where=composer)
    h.type("/bt")
    h.settle(0.6)
    g.cap("menu", "The slash menu offers /btw for a side question")
    h.key("Escape")
    # Closed again: in a narrow window an open panel takes the sidebar's place.
    if h.find("Close Side questions", role="Button"):
        h.click("Close Side questions", role="Button")
        h.settle(0.5)


def scene_shell(g):
    """A shell command typed with `!`, what it printed, and a command the
    agent sent to the background, stoppable above the composer."""
    h = g.h
    session = open_project_session(h, title="Build")
    h.api("PATCH", f"/api/session/{session}",
          {"permissions": [{"action": "shell", "resource": "*", "effect": "allow"}]})
    send(h, "!git log --oneline -3; ls")
    h.wait("You ran", role=None, timeout=20)
    h.settle(0.8)
    g.cap("ran", "A shell command run with !: the command, then what it printed")
    send(h, "!ls missing-folder")
    h.wait("Exit 2", role=None, timeout=20)
    h.settle(0.8)
    g.cap("failed", "A command that failed says its exit code")
    ask(h, "Start the dev server in the background.",
        [[("tool", 'shell {"command":"sleep 600","background":true}')],
         [("say", "The dev server runs in the background.")]])
    h.wait("In the background", role=None, timeout=30)
    h.settle(0.8)
    g.cap("background", "A command the agent sent to the background, with Stop")
    h.click("Stop", role=None)
    h.wait_gone("In the background", role=None, timeout=20)


def scene_session_menu(g):
    """The session's menu: fork, move, export, import, archive, delete; and
    deleting asking first."""
    h = g.h
    open_project_session(h, title="Release notes")
    ask(h, "Draft the release notes.", [[("say", "Here are the notes for 2.4.")]])
    h.wait_says("notes for 2.4", timeout=60)
    h.click("Session actions", role=None)
    h.wait("Export…", role=None, timeout=10)
    h.settle(0.6)
    g.cap("menu", "The session's menu under its header")
    h.click("Delete…", role=None)
    h.wait("Also delete it from the server", role=None, timeout=10)
    h.settle(0.6)
    g.cap("delete", "Deleting asks first: off the lists, or from the server too")
    h.click("Cancel", role="Button")
    h.wait_gone("Also delete it from the server", role=None, timeout=10)


def keep_reviewer(h, verdict):
    """Has the scripted model's goal reviewer answer `verdict`, or find
    goals met for None."""
    path = os.path.join(h.info["sandbox"], "scripts.json")
    try:
        with open(path) as f:
            scripts = json.load(f)
    except (OSError, ValueError):
        scripts = {}
    scripts.pop("<reviewer>", None)
    if verdict:
        scripts["<reviewer>"] = json.dumps(verdict)
    with open(path, "w") as f:
        json.dump(scripts, f)


def scene_goal(g):
    """A goal above the composer: paused by the reviewer with why, then
    resumed and reached."""
    h = g.h
    open_project_session(h, title="Release")
    keep_reviewer(h, {"verdict": "blocked", "reason": "It needs the release date from you."})
    send(h, "/goal Write the release notes for 0.4 and tag it")
    h.wait("Resume", timeout=30)
    h.settle(0.8)
    g.cap("paused", "A goal the reviewer paused, with why, above the composer")
    keep_reviewer(h, None)
    h.click("Resume")
    h.wait("Dismiss", timeout=30)
    h.settle(0.8)
    g.cap("reached", "The goal reached, with the reviewer's evidence")


def scene_context_row(g):
    """The row over the composer: the session's totals (tokens read and
    written, cache reads, cache-hit rate, speed) and the context bar's
    button with its menu."""
    h = g.h
    path = os.path.join(h.info["sandbox"], "scripts.json")
    try:
        with open(path) as f:
            scripts = json.load(f)
    except (OSError, ValueError):
        scripts = {}
    scripts.update({"<prompt_tokens>": 26000, "<cached_tokens>": 24000,
                    "<completion_tokens>": 540})
    with open(path, "w") as f:
        json.dump(scripts, f)
    open_project_session(h, title="Context row")
    for prompt, said in (("Read the changelog.", "Read it."),
                         ("Now list what changed.", "Three fixes and a feature.")):
        # Paced, so writing takes a while and the speed shows.
        ask(h, prompt, [[("pace", "400"), ("say", said + " " + "More of the answer. " * 6)]])
        h.wait_says(said, timeout=40)
    h.wait(None, role=None, where=lambda e: e.label.startswith("Speed:"), timeout=30)
    # The second answer is still being written when its first words show.
    h.wait(None, role=None, where=lambda e: e.label.startswith("Send a message"), timeout=30)
    h.settle(1)
    g.cap("row", "The session's totals beside the context bar, over the composer")
    bar = h.find(None, role="Button", where=lambda e: e.label.startswith("Context:"))
    if bar:
        h.click(bar[0].label)
        h.settle(0.8)
        g.cap("menu", "The context bar's menu: when the session is summarized")
        h.key("Escape")
    for name in ("<prompt_tokens>", "<cached_tokens>", "<completion_tokens>"):
        scripts.pop(name, None)
    with open(path) as f:
        kept = json.load(f)
    for name in ("<prompt_tokens>", "<cached_tokens>", "<completion_tokens>"):
        kept.pop(name, None)
    with open(path, "w") as f:
        json.dump(kept, f)


def scene_tabs(g):
    """More tabs than the bar holds: the fade at the cut-off end, the
    button counting the tabs out of sight, and its list of every tab."""
    h = g.h
    with_sidebar(h)
    titles = ["Mark unread sessions", "Parser refactor notes", "Find the flaky test",
              "Upgrade the editor", "Rate limiting", "Theme preview", "CI cache",
              "Session row tests", "Changelog for 2.4", "Keyboard focus", "Tidy the imports",
              "Dictation settings"]
    for title in titles:
        created = h.api("POST", "/api/session", {"location": {"directory": h.project}})["data"]
        h.api("PATCH", f"/api/session/{created['id']}", {"title": title})
    h.wait(titles[-1], role=None, where=lambda e: e.x < 340, timeout=15)
    h.settle(0.5)
    for title in titles:
        h.click(title, role=None, where=lambda e: e.x < 340)
        h.settle(0.3)
    h.settle(0.6)
    g.cap("full", "A full tab bar: tabs fade at the cut-off end, and a button counts those out of sight")
    h.click("Open tabs", role="Button")
    h.wait("Filter tabs", role=None, timeout=10)
    h.settle(0.6)
    g.cap("list", "The list of every open tab, with a filter")
    h.key("Escape")


SCENES = [("home", scene_home), ("chat", scene_chat), ("approval", scene_approval),
          ("question", scene_question), ("busy", scene_busy), ("states", scene_states),
          ("menus", scene_menus),
          ("panels", scene_panels), ("terminal", scene_terminal), ("editor", scene_editor),
          ("settings", scene_settings), ("providers", scene_providers), ("fonts", scene_fonts), ("pages", scene_pages), ("phone", scene_phone),
          ("pictures", scene_pictures), ("schedules", scene_schedules), ("long-list", scene_long_list),
          ("codemode", scene_codemode), ("btw", scene_btw),
          ("goal", scene_goal), ("shell", scene_shell),
          ("session-menu", scene_session_menu),
          # These two leave a subagent's or a worktree's session open, so they come last.
          ("subagents", scene_subagents), ("worktrees", scene_worktrees),
          ("tabs", scene_tabs), ("context-row", scene_context_row),
          ("window", scene_window)]

# A sitting of its own: the guide shows only before setup is done.
GUIDE = ["Providers", "Git", "Theme"]


def guide_sitting(folder, mode, size):
    shots = os.path.join(folder, "setup-guide")
    taken = []
    with Harlo(f"gallery-guide-{mode}", shots, size=size, shared=True,
               preferences={"setup_done": False, "appearance": mode, **THEMES}) as h:
        h.wait("Set up Harlo", timeout=20)
        for i, step in enumerate(GUIDE):
            if i:
                h.click("Next")
            h.settle(0.8)
            path = h.shot(step.lower())
            taken.append({"scene": "setup-guide", "file": os.path.relpath(path, folder),
                          "what": f"The setup guide's {step} step, on first start"})
            if step == "Providers":
                # The page of providers to connect, inside the guide.
                h.click("Browse providers")
                h.settle(0.8)
                path = h.shot("providers-directory")
                taken.append({"scene": "setup-guide", "file": os.path.relpath(path, folder),
                              "what": "The setup guide's providers to connect"})
                h.click("Connect: OpenAI")
                h.settle(0.8)
                path = h.shot("providers-connect-openai")
                taken.append({"scene": "setup-guide", "file": os.path.relpath(path, folder),
                              "what": "The setup guide connecting OpenAI"})
                h.click("All providers")
                h.settle(0.5)
                h.click("All providers")
                h.settle(0.5)
    return taken


def sitting(folder, mode, size, only):
    taken = []
    failed = []
    try:
        taken += guide_sitting(folder, mode, SIZES[size])
    except (Failed, OSError) as e:
        failed.append(("setup-guide", str(e)))
    shots = os.path.join(folder, "views")
    with Harlo(f"gallery-{mode}-{size}", shots, size=SIZES[size], shared=True,
               preferences={"appearance": mode, **THEMES}) as h:
        g = Gallery(h, folder)
        for name, scene in SCENES:
            if only and name not in only:
                continue
            g.scene = name
            started = time.time()
            try:
                scene(g)
                print(f"    {name} ({len([t for t in g.taken if t['scene'] == name])} pictures, "
                      f"{time.time() - started:.0f} s)", flush=True)
            except Exception as e:  # a scene that fails leaves the rest to run
                failed.append((name, f"{e}"))
                print(f"    {name} failed: {e}", flush=True)
                traceback.print_exc(limit=2)
                try:
                    g.cap("failed", f"Where the {name} scene stopped: {e}")
                    g.recover()
                except Exception:
                    pass
        taken += g.taken
    return taken, failed


def write_index(root, label, sittings):
    lines = [f"# Harlo screenshots: {label}", "",
             f"Taken {datetime.datetime.now():%Y-%m-%d %H:%M} by tools/verify/gallery.py, in the real "
             "window against the scripted model. For /impeccable critique: read PRODUCT.md and "
             "DESIGN.md, then the pictures below. Paths are relative to this folder.", ""]
    page = ["<!doctype html><meta charset=utf-8><title>Harlo screenshots</title><style>"
            "body{font:14px system-ui;margin:24px;background:#18181a;color:#e8e8e4}"
            "figure{display:inline-block;width:380px;margin:8px;vertical-align:top}"
            "img{width:100%;border:1px solid #333}figcaption{font-size:12px;color:#aaa}"
            "</style>", f"<h1>Harlo screenshots: {html.escape(label)}</h1>"]
    for (mode, size), (taken, failed) in sittings.items():
        lines += [f"## {mode}, {size} ({SIZES[size][0]}×{SIZES[size][1]})", ""]
        page.append(f"<h2>{mode}, {size}</h2>")
        for t in taken:
            path = f"{mode}-{size}/{t['file']}"
            lines.append(f"- `{path}` — {t['what']}")
            page.append(f"<figure><a href='{html.escape(path)}'><img loading=lazy src='{html.escape(path)}'>"
                        f"</a><figcaption>{html.escape(t['what'])}</figcaption></figure>")
        for scene, why in failed:
            lines.append(f"- **{scene} not taken:** {why}")
        lines.append("")
    with open(os.path.join(root, "INDEX.md"), "w") as f:
        f.write("\n".join(lines))
    with open(os.path.join(root, "index.html"), "w") as f:
        f.write("\n".join(page))


def main():
    # The Todos panel has a list to show only with the todo tool on.
    os.environ["HARLO_SANDBOX_TODO"] = "1"
    args = sys.argv[1:]
    opts = {"--modes": ",".join(MODES), "--sizes": ",".join(SIZES), "--only": ""}
    label = "app"
    while args:
        a = args.pop(0)
        if a in opts:
            opts[a] = args.pop(0)
        elif a in ("-h", "--help"):
            print(__doc__)
            return 0
        else:
            label = a
    root = os.path.join(ROOT, ".impeccable", "critique", "shots",
                        f"{datetime.date.today():%Y-%m-%d}-{label}")
    if os.path.exists(root):
        root += datetime.datetime.now().strftime("-%H%M%S")
    only = [s for s in opts["--only"].split(",") if s]
    sittings = {}
    for mode in opts["--modes"].split(","):
        for size in opts["--sizes"].split(","):
            print(f"  {mode}, {size}", flush=True)
            folder = os.path.join(root, f"{mode}-{size}")
            sittings[(mode, size)] = sitting(folder, mode, size, only)
            write_index(root, label, sittings)
    count = sum(len(t) for t, _ in sittings.values())
    failed = sum(len(f) for _, f in sittings.values())
    print(f"{count} pictures, {failed} scenes not taken: {os.path.relpath(root, ROOT)}/INDEX.md")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
