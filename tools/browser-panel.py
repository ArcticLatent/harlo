#!/usr/bin/env python3
"""Drives the browser's panel in the real window.

    tools/browser-panel.py [--out DIR] [--scale 1.5] [--download]

Harlo runs on a headless mutter of its own (tools/parley-lab's) against a
sandbox, with a scratch home, so nothing shows on the desktop and no setting
or sign-in of the user's is touched. The pages come from a server in this
script; nothing else goes on the network. The pointer and the keys are the
compositor's, so they go the whole way a person's do.

On a Mac the window opens on the real screen, and gets its pointer and keys
through Slint's test channels (tools/mac/panel.py). The system's file dialog
can't be driven that way, so files are left out there.

It needs:
- the window: SLINT_EMIT_DEBUG_INFO=1 cargo build -p harlo
  --features slint/mcp --target-dir target/mcp
  (on a Mac --features slint/mcp,slint/system-testing)
- the server: cargo build -p harlo-server
- the browser's program beside the window, and Chromium's files unpacked in
  target/browser/runtime (see browser-helper/README.md).

--scale runs it as on a display of that scale. --download gets Chromium's files
as a first use does, 262 MB from their own site: the one thing that goes on
the network.

Each check prints as it passes; one that fails ends the run.
"""

import argparse
import base64
import http.server
import io
import json
import os
import subprocess
import sys
import threading
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
sys.dont_write_bytecode = True
sys.path[:0] = [os.path.join(REPO, "tools", "parley-lab"), os.path.join(REPO, "tools", "verify"),
                os.path.join(REPO, "tools", "verify", "scenarios")]
MAC = sys.platform == "darwin"
if MAC:
    sys.path.insert(0, os.path.join(REPO, "tools", "mac"))
    import panel  # noqa: E402
else:
    import compare  # noqa: E402
import driver  # noqa: E402
from _common import bars, close_sheet, composer, settings  # noqa: E402

BINARY = f"{REPO}/target/mcp/debug/harlo"
RUNTIME = f"{REPO}/target/browser/runtime"
# (On a Mac the window's own, which needs no leave to size it.)
SIZE = (1588, 947) if MAC else (1500, 950)

