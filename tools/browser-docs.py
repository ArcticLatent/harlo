#!/usr/bin/env python3
"""The picture of the browser in the website's documentation.

    tools/browser-docs.py          # shoot it dark and light, and cut it
    tools/browser-docs.py cut      # site/assets/browser-point*.webp again, from the shots

The real window, at twice its size and in the website's themes, has a small
shop's page in the browser panel with two things on it pointed at. It runs
like tools/browser-panel.py: a server and a home of its own, the scripted
model, a private display, and a page served here. The shots are kept in
target/browser/docs.

Build first, as tools/browser-panel.py says.
"""

import http.server
import importlib.util
import os
import subprocess
import sys
import threading
from pathlib import Path
from types import SimpleNamespace

import dbus.bus
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
ROOT = HERE.parent


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


panel = load("browser_panel", HERE / "browser-panel.py")
site = load("site_shots", HERE / "site-shots.py")
from _common import open_project_session, send  # noqa: E402

OUT = ROOT / "target/browser/docs"
SIZE = (1440, 900)
SCALE = 2
# The one the sample answer names; it has to be free.
PORT = 3000
NOTES = [("button", "say Add to basket"), ("heading", "make this larger")]

PAGE = b"""<!doctype html>
<html lang="en"><meta charset="utf-8"><title>Corner Bakery</title>
<style>
body { margin: 0; font: 16px/1.5 sans-serif; background: #fdf8f1; color: #3b2a1e }
header { padding: 18px 28px; font-weight: 700; font-size: 18px; background: #fff; border-bottom: 1px solid #eadfd0 }
main { padding: 30px 28px }
h1 { font-size: 24px; margin: 0 0 6px; width: max-content }
p { margin: 0 0 22px; color: #6d5a4b }
.row { display: flex; gap: 18px }
.card { background: #fff; border: 1px solid #eadfd0; border-radius: 12px; padding: 18px; width: 190px }
.art { height: 96px; border-radius: 8px; margin-bottom: 14px }
.card b { display: block } .card span { color: #8a7666 }
button { margin-top: 14px; border: 0; border-radius: 8px; padding: 9px 16px; background: #b4552d; color: #fff;
         font: 600 14px sans-serif }
</style>
<header>Corner Bakery</header>
<main><h1>Baked this morning</h1><p>Order by noon and pick it up today.</p>
<div class="row">
<div class="card"><div class="art" style="background:linear-gradient(135deg,#e9b872,#b4713a)"></div>
<b>Sourdough loaf</b><span>6.50</span><br><button>Submit</button></div>
<div class="card"><div class="art" style="background:linear-gradient(135deg,#f3d9a4,#d99a4e)"></div>
<b>Butter croissant</b><span>3.20</span><br><button>Submit</button></div>
</div></main></html>"""

PROMPT = "Add a page for the bakery with today's bread, and start it on port 3000."
ANSWER = ("The page is up at http://localhost:3000. It lists today’s bread with a price and a button for each.\n\n"
          "- `index.html` has the page\n- `bread.json` has the list, so adding a loaf is one line")


class Page(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(PAGE)


class Window(panel.Window):
    """The window in one of the website's themes."""

    def __init__(self, *args):
        super().__init__(*args)
        self.preferences |= {"appearance": Window.theme, "dark_theme": site.THEMES["dark"],
                             "light_theme": site.THEMES["light"]}


def scene(h, address):
    root = h.info["gui_root"]
    h.point(900, 300)
    h.compositor.button(True)
    h.compositor.button(False)
    # As on a desktop with a keyring, so that the panel doesn't say there's none.
    # (The loop refuses what Chromium asks of it, which then keeps nothing.)
    keyring = dbus.bus.BusConnection(f"unix:path={root}/bus", mainloop=DBusGMainLoop())
    keyring.request_name("org.freedesktop.secrets")
    threading.Thread(target=GLib.MainLoop().run, daemon=True).start()
    os.makedirs(f"{root}/data/harlo", exist_ok=True)
    os.symlink(panel.RUNTIME, f"{root}/data/harlo/browser")
    panel.settings(h, "Browser")
    h.click("Browser panel", role="Checkbox")
    h.settle()
    panel.close_sheet(h)
    h.info.setdefault("sandbox", h.sandbox["DIR"])
    site.script(h, PROMPT, [[("say", ANSWER)]])
    open_project_session(h, "Bakery page")
    send(h, PROMPT)
    h.wait_says("adding a loaf is one line")
    h.click("Browser", where=panel.bars(h))
    h.wait("Address", "TextInput")
    h.fill("Address", address)
    h.key("Return")
    h.tab("Corner Bakery")
    h.settle(1)
    h.click("Point at something on the page")
    for (x, y), (_, words) in zip([(70, 385), (120, 112)], NOTES):
        h.at(x, y)
        h.wait("Note about this", "TextInput")
        h.type(words)
        h.key("Return")
        h.wait_says(words)
        h.settle(0.5)
    # Off the page, which would be outlined under the pointer.
    h.point(700, 480)
    h.settle(0.6)
    os.replace(h.shot("point"), os.path.join(h.shots_dir, "point.png"))


def shoot():
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Page)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    panel.SIZE, panel.Window = SIZE, Window
    for mode in ("dark", "light"):
        Window.theme = mode
        sandbox = dict(line.split("=", 1) for line in subprocess.run(
            [HERE / "sandbox.sh"], capture_output=True, text=True, check=True).stdout.split())
        try:
            site.name_model(sandbox["DIR"])
            args = SimpleNamespace(out=str(OUT / mode), scale=SCALE)
            panel.drive(args, lambda h: scene(h, f"localhost:{PORT}"), sandbox)
        finally:
            subprocess.run([HERE / "sandbox.sh", "stop", sandbox["DIR"]], check=False)


def cut():
    from PIL import Image

    for mode, suffix in (("dark", ""), ("light", "-light")):
        image = Image.open(OUT / mode / "point.png").convert("RGB")
        # The panel alone, from its title to the end of the page's cards.
        panel_side = image.crop((1666, 162, image.width, 1500))
        for name, picture, width in (("browser-point" + suffix, image, 1102),
                                     ("browser-point" + suffix + "-2x", image, image.width),
                                     ("browser-point-narrow" + suffix, panel_side, panel_side.width)):
            out = picture.resize((width, round(picture.height * width / picture.width)), Image.LANCZOS)
            path = ROOT / "site/assets" / f"{name}.webp"
            out.save(path, "WEBP", quality=84, method=6)
            print(f"{path.relative_to(ROOT)}  {out.width}×{out.height}  {path.stat().st_size // 1024} KB")


if __name__ == "__main__":
    if sys.argv[1:] != ["cut"]:
        shoot()
    cut()
