#!/usr/bin/env python3
"""Tries the agents' hidden desktop for real, without a real model.

    tools/hidden-desktop.py [--keep DIR]     needs target/debug/harlo and harlo-server built

A private server (tools/sandbox.sh) with the hidden desktop turned on runs a
scripted model's calls: a small GTK app is opened, read, filled in and
clicked, a picture is taken, an app without readable controls is worked by
place and keys, a command that fails is told of, and the desktop closes.
Along the way it checks that apps never see the person's own desktop, and
that nothing of the desktop is left when it closes or the server stops.

Everything runs in a sandbox with no input devices: a virtual keyboard made
through /dev/uinput would reach the user's real desktop. `--keep` puts the
pictures taken in DIR, to look at.
"""

import argparse
import base64
import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
PROBE = TOOLS / "desktop" / "probe_app.py"

# An X11 window that draws itself and tells nobody of its controls: what a
# game or a canvas is to an agent. A click paints it green, a key blue.
BARE = """
import ctypes, ctypes.util, time
x = ctypes.CDLL("libX11.so.6")
P, L, I, U = ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_uint
x.XOpenDisplay.restype = P
x.XCreateSimpleWindow.restype = L
x.XCreateSimpleWindow.argtypes = [P, L, I, I, U, U, U, L, L]
x.XDefaultRootWindow.restype = L
x.XDefaultRootWindow.argtypes = [P]
for f, a in (("XStoreName", [P, L, ctypes.c_char_p]), ("XSelectInput", [P, L, ctypes.c_long]),
             ("XMapWindow", [P, L]), ("XNextEvent", [P, P]), ("XSetWindowBackground", [P, L, L]),
             ("XClearWindow", [P, L]), ("XFlush", [P])):
    getattr(x, f).argtypes = a
d = x.XOpenDisplay(None)
w = x.XCreateSimpleWindow(d, x.XDefaultRootWindow(d), 700, 400, 300, 200, 0, 0, 0xCC2222)
x.XStoreName(d, w, b"Bare Canvas")
x.XSelectInput(d, w, 1 | 4)
x.XMapWindow(d, w)
event = ctypes.create_string_buffer(192)
while True:
    x.XNextEvent(d, event)
    kind = ctypes.cast(event, ctypes.POINTER(I))[0]
    if kind in (2, 4):
        x.XSetWindowBackground(d, w, 0x22CC22 if kind == 4 else 0x2222CC)
        x.XClearWindow(d, w)
        x.XFlush(d)
        print("button" if kind == 4 else "key", flush=True)
"""

# A list too long for its window.
LONG = """
import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk
def build(app):
    win = Gtk.ApplicationWindow(application=app, title="Long", default_width=400, default_height=300)
    rows = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    for n in range(100):
        rows.append(Gtk.Label(label=f"Row {n}"))
    shown = Gtk.Label(label="At 0")
    scrolled = Gtk.ScrolledWindow(child=rows, vexpand=True)
    scrolled.get_vadjustment().connect("value-changed", lambda a: shown.set_label(f"At {a.get_value():.0f}"))
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    box.append(shown)
    box.append(scrolled)
    win.set_child(box)
    win.present()
app = Gtk.Application(application_id="run.harlo.Long")
app.connect("activate", build)
app.run(None)
"""

# A window larger than the screen, whose button is at its lower edge.
LARGE = """
import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk
def build(app):
    win = Gtk.ApplicationWindow(application=app, title="Large", default_width=1700, default_height=1100)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    box.append(Gtk.Label(label="Top", vexpand=True))
    button = Gtk.Button(label="Down here")
    button.connect("clicked", lambda b: b.set_label("Found it"))
    box.append(button)
    win.set_child(box)
    win.present()
app = Gtk.Application(application_id="run.harlo.Large")
app.connect("activate", build)
app.run(None)
"""

failures = []


def check(name, ok, seen=""):
    print(f"  {'ok' if ok else 'FAILED':8}{name}" + (f"\n{' ' * 10}{seen}" if seen and not ok else ""), flush=True)
    if not ok:
        failures.append(name)


