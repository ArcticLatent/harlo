#!/usr/bin/env python3
"""Drives the browser's panel in the real window.

    tools/browser-panel.py [--out DIR] [--scale 1.5] [--download]

Harlo runs on a headless mutter of its own (tools/parley-lab's) against a
sandbox, with a scratch home, so nothing shows on the desktop and no setting
or sign-in of the user's is touched. The pages come from a server in this
script; nothing else goes on the network. The pointer and the keys are the
compositor's, so they go the whole way a person's do.

It needs:
- the window: SLINT_EMIT_DEBUG_INFO=1 cargo build -p harlo
  --features slint/mcp --target-dir target/mcp
- the server: cargo build -p harlo-server
- the browser's program beside the window, and Chromium's files unpacked in
  target/browser/runtime (see browser-helper/README.md).

--scale runs it as on a display of that scale. --download gets Chromium's files
as a first use does, 333 MB from their own site: the one thing that goes on
the network.

Each check prints as it passes; one that fails ends the run.
"""

import argparse
import http.server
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
import compare  # noqa: E402
import driver  # noqa: E402
from _common import bars, close_sheet, settings  # noqa: E402

BINARY = f"{REPO}/target/mcp/debug/harlo"
RUNTIME = f"{REPO}/target/browser/runtime"
SIZE = (1500, 950)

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
OTHERS = {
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
            body, kind = OTHERS.get(self.path, PAGE), "text/html"
        self.send_response(200 if self.path in ("/", "/file", *OTHERS) else 404)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        if self.path == "/file":
            self.send_header("Content-Disposition", 'attachment; filename="notes.txt"')
        self.end_headers()
        self.wfile.write(body)


KEYS = {"Return": 0xFF0D, "Escape": 0xFF1B, "Left": 0xFF51, "Down": 0xFF54, "F6": 0xFFC3, "Tab": 0xFF09,
        "BackSpace": 0xFF08, "Control": 0xFFE3, "Shift": 0xFFE1, "Alt": 0xFFE9}


class Window(compare.Window):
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

    def at(self, x, y, clicks=1):
        """Clicks the page at x, y of its own."""
        page = self.find("Web page")[0]
        self.point(page.x + x, page.y + y)
        for _ in range(clicks):
            self.compositor.button(True)
            time.sleep(0.04)
            self.compositor.button(False)
            time.sleep(0.04)
        self.settle()

    def tab(self, title, timeout=10):
        """Waits for a browser tab called `title`."""
        return self.wait(title, "Tab", timeout)


def browsers(folder):
    """The processes that run from `folder`."""
    found = []
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            if os.readlink(f"/proc/{pid}/exe").startswith(os.path.realpath(folder)):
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
    h.settle(2)
    h.shot("downloading")
    h.click("Stop")
    h.wait_gone("Stop", "Button")
    h.click("Download")
    h.until("Chromium to arrive", lambda: h.says("Unpacking"), 900)
    h.shot("unpacking")
    h.until("Chromium to unpack", lambda: h.find("Clear", "Button"), 180)
    h.shot("ready")
    ok(f"Chromium downloads, stops, downloads again and unpacks ({time.time() - began:.0f} s)")


def pss(pids):
    """The memory of `pids` in MB, what they share counted once."""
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

    h.point(h.find("Web page")[0].x + 60, h.find("Web page")[0].y + 151)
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

    h.point(h.find("Web page")[0].x + 200, h.find("Web page")[0].y + 300)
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
        if f"--type=" not in open(f"/proc/{pid}/cmdline").read():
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
