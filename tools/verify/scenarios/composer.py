"""The composer: "/" lists commands and skills, "@" files; the agent and
model menus open and close."""

import sys
from pathlib import Path

from _common import composer, open_project_session

# The keys to a text's start and end: ⌘↑ and ⌘↓ on a Mac.
START, END = (("ctrl+Up", "ctrl+Down") if sys.platform == "darwin"
              else ("ctrl+Home", "ctrl+End"))


def run(h, s):
    open_project_session(h, title="Composer")

    s.step("wrapped drafts grow, then scroll with the caret")
    empty = h.wait(None, role="TextInput", where=composer)
    draft = "This paragraph wraps without any explicit line breaks. " * 48
    h.fill(None, draft, where=composer)
    h.key(START)
    top = h.wait(None, role="TextInput", where=composer)
    s.expect(top.y < empty.y and top.h > empty.h, "the composer grew upwards")
    h.key(END)
    end = h.wait(None, role="TextInput", where=composer)
    send = h.wait("Send", role="Button")
    s.expect(end.y < top.y and end.y + end.h <= send.y,
             "the final wrapped line is visible above Send")
    screenshot = Path(h.shot("wrapped")).resolve()
    h.key("ctrl+a", "BackSpace")

    s.step("paste a copied image without also inserting its path")
    h.fill(None, "Draft", where=composer)
    h.key(END)
    h.gui("clip-text", str(screenshot))
    h.key("ctrl+v")
    remove = "Remove pasted-image-1.png"
    h.wait(remove, role="Button")
    field = h.wait(None, role="TextInput", where=composer)
    s.expect(field.value == "Draft", "the draft stayed intact", field.value)
    s.expect(not h.says("can't see images"), "missing image metadata isn't a refusal")
    h.shot("pasted-image")
    h.click(remove)
    h.wait_gone(remove)
    h.click(None, role="TextInput", where=composer)
    h.key("ctrl+a", "ctrl+shift+v")
    field = h.wait(None, role="TextInput", where=composer)
    s.expect(field.value == str(screenshot), "literal paste kept the path", field.value)
    h.key("ctrl+a", "BackSpace")

    s.step("the / menu")
    h.click(None, role="TextInput", where=composer)
    h.type("/")
    h.wait("/compact", timeout=10)
    h.shot("slash")
    h.key("Escape")
    h.wait_gone("/compact")
    h.key("ctrl+a", "BackSpace")

    s.step("the @ menu, and a file picked from it")
    h.type("@b")
    h.wait("@b.txt", timeout=10)
    h.shot("at")
    h.click("@b.txt")
    h.wait_gone("@b.txt", role="Button")
    field = h.find(None, role="TextInput", where=composer)
    s.expect(field and "b.txt" in field[0].value, "the file in the message",
             field[0].value if field else None)
    h.shot("picked")
    h.key("ctrl+a", "BackSpace")

    for menu in ("Build", "Fake Coder"):
        s.step(f"the {menu} menu")
        h.click(menu, where=lambda e: e.y > 600 and e.role == "Button")
        h.settle(0.8)
        h.shot(menu.lower().replace(" ", "-"))
        h.key("Escape")
        h.settle(0.5)