def inside():
    """Runs this program again where no input device is reachable."""
    if os.environ.get("HARLO_DESKTOP_SANDBOX"):
        if os.path.exists("/dev/uinput"):
            sys.exit("/dev/uinput is reachable; refusing to run")
        return
    gpu = ["--dev-bind-try", "/dev/dri", "/dev/dri"]
    for device in sorted(Path("/dev").glob("nvidia*")):
        gpu += ["--dev-bind", str(device), str(device)]
    os.execvp("bwrap", ["bwrap", "--dev-bind", "/", "/", "--dev", "/dev", *gpu, "--tmpfs", "/dev/input",
                        "--unshare-pid", "--proc", "/proc", "--die-with-parent",
                        "--setenv", "HARLO_DESKTOP_SANDBOX", "1", sys.executable, "-I", *sys.argv])


class Server:
    def __init__(self):
        out = subprocess.run([TOOLS / "sandbox.sh"], check=True, capture_output=True, text=True).stdout
        at = dict(line.split("=", 1) for line in out.splitlines() if "=" in line)
        self.dir, self.url, self.project = Path(at["DIR"]), at["URL"], at["PROJECT"]
        self.auth = "Basic " + base64.b64encode(f"harlo:{at['PASSWORD']}".encode()).decode()

    def configure(self, **more):
        path = self.dir / "config/harlo/harlo.json"
        config = json.loads(path.read_text())
        path.write_text(json.dumps({**config, **more}))
        subprocess.run([TOOLS / "sandbox.sh", "restart", self.dir], check=True, capture_output=True)

    def call(self, method, path, body=None):
        request = urllib.request.Request(self.url + path, method=method,
                                         data=None if body is None else json.dumps(body).encode(),
                                         headers={"Authorization": self.auth, "Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=60) as answer:
            text = answer.read()
        return json.loads(text) if text else None

    def stop(self):
        subprocess.run([TOOLS / "sandbox.sh", "stop", self.dir], check=False)


class Session:
    def __init__(self, server):
        self.server = server
        made = server.call("POST", "/api/session", {"location": {"directory": server.project}})
        self.id = made["data"]["id"]

    def use(self, action, limit=60, **more):
        """Has the model use the hidden desktop; what the tool answered, its pictures, and the time it took."""
        before = len(self.messages())
        script = f"tool hidden_desktop {json.dumps({'action': action, **more})} ;; say done"
        began = time.monotonic()
        self.server.call("POST", f"/api/session/{self.id}/prompt", {"text": script, "delivery": "queue"})
        while time.monotonic() - began < limit:
            new = self.messages()[before:]
            if any(m.get("type") == "idle" for m in new):
                break
            time.sleep(0.05)
        else:
            raise TimeoutError(f"{action} took over {limit} s")
        took = time.monotonic() - began
        [part] = [p for m in new for p in m.get("content", []) if p.get("type") == "tool"]
        state = part["state"]
        content = state.get("content") or []
        text = "\n".join(c.get("text", "") for c in content if c.get("type") == "text")
        pictures = [c for c in content if c.get("type") != "text"]
        return text + json.dumps(state.get("error") or ""), pictures, took

    def messages(self):
        return self.server.call("GET", f"/api/session/{self.id}/message?limit=200")["data"]


def ref(outline, label):
    """The number of the control called `label` in `outline`."""
    found = re.search(rf"\[(\d+)\][^\n]*{re.escape(label)}", outline)
    if not found:
        raise LookupError(f"no {label!r} in:\n{outline}")
    return int(found[1])


def processes():
    """The programs running here, of the hidden desktop's kind."""
    ours = ("Xvfb", "dbus-daemon", "dbus-broker", "at-spi", "desktop-helper", "probe_app")
    listed = subprocess.run(["ps", "-eo", "pid,args"], capture_output=True, text=True).stdout
    return [line for line in listed.splitlines() if any(name in line for name in ours)]


def wait_gone(limit=8):
    end = time.monotonic() + limit
    while processes() and time.monotonic() < end:
        time.sleep(0.1)
    return processes()


def leftovers():
    return sorted(str(p) for p in Path("/tmp").glob("harlo-desktop-*"))


def try_it(server, keep):
    had = leftovers()
    session = Session(server)
    probe = f"{sys.executable} -I {PROBE}"

    text, _, took = session.use("open", command=probe)
    check("a GTK app opens and shows its controls", "Press me" in text and "Name" in text, text)
    print(f"          opened in {took:.1f} s")
    outline = text
    check("a password field's text stays out", "hunter2" not in outline, outline)

    text, _, _ = session.use("fill", ref=ref(outline, "Name"), text="Ada Lovelace")
    check("filling a field changes the app", "Typed: Ada Lovelace" in text, text)
    text, _, took = session.use("click", ref=ref(text, "Press me"))
    check("clicking a button works", "Clicked 1 times" in text, text)
    print(f"          clicked in {took:.1f} s")

    text, pictures, _ = session.use("picture")
    check("a picture of the screen comes", len(pictures) == 1 and "1280 by 800" in text, text)
    if keep and pictures:
        save(pictures[0], keep / "controls.png")

    bare = server.dir / "project" / "bare.py"
    bare.write_text(BARE)
    text, _, _ = session.use("open", command=f"{sys.executable} -I {bare}")
    check("a window without controls is told of", "Bare Canvas" in text and "picture" in text, text)
    session.use("click", x=850, y=500)
    if keep:
        _, pictures, _ = session.use("picture")
        save(pictures[0], keep / "clicked.png")
    text, _, _ = session.use("keys", text="space")
    check("keys go to the window without controls", "Bare Canvas" in text, text)
    if keep:
        _, pictures, _ = session.use("picture")
        save(pictures[0], keep / "pressed.png")
    text, _, _ = session.use("read", app="Probe Target")
    check("the first app is still there by its title", "Clicked 1 times" in text and "Also open" in text, text)

    large = server.dir / "project" / "large.py"
    large.write_text(LARGE)
    text, _, _ = session.use("open", command=f"{sys.executable} -I {large}")
    text, _, _ = session.use("click", ref=ref(text, "Down here"))
    check("a window larger than the screen is fitted to it", "Found it" in text, text)
    if keep:
        _, pictures, _ = session.use("picture")
        save(pictures[0], keep / "large.png")

    long = server.dir / "project" / "long.py"
    long.write_text(LONG)
    text, _, _ = session.use("open", command=f"{sys.executable} -I {long}")
    time.sleep(0.5)
    text, _, _ = session.use("scroll")
    down = re.search(r'"At (\d+)"', text)
    text, _, _ = session.use("scroll", text="up")
    check("scrolling goes down, and up", down and int(down[1]) > 0 and '"At 0"' in text, f"{down} {text[:300]}")

    text, _, _ = session.use("open", command="echo broken build >&2; exit 4")
    check("a command that fails is told of", "code 4" in text and "broken build" in text, text)
    text, _, _ = session.use("open", command=(
        'echo "D=$DISPLAY W=${WAYLAND_DISPLAY:-none} S=${SWAYSOCK:-none} B=$DBUS_SESSION_BUS_ADDRESS"; exit 5'))
    mine = os.environ.get("DISPLAY", ":0")
    check("apps don't see the person's desktop",
          "W=none" in text and f"D={mine} " not in text and "harlo-desktop-" in text, text)

    text, _, _ = session.use("close")
    left = wait_gone()
    check("nothing runs once it's closed", not left, "\n".join(left))
    check("its folder is gone", leftovers() == had, str(leftovers()))
    text, _, _ = session.use("read")
    check("reading then says to open an app", "open an app first" in text, text)

    # (A fresh desktop's services are asked at once, so this is tried often.)
    fresh = []
    for _ in range(6):
        fresh.append(session.use("open", command=probe)[0])
        session.use("close")
    wrong = [text for text in fresh if "Press me" not in text]
    check("the first app on a fresh desktop opens every time", not wrong, "\n".join(wrong))

    session.use("open", command=probe)
    server.call("DELETE", f"/api/session/{session.id}")
    left = wait_gone()
    check("deleting the session closes it", not left, "\n".join(left))

    session = Session(server)
    session.use("open", command=probe)
    subprocess.run([TOOLS / "sandbox.sh", "restart", server.dir], check=True, capture_output=True)
    left = wait_gone()
    check("the server's stop closes it", not left, "\n".join(left))
    check("no folder is left", leftovers() == had, str(leftovers()))


def save(picture, path):
    uri = picture.get("uri") or picture.get("url") or ""
    path.write_bytes(base64.b64decode(uri.split(",", 1)[-1]))
    print(f"          {path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("--keep", type=Path, help="a folder for the pictures")
    args = parser.parse_args()
    for program in ("bwrap", "Xvfb", "dbus-daemon"):
        if not shutil.which(program):
            sys.exit(f"{program} is needed")
    inside()
    if args.keep:
        args.keep.mkdir(parents=True, exist_ok=True)
    server = Server()
    try:
        server.configure(hidden_desktop=True, permissions=[{"action": "*", "resource": "*", "effect": "allow"}])
        try_it(server, args.keep)
    finally:
        server.stop()
    print(f"{len(failures)} failed" if failures else "all ok")
    sys.exit(bool(failures))


if __name__ == "__main__":
    main()
