"""A window for tools/browser-panel.py on a Mac.

It has what the checks use of their window and its compositor, through
Slint's test channels (tools/mac/drive.py): no real pointer or key is used.
The window is on the real screen, and the clipboard is the real one, whose
text comes back when the window closes.

The keys are called as on Linux, with Control for the Command key.
"""

import json
import os
import struct
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [HERE, os.path.join(HERE, "..", "verify")]
import drive  # noqa: E402
import driver  # noqa: E402

# What's called otherwise here: back and forward are a bracket, as Option and
# an arrow go through a text.
COMBOS = {"Alt+Left": "Control+[", "Alt+Right": "Control+]"}


class Pointer:
    """The pointer, with the compositor's names for what it does."""

    def __init__(self, window):
        self.window, self.at, self.last = window, (5, 5), 0

    def move(self, x, y):
        self.at = (x, y)
        drive.pointer(self.window.state, "move", x, y)

    def button(self, down, which=0):
        drive.pointer(self.window.state, "press" if down else "release", *self.at, which)

    def wheel(self, steps):
        for _ in range(abs(steps)):
            self.window.call("dispatch_pointer_scroll", position={"x": self.at[0], "y": self.at[1]},
                             deltaX=0, deltaY=-60 if steps > 0 else 60)
            time.sleep(0.03)


class Window(driver.Harlo):
    """The window, with a pointer and keys."""

    top = 0

    def __init__(self, out, size, env=None):
        super().__init__("browser-panel", out, size=size, env=env)
        self.compositor = Pointer(self)
        self.state = None

    def start(self):
        super().start()
        with open(self.state_file) as f:
            self.state = json.load(f)
        self.size = drive.content_size(self.state)
        self.pid = self.state["harlo_pid"]
        # (Remembers the clipboard's text, for `stop`.)
        self.gui("clip-text", "nothing yet")
        return self

    def keysym(self, sym, down):
        """Holds or lets go a modifier."""
        drive.keys(self.state, drive.MODIFIERS[sym.lower()], "Press" if down else "Release")
        time.sleep(0.03)

    def key(self, *combos):
        self.gui("key", *(COMBOS.get(combo, combo) for combo in combos))
        self.settle()

    def type(self, text):
        for c in text:
            drive.keys(self.state, c)
        self.settle()

    def point(self, x, y):
        self.compositor.move(x, y)
        time.sleep(0.15)

    def right(self, x, y):
        """Asks for the menu at x, y of the page."""
        page = self.find("Page view")[0]
        self.point(page.x + x, page.y + y)
        for down in (True, False):
            self.compositor.button(down, 1)
            time.sleep(0.04)
        self.settle(0.5)

    def at(self, x, y, clicks=1):
        """Clicks the page at x, y of its own."""
        page = self.find("Page view")[0]
        self.point(page.x + x, page.y + y)
        for _ in range(clicks):
            self.compositor.button(True)
            time.sleep(0.04)
            self.compositor.button(False)
            time.sleep(0.04)
        self.settle()

    def wait_tab(self, start):
        """The title of the browser tab that starts so."""
        found = []
        self.until(f"a tab {start}", lambda: found.extend(
            e.label for e in self.find(None, "Tab") if e.label.startswith(start)) or found)
        return found[-1]

    def tab(self, title, timeout=10):
        """Waits for a browser tab called `title`."""
        return self.wait(title, "Tab", timeout)


def browsers(folder):
    """The processes that run Chromium from `folder`."""
    folder = os.path.realpath(folder) + "/"
    listed = subprocess.run(["/bin/ps", "-axo", "pid=,comm="], capture_output=True, text=True).stdout
    found = []
    for line in listed.splitlines():
        pid, _, program = line.strip().partition(" ")
        if os.path.realpath(program.strip()).startswith(folder):
            found.append(int(pid))
    return found


def command(pid):
    """The words `pid` was started with."""
    return subprocess.run(["/bin/ps", "-o", "command=", "-p", str(pid)], capture_output=True, text=True).stdout


def memory(pids):
    """The memory of `pids` in MB, as Activity Monitor counts it."""
    total = 0
    for pid in pids:
        said = subprocess.run(["/usr/bin/footprint", "-f", "bytes", str(pid)], capture_output=True, text=True).stdout
        total += next((int(line.split()[1]) for line in said.splitlines() if "phys_footprint:" in line), 0)
    return round(total / 1024 / 1024)


def pixel(picture, x, y):
    """The color at x, y of a picture's bytes."""
    with tempfile.TemporaryDirectory() as folder:
        with open(f"{folder}/in", "wb") as f:
            f.write(picture)
        subprocess.run(["/usr/bin/sips", "-s", "format", "bmp", f"{folder}/in", "--out", f"{folder}/out.bmp"],
                       check=True, capture_output=True)
        with open(f"{folder}/out.bmp", "rb") as f:
            data = f.read()
    start, width, height, bits = *struct.unpack_from("<I4xii", data, 10), struct.unpack_from("<H", data, 28)[0]
    row = y if height < 0 else height - 1 - y
    at = start + row * ((width * bits + 31) // 32 * 4) + x * bits // 8
    return tuple(reversed(data[at:at + 3]))


def editing(h, ok):
    """What every text does on a Mac, in a field of a page at 100, 40."""
    h.at(100, 40, clicks=3)
    h.type("one two three")
    h.tab("typed one two three")
    for combos, says in (
            (("Alt+BackSpace",), "one two "),
            (("Control+z",), "one two three"),
            (("Control+Shift+z",), "one two "),
            (("Alt+Left", "x"), "one xtwo "),
            (("Control+Left", "a"), "aone xtwo "),
            (("Control+Right", "z"), "aone xtwo z"),
            (("Control+Shift+Left", "b"), "b"),
            (("Control+a", "c"), "c"),
            (("d", "meta+a", "e"), "ecd"),
            (("meta+k",), "e"),
            (("Control+a", "Control+x"), ""),
            (("Control+v", "Control+v"), "ee")):
        # (Option and an arrow, themselves.)
        h.gui("key", *combos)
        h.tab(f"typed {says}".strip())
    ok("words, lines, undo and the clipboard by a Mac's keys")
    page = h.find("Page view")[0]
    h.point(page.x + 100, page.y + 40)
    h.keysym("Meta", True)
    h.compositor.button(True)
    h.compositor.button(False)
    h.keysym("Meta", False)
    h.wait("Paste")
    h.shot("menu-control-click")
    h.key("Escape")
    h.wait_gone("Paste")
    ok("a click with Control opens the menu")