PAGE = b"""<!doctype html><meta charset=utf-8><title>Start</title>
<style>
 * { box-sizing: border-box } body { margin: 0; font: 16px sans-serif; height: 2400px; background: #fff }
 body > * { position: absolute; left: 20px; width: 300px; height: 40px; margin: 0 }
 #field { top: 20px } #press { top: 80px } #link { top: 140px } #popup { top: 200px }
 #list { top: 260px } #ask { top: 320px } #file { top: 380px } #words { top: 440px }
 #keys { top: 500px }
</style>
<input id=field placeholder=Field><button id=press>Press</button><a id=link href=/second>Second page</a>
<button id=popup>Sign in</button>
<select id=list><option>One<option>Two<option>Three</select>
<button id=ask>Ask</button><a id=file href=/file download>File</a>
<p id=words>Selected words</p><input id=keys placeholder=Keys>
<script>
 const on = (id, what, act) => document.getElementById(id).addEventListener(what, act);
 const say = words => document.title = words;
 on('field', 'input', e => say('typed ' + e.target.value));
 on('field', 'keydown', e => e.key == 'Enter' && say('entered ' + e.target.value));
 on('press', 'click', e => say('pressed ' + e.detail + (e.shiftKey ? ' shift' : '')));
 on('popup', 'click', () => window.open('/popup', 'sign-in', 'width=400,height=400'));
 on('list', 'change', e => say('chose ' + e.target.value));
 on('ask', 'click', () => say('answered ' + prompt('Your name?', 'Ada')));
 on('keys', 'keydown', e => { say('key ' + e.key + ' ' + e.keyCode); });
 addEventListener('message', e => say('signed in as ' + e.data));
 addEventListener('scroll', () => say('scrolled ' + Math.round(scrollY)));
</script>"""
# A blue dot of a picture, and a page with what the menu, zoom, find and the
# file dialog need.
PICTURE = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPj/HwADBwIAMCbHYQAAAABJRU5ErkJggg==")
MORE = b"""<!doctype html><meta charset=utf-8><title>More</title>
<style>
 * { box-sizing: border-box } body { margin: 0; font: 16px sans-serif; height: 2400px; background: #fff }
 body > * { position: absolute; left: 20px; width: 300px; height: 40px; margin: 0 }
 #field { top: 20px } #link { top: 80px } #picture { top: 140px } #files { top: 200px } #words { top: 260px }
 #far { top: 1800px } #press { top: 320px }
</style>
<input id=field value="some words"><a id=link href=/second>Second page</a><img id=picture src=/dot.png>
<input id=files type=file multiple accept=".txt,image/*"><p id=words>a needle and a needle</p>
<button id=press>Press</button><p id=far>the last needle</p>
<script>
 const on = (id, what, act) => document.getElementById(id).addEventListener(what, act);
 const say = words => document.title = words;
 on('field', 'input', e => say('typed ' + e.target.value));
 on('files', 'change', async e => say('got ' + (await Promise.all([...e.target.files].map(
   async f => f.name + ' ' + (await f.text()).trim()))).join(', ')));
 on('files', 'cancel', () => say('no files'));
 on('press', 'click', () => say('pressed at ' + Math.round(devicePixelRatio * 100) / 100 + ' ' + innerWidth));
 addEventListener('scroll', () => say('scrolled'));
</script>"""
# A page to point at: plain things, an area, and a code that shows as typed.
SHOP = b"""<!doctype html><meta charset=utf-8><title>Shop</title>
<style>
 * { box-sizing: border-box } body { margin: 0; font: 16px sans-serif; height: 2400px }
 body > * { position: absolute; left: 20px; width: 300px; height: 40px; margin: 0 }
 #buy { top: 20px } #name { top: 80px } #words { top: 140px } #more { top: 200px }
</style>
<button id=buy class="main wide">Buy now</button><input id=name placeholder="Your name" value="Ada typed this">
<p id=words>Free delivery</p><a id=more href="/second?token=sesame123456">More</a>
<script>
 document.getElementById('buy').addEventListener('click', () => document.title = 'bought');
 if (location.search) document.body.insertAdjacentHTML('beforeend',
   '<input style="top:260px" autocomplete=one-time-code value=424242>');
</script>"""
OTHERS = {
    "/more": MORE,
    "/shop": SHOP,
    "/shop?code": SHOP,
    "/dot.png": PICTURE,
    "/second": b"<!doctype html><title>Second</title><h1>The second page</h1>",
    "/guard": b"<!doctype html><title>Guarded</title><style>input,a{position:absolute;left:20px;width:300px;height:40px;"
              b"top:20px}a{top:80px}</style><input id=i><a href=/second>Leave</a>"
              b"<script>onbeforeunload = e => e.preventDefault()</script>",
    "/models": b"<!doctype html><title>x</title><script>document.title = 'models ' + "
               b"['LanguageModel', 'Summarizer', 'Translator', 'LanguageDetector', 'Writer'].filter(n => n in self)"
               b".length</script>",
    "/popup": b"<!doctype html><title>Sign-in window</title><style>button{position:absolute;left:20px;top:20px;"
              b"width:300px;height:40px}</style><button onclick=\"opener.postMessage('ada','*');window.close()\">"
              b"Continue</button>",
}


class Site(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == "/file":
            body, kind = b"a file\n", "application/octet-stream"
        else:
            body = OTHERS.get(self.path, PAGE)
            kind = "image/png" if self.path.endswith(".png") else "text/html"
        self.send_response(200 if self.path in ("/", "/file", *OTHERS) else 404)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        if self.path == "/file":
            self.send_header("Content-Disposition", 'attachment; filename="notes.txt"')
        self.end_headers()
        self.wfile.write(body)


KEYS = {"Return": 0xFF0D, "Escape": 0xFF1B, "Left": 0xFF51, "Down": 0xFF54, "F6": 0xFFC3, "Tab": 0xFF09,
        "BackSpace": 0xFF08, "Control": 0xFFE3, "Shift": 0xFFE1, "Alt": 0xFFE9, "Home": 0xFF50, "plus": ord("+"), "space": 0x20}
if MAC:
    KEYS = {key: key for key in KEYS}


class Window(object if MAC else compare.Window):
    """The window, with the compositor's pointer and keys."""

    def __init__(self, sandbox, compositor, out, scale):
        driver.Harlo.__init__(self, "browser-panel", out, size=compositor.size, env={
            "SLINT_SCALE_FACTOR": str(scale),
            "HARLO_GUI_ATTACH": json.dumps({"dir": sandbox["DIR"], "url": sandbox["URL"],
                                            "password": sandbox["PASSWORD"], "project": sandbox["PROJECT"]}),
            "HARLO_GUI_WAYLAND": compositor.name, "HARLO_GUI_DISPLAY": compositor.display,
            "HARLO_GUI_BINARY": BINARY})
        self.mode, self.compositor, self.sandbox = "browser", compositor, sandbox
        self.scale = scale

    def start(self):
        super().start()
        # Elements are found in logical pixels.
        self.size = tuple(round(side / self.scale) for side in self.size)
        return self

    def keysym(self, sym, down):
        d = self.compositor.dbus
        self.compositor.input.NotifyKeyboardKeysym(d.UInt32(sym), d.Boolean(down))
        time.sleep(0.03)

    def key(self, *combos):
        for combo in combos:
            syms = [KEYS.get(k) or ord(k) for k in combo.split("+")]
            for sym in syms:
                self.keysym(sym, True)
            for sym in reversed(syms):
                self.keysym(sym, False)
        self.settle()

    def type(self, text):
        for c in text:
            self.keysym(ord(c), True)
            self.keysym(ord(c), False)
        self.settle()

    def point(self, x, y):
        self.compositor.move(x * self.scale, y * self.scale + self.top)
        time.sleep(0.15)

    def right(self, x, y):
        """Asks for the menu at x, y of the page."""
        d = self.compositor.dbus
        page = self.find("Page view")[0]
        self.point(page.x + x, page.y + y)
        for down in (True, False):
            self.compositor.input.NotifyPointerButton(d.Int32(0x111), d.Boolean(down))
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


class Portal:
    """A desktop's file dialog on the window's own bus, which chooses at
    once what it's told to."""

    def __init__(self, bus):
        import dbus
        import dbus.mainloop.glib
        import dbus.service
        from gi.repository import GLib
        self.files, self.asked = [], []
        connection = dbus.bus.BusConnection(f"unix:path={bus}", mainloop=dbus.mainloop.glib.DBusGMainLoop())
        portal, chooser = self, "org.freedesktop.portal.FileChooser"

        class Request(dbus.service.Object):
            @dbus.service.signal("org.freedesktop.portal.Request", signature="ua{sv}")
            def Response(self, response, results):
                pass

        class Desktop(dbus.service.Object):
            @dbus.service.method(chooser, in_signature="ssa{sv}", out_signature="o", sender_keyword="sender")
            def OpenFile(self, _parent, title, options, sender=None):
                portal.asked.append((str(title), options))
                path = (f"/org/freedesktop/portal/desktop/request/{sender[1:].replace('.', '_')}/"
                        f"{options['handle_token']}")
                request = Request(connection, path)
                uris = dbus.Array([f"file://{file}" for file in portal.files], signature="s")

                def answer():
                    request.Response(0 if portal.files else 1, {"uris": uris} if portal.files else {})
                    request.remove_from_connection()
                GLib.timeout_add(300, answer)
                return dbus.ObjectPath(path)

            @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
            def Get(self, _interface, _name):
                return dbus.UInt32(4)

        self.name = dbus.service.BusName("org.freedesktop.portal.Desktop", connection)
        self.desktop = Desktop(connection, "/org/freedesktop/portal/desktop")
        threading.Thread(target=GLib.MainLoop().run, daemon=True).start()


def everyday(h, site):
    """The page's menu, zoom, find and files."""
    root = h.info["gui_root"]
    h.key("Control+l")
    h.type(site.removeprefix("http://") + "/more")
    h.key("Return")
    h.tab("More")
    h.settle(1)

    h.right(100, 100)
    h.wait("Open link in a new tab")
    h.shot("menu-link")
    h.click("Copy link")
    h.at(100, 40, clicks=3)
    h.key("Control+v")
    h.tab(f"typed {site}/second")
    h.right(100, 100)
    h.click("Open link in a new tab")
    h.tab("Second")
    h.right(40, 160)
    h.wait("Save picture")
    h.shot("menu-picture")
    h.click("Save picture")
    h.wait_says("Downloaded dot.png")
    ok("the menu of a link and of a picture")

    h.at(100, 40, clicks=3)
    h.right(100, 40)
    h.wait("Paste")
    h.shot("menu-field")
    h.click("Cut")
    h.tab("typed")
    h.right(100, 40)
    h.click("Paste")
    h.tab(f"typed {site}/second")
    h.right(100, 40)
    h.click("Undo")
    h.tab("typed")
    h.type("after")
    h.tab("typed after")
    h.right(400, 300)
    h.wait("Find in page…")
    h.shot("menu-page")
    h.key("Escape")
    h.wait_gone("Find in page…")
    ok("the menu of a field cuts, pastes and undoes, and the keyboard goes back to the page")

    h.at(100, 340)
    plain = h.wait_tab("pressed at ")
    h.key("Control+plus", "Control+plus")
    h.wait("125%", "Button")
    h.settle(0.5)
    h.shot("zoomed")
    h.at(100 * 1.25, 340 * 1.25)
    h.until("the page to be larger", lambda: h.wait_tab("pressed at ") != plain)
    print("      from", plain, "to", h.wait_tab("pressed at "))
    h.key("Control+-")
    h.wait("110%", "Button")
    h.point(h.find("Page view")[0].x + 200, h.find("Page view")[0].y + 300)
    h.keysym(KEYS["Control"], True)
    h.compositor.wheel(-1)
    h.keysym(KEYS["Control"], False)
    h.wait("125%", "Button")
    h.click("125%", "Button")
    h.wait_gone("125%", "Button")
    h.at(100, 340)
    h.until("the page's own size", lambda: h.wait_tab("pressed at ") == plain)
    ok("zoom with the keys, the wheel and its button")

    h.key("Control+f")
    h.wait("Find in page", "TextInput")
    h.type("needle")
    h.wait_says("1 of 3")
    h.settle(0.5)
    h.shot("find")
    h.key("Return", "Return")
    h.wait_says("3 of 3")
    h.tab("scrolled")
    h.key("Shift+Return")
    h.wait_says("2 of 3")
    h.type("x")
    h.wait_says("None")
    h.key("Escape")
    h.wait_gone("Find in page", "TextInput")
    h.key("Control+f", "Escape")
    ok("a text is found, on and back")
    if not MAC:
        files(h, root)
    h.key("Control+w")
    h.settle(0.5)


def files(h, root):
    """Files for a page, from the desktop's dialog."""
    portal = Portal(f"{root}/bus")
    for name in ("one", "two"):
        with open(f"{root}/{name}.txt", "w") as f:
            f.write(f"words of {name}")
    # (Finding left the page where the last one was.)
    h.key("Home")
    h.settle(0.5)
    h.at(60, 220)
    h.tab("no files")
    portal.files = [f"{root}/one.txt", f"{root}/two.txt"]
    h.at(60, 220)
    h.tab("got one.txt words of one, two.txt words of two")
    title, options = portal.asked[-1]
    print("      asked for:", title, [f"{f[0]}: " + " ".join(str(g[1]) for g in f[1]) for f in options["filters"]])
    ok("files are chosen in the desktop's dialog, or not")


def pointing(h, site):
    """Pointing at things on a page, for the message."""
    note = "Note about this"
    h.key("Control+l")
    h.type(site.removeprefix("http://") + "/shop")
    h.key("Return")
    h.tab("Shop")
    h.settle(1)
    h.click("Point at something on the page")
    page = h.find("Page view")[0]
    h.point(page.x + 100, page.y + 40)
    h.wait_says("button “Buy now”")
    h.settle(0.3)
    h.shot("point-under")
    h.at(100, 40)
    h.wait(note, "TextInput")
    h.settle(0.5)
    h.shot("point-box")
    h.type("make it green")
    h.key("Return")
    h.wait_says("1 · make it green")
    h.tab("Shop")
    ok("a click points at a button and doesn't press it")

    h.point(page.x + 10, page.y + 130)
    h.compositor.button(True)
    for x, y in ((60, 150), (200, 200), (340, 250)):
        h.point(page.x + x, page.y + y)
    h.shot("point-area")
    h.compositor.button(False)
    h.wait(note, "TextInput")
    h.type("these two closer")
    h.at(100, 100)
    h.wait_says("2 · these two closer")
    h.wait_says("field “Your name”")
    h.key("Escape")
    h.wait_gone(note, "TextInput")
    ok("an area is drawn, going on keeps its words, and Escape closes an empty box")

    mark = h.wait("Page note 1: make it green", "Button")
    h.point(page.x + 200, page.y + 300)
    h.compositor.wheel(1)
    h.until("the mark to go along", lambda: not h.find("Page note 1: make it green", "Button")
            or h.find("Page note 1: make it green", "Button")[0].y < mark.y - 5)
    h.compositor.wheel(-3)
    h.until("the mark to come back", lambda: h.find("Page note 1: make it green", "Button")
            and abs(h.find("Page note 1: make it green", "Button")[0].y - mark.y) < 2)
    h.settle(1)
    h.shot("point-marks")
    h.click("Page note 1: make it green", "Button")
    h.wait(note, "TextInput")
    h.key("Control+a")
    h.type("make it blue")
    h.shot("point-edit")
    h.key("Return")
    h.wait_says("1 · make it blue")
    h.key("Escape")
    h.wait_gone("Done", "Button")
    h.at(100, 40)
    h.tab("bought")
    ok("marks follow the page and open again, and Escape gives the page back")
    h.shot("point-chips")

    h.key("Control+l")
    h.type(site.removeprefix("http://") + "/shop?code")
    h.key("Return")
    h.wait_gone("Page note 1: make it blue", "Button")
    h.wait_says("1 · make it blue")
    h.click("Point at something on the page")
    h.at(100, 280)
    h.wait(note, "TextInput")
    h.type("what is this")
    h.key("Return")
    h.wait_says("3 · what is this")
    h.at(40, 220)
    h.wait(note, "TextInput")
    h.key("Return")
    h.wait_says("4 · link “More”")
    h.settle(1)
    h.shot("point-elsewhere")
    h.click("Done")
    h.fill(None, "Please do these.", where=composer)
    h.key("Return")
    h.wait_says("Please do these.")
    h.until("the message to leave", lambda: not h.says("1 · make it blue"))
    h.settle(1)
    h.shot("point-sent")
    sent = []
    for session in h.api("GET", "/api/session?limit=5")["data"]:
        for message in h.api("GET", f"/api/session/{session['id']}/message")["data"]:
            if message.get("type") == "user" and message.get("files"):
                sent.append(message)
    assert len(sent) == 1 and sent[0]["text"] == "Please do these.", "the message is the person's words alone"
    files = {f["name"]: base64.b64decode(f["data"]) for f in sent[0]["files"]}
    notes = files.pop("page-notes.md").decode()
    print("".join(f"      | {line}\n" for line in notes.splitlines()), end="")
    for name, picture in files.items():
        with open(os.path.join(h.shots_dir, f"sent-{name}"), "wb") as f:
            f.write(picture)
    # The page has no background of its own, which is white.
    if MAC:
        corner = panel.pixel(files["page-note-1.png"], 5, 5)
    else:
        from PIL import Image
        corner = Image.open(io.BytesIO(files["page-note-1.png"])).convert("RGB").getpixel((5, 5))
    assert corner == (255, 255, 255), f"the page's background is {corner}"
    for words in ("> make it blue", "> these two closer", "> what is this", "(The user added no words.)",
                  "button “Buy now”", 'class="main wide"', "button#buy", "link “More”"):
        assert words in notes, f"{words} is missing"
    for secret in ("Ada typed", "424242", "sesame"):
        assert secret not in notes, f"{secret} got out"
    assert sorted(files) == ["page-note-1.png", "page-note-2.png"], f"pictures: {sorted(files)}"
    ok("the message brings the notes and their pictures, without what is typed in fields, codes and keys")
    # (The keyboard goes back to the page.)
    h.at(500, 400)


def browsers(folder):
    """The processes that run Chromium from `folder`."""
    if MAC:
        return panel.browsers(folder)
    found, files = [], os.path.realpath(folder) + "/"
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            with open(f"/proc/{pid}/maps") as maps:
                if any(files in line and "libcef.so" in line for line in maps):
                    found.append(int(pid))
        except OSError:
            pass
    return found


def ok(what):
    print(f"{time.strftime('%H:%M:%S')}  ok    {what}", flush=True)


def get(h):
    """Chromium's files as a first use gets them: from the switch."""
    h.click("Browser panel", role="Checkbox")
    began = time.time()
    h.wait("Stop", "Button")
    h.shot("downloading")
    # At once: on a fast network it arrives within seconds.
    h.click("Stop")
    h.wait_gone("Stop", "Button")
    h.click("Download")
    h.until("Chromium to arrive", lambda: h.says("Unpacking"), 900)
    h.shot("unpacking")
    h.until("Chromium to unpack", lambda: h.find("Clear", "Button"), 180)
    h.shot("ready")
    ok(f"Chromium downloads, stops, downloads again and unpacks ({time.time() - began:.0f} s)")


def command(pid):
    """The words `pid` was started with."""
    if MAC:
        return panel.command(pid)
    with open(f"/proc/{pid}/cmdline") as f:
        return f.read()


def pss(pids):
    """The memory of `pids` in MB, what they share counted once."""
    if MAC:
        return panel.memory(pids)
    total = 0
    for pid in pids:
        with open(f"/proc/{pid}/smaps_rollup") as f:
            total += next(int(line.split()[1]) for line in f if line.startswith("Pss:"))
    return round(total / 1024)


def run(h, site, download):
    root = h.info["gui_root"]
    # A click in the window gives it the compositor's keyboard.
    h.point(900, 300)
    h.compositor.button(True)
    h.compositor.button(False)
    settings(h, "Browser")
    h.wait("Browser panel")
    h.shot("settings-off")
    if h.find("Browser", "Button", where=bars(h)):
        raise SystemExit("FAIL: the panel is offered while it's off")
    files = f"{root}/data/harlo/browser"
    if download:
        get(h)
    else:
        # Chromium's files, as if downloaded: the switch then finds them.
        os.makedirs(f"{root}/data/harlo", exist_ok=True)
        os.symlink(RUNTIME, files)
        h.click("Browser panel", role="Checkbox")
    h.settle()
    h.shot("settings-on")
    close_sheet(h)
    h.click("Browser")
    h.wait("Address", "TextInput")
    h.shot("empty")
    if browsers(files):
        raise SystemExit("FAIL: the browser runs before it's needed")
    ok("off by default, on from Settings, and no process before a page is opened")

    began = time.time()
    h.click("Address", "TextInput")
    h.type(site.removeprefix("http://") + "/")
    h.key("Return")
    h.tab("Start", 20)
    ok(f"an address opens a page ({time.time() - began:.1f} s with the typing)")
    h.settle(1)
    h.shot("page")
    print(f"      Harlo {pss([h.pid])} MB, the browser {pss(browsers(files))} MB", flush=True)

    h.at(100, 40)
    h.type("hi there")
    h.tab("typed hi there")
    h.key("BackSpace", "Return")
    h.tab("entered hi ther")
    ok("typing, Backspace and Enter")

    h.at(100, 100)
    h.tab("pressed 1")
    h.at(100, 100, clicks=2)
    h.tab("pressed 2")
    ok("a click and a double click")

    if MAC:
        panel.editing(h, ok)

    h.at(100, 520)
    for combo, says in (("Left", "key ArrowLeft 37"), ("a", "key a 65"), ("Tab", "key Tab 9")):
        h.key(combo)
        h.tab(says)
    ok("named keys")

    h.at(100, 280)
    h.settle(0.5)
    h.shot("list")
    h.key("Down", "Return")
    h.tab("chose Two")
    ok("a list opens over the page")

    h.at(100, 340)
    h.wait("Answer", "TextInput")
    h.shot("question")
    h.click("OK")
    h.tab("answered Ada")
    ok("a page's question, answered")

    h.at(60, 450, clicks=2)
    h.key("Control+c")
    h.at(100, 40, clicks=3)
    h.key("Control+v")
    h.tab("typed Selected")
    ok("copy and paste")

    h.at(100, 220)
    h.tab("Sign-in window")
    h.settle(1)
    h.shot("popup")
    h.at(100, 40)
    h.tab("signed in as ada")
    h.wait_gone("Sign-in window", "Tab")
    ok("a sign-in window opens as a tab, answers its page and closes")

    h.at(100, 160)
    h.tab("Second")
    # (Back shows the page as it was, with its title.)
    h.key("Alt+Left")
    h.tab("signed in as ada")
    h.click("Forward")
    h.tab("Second")
    h.click("Back")
    h.tab("signed in as ada")
    ok("links, back and forward")

    h.point(h.find("Page view")[0].x + 60, h.find("Page view")[0].y + 151)
    h.keysym(KEYS["Control"], True)
    h.compositor.button(True)
    h.compositor.button(False)
    h.keysym(KEYS["Control"], False)
    h.tab("Second")
    h.settle(0.5)
    h.key("Control+w")
    h.wait_gone("Second", "Tab")
    ok("a link opens in a new tab with Control, and Ctrl+W closes it")

    h.at(100, 400)
    h.wait_says("Downloaded notes.txt")
    h.shot("download")
    ok("a download")

    h.point(h.find("Page view")[0].x + 200, h.find("Page view")[0].y + 300)
    h.compositor.wheel(3)
    h.until("the page to scroll", lambda: any(e.label.startswith("scrolled") for e in h.find(None, "Tab")))
    ok("the wheel")

    h.key("Control+l")
    h.type(site.removeprefix("http://") + "/guard")
    h.key("Return")
    h.tab("Guarded")
    h.at(100, 40)
    h.type("draft")
    h.at(40, 95)
    h.wait("Leave", "Button")
    h.shot("leave")
    h.click("Stay")
    h.settle(1)
    if not h.find("Guarded", "Tab"):
        raise SystemExit("FAIL: the page was left")
    h.at(40, 95)
    h.click("Leave")
    h.tab("Second")
    ok("a page asks before it's left, and Ctrl+L goes to the address")

    h.key("Control+l")
    h.type(site.removeprefix("http://") + "/models")
    h.key("Return")
    h.tab("models 0")
    ok("no language models are offered to pages")
    h.key("Alt+Left")
    h.tab("Second")

    h.key("Control+t")
    h.wait("New tab", "Tab")
    everyday(h, site)
    pointing(h, site)

    h.key("Control+t")
    h.wait("New tab", "Tab")
    h.type("127.0.0.1:9/")
    h.key("Return")
    h.wait_says("This page didn't open")
    h.shot("failed")
    h.key("Control+w")
    h.settle(1)
    ok("a page that doesn't open says why")

    h.click("Close Browser")
    h.settle(1)
    h.click("Browser")
    h.settle(1)
    h.shot("again")
    for pid in browsers(files):
        # (The others are gone as soon as the first is.)
        if (words := command(pid)) and "--type=" not in words:
            os.kill(pid, 9)
    h.wait_says("The browser stopped")
    h.shot("stopped")
    h.click("Start again")
    h.until("the page to come back", lambda: h.find("Second", "Tab"), 20)
    ok("a browser that dies says so, and starts again with its tabs")

    while tabs := [e for e in h.find(None, "Button") if e.label.startswith("Close ") and e.label != "Close Browser"]:
        print("      closing", tabs[0].label)
        h.click(tabs[0].label)
        if len(tabs) == 1:
            break
    h.until("the browser to end", lambda: not browsers(files))
    ok("the last tab closed ends the browser")


def drive(args, run, attached=None):
    """Runs `run` with the window, on a display of its own and the server
    that `attached` describes, or else one of its own."""
    os.makedirs(args.out, exist_ok=True)
    if MAC:
        return drive_mac(args, run, attached)
    sandbox = attached or dict(line.split("=", 1) for line in subprocess.run(
        [f"{REPO}/tools/sandbox.sh"], capture_output=True, text=True, check=True).stdout.split())
    try:
        compositor = compare.Compositor(tuple(round(side * args.scale) for side in SIZE), 60)
        try:
            window = Window(sandbox, compositor, args.out, args.scale)
            try:
                # The first move and the first key make the pointer and the
                # keyboard: before the window, which has no clipboard if
                # they come after it.
                compositor.move(5, 5)
                window.key("Shift")
                window.start()
                run(window)
            except BaseException:
                try:
                    window.shot("last")
                    print("\n".join(map(repr, window.find(None, "Tab"))))
                    print(open(os.path.join(window.info["gui_root"], "harlo.log")).read()[-3000:])
                except Exception:
                    pass
                raise
            finally:
                window.stop()
        finally:
            compositor.stop()
    finally:
        if not attached:
            subprocess.run([f"{REPO}/tools/sandbox.sh", "stop", sandbox["DIR"]], check=False)


def drive_mac(args, run, attached):
    """Runs `run` with a window on a Mac's own screen."""
    env = {"HARLO_GUI_BINARY": BINARY}
    if attached:
        env["HARLO_GUI_ATTACH"] = json.dumps({"dir": attached["DIR"], "url": attached["URL"],
                                              "password": attached["PASSWORD"], "project": attached["PROJECT"]})
    window = panel.Window(args.out, SIZE, env)
    try:
        window.start()
        run(window)
    except BaseException:
        try:
            window.shot("last")
            print("\n".join(map(repr, window.find(None, "Tab"))))
            print(window.log(60))
        except Exception:
            pass
        raise
    finally:
        window.stop()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", default=f"{REPO}/target/browser/shots")
    parser.add_argument("--scale", type=float, default=1)
    parser.add_argument("--download", action="store_true")
    args = parser.parse_args()
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    drive(args, lambda window: run(window, f"http://127.0.0.1:{server.server_port}", args.download))


if __name__ == "__main__":
    main()
