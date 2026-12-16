#!/usr/bin/env python3
"""Writes Chinese and Japanese in the browser panel's page, with real input
methods in a real desktop.

    tools/browser-typing.py [--out DIR] [--scale 1.5]

The desktop is a headless GNOME Shell of its own, with its own home, runtime
folder and buses (the system's too), so it reaches nothing of the user's.
IBus runs in it, as it does for a person. The rest is as in
tools/browser-panel.py, whose builds it needs.

It needs gnome-shell, ibus-libpinyin and ibus-anthy.
"""

import argparse
import http.server
import importlib.util
import os
import subprocess
import tempfile
import threading
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
spec = importlib.util.spec_from_file_location("browser_panel", f"{REPO}/tools/browser-panel.py")
panel = importlib.util.module_from_spec(spec)
spec.loader.exec_module(panel)
compare, ok = panel.compare, panel.ok

PAGE = b"""<!doctype html><meta charset=utf-8><title>Writing</title>
<style>input,p{position:absolute;left:200px;width:300px;height:40px;font:20px sans-serif;margin:0}
 input{top:150px} p{top:60px}</style><p id=seen></p><input id=field>
<script>
 const field = document.getElementById('field');
 field.addEventListener('compositionupdate', e => document.title = 'writing ' + e.data);
 field.addEventListener('compositionend', e => document.title = 'wrote ' + field.value);
 field.addEventListener('input', e => e.isComposing || (document.title = 'wrote ' + field.value));
</script>"""


class Site(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(PAGE)))
        self.end_headers()
        self.wfile.write(PAGE)


class Desktop(compare.Compositor):
    """A headless GNOME Shell whose only input source is `engine`."""

    def __init__(self, size, engine):
        self.size = size
        self.root = tempfile.mkdtemp(prefix="harlo-desktop.")
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(("XDG_", "CLAUDE", "GNOME_", "IBUS")) and k not in (
                   "WAYLAND_DISPLAY", "DISPLAY", "GTK_IM_MODULE", "QT_IM_MODULE", "XMODIFIERS")}
        for var, sub in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                         ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache"), ("XDG_RUNTIME_DIR", "run")):
            env[var] = os.path.join(self.root, sub)
            os.makedirs(env[var], mode=0o700)
        env["GSETTINGS_BACKEND"] = "keyfile"
        env["NO_AT_BRIDGE"] = "1"
        settings = os.path.join(self.root, "config", "glib-2.0", "settings")
        os.makedirs(settings)
        with open(os.path.join(settings, "keyfile"), "w") as f:
            f.write(f"""[org/gnome/desktop/input-sources]
sources=[('ibus', '{engine}')]

[org/gnome/desktop/interface]
enable-hot-corners=false

[org/gnome/shell]
welcome-dialog-last-shown-version='99'
disable-user-extensions=true
""")
        self.children = []
        # The system's bus is a stand-in too, with nobody on it.
        for bus, var in (("bus", "DBUS_SESSION_BUS_ADDRESS"), ("system", "DBUS_SYSTEM_BUS_ADDRESS")):
            socket = os.path.join(self.root, bus)
            with open(f"{socket}.conf", "w") as f:
                f.write(compare.BUS.format(socket=socket))
            self.children.append(subprocess.Popen(
                ["dbus-daemon", f"--config-file={socket}.conf", "--nofork", "--nopidfile"], env=env))
            while not os.path.exists(socket):
                time.sleep(0.05)
            env[var] = f"unix:path={socket}"
        self.address = env["DBUS_SESSION_BUS_ADDRESS"]
        self.env = env
        self.name = os.path.join(env["XDG_RUNTIME_DIR"], "wayland-9")
        self.log = open(os.path.join(self.root, "shell.log"), "wb")
        self.children.append(subprocess.Popen(
            ["gnome-shell", "--headless", "--virtual-monitor", f"{size[0]}x{size[1]}@60",
             "--wayland-display", "wayland-9"],
            env=env, stdout=self.log, stderr=subprocess.STDOUT, start_new_session=True))
        import dbus
        self.dbus = dbus
        self.bus = dbus.bus.BusConnection(self.address)
        deadline = time.time() + 40
        while not (os.path.exists(self.name) and self.bus.name_has_owner("org.gnome.Shell")
                   and self.bus.name_has_owner("org.gnome.Mutter.RemoteDesktop")):
            if time.time() > deadline or self.children[-1].poll() is not None:
                print(open(self.log.name).read()[-3000:])
                self.stop()
                raise SystemExit("the desktop didn't start")
            time.sleep(0.2)
        # Its X side isn't used: the window is a Wayland one.
        self.display = ":0"
        owner = "org.gnome.Mutter.RemoteDesktop"
        path = dbus.Interface(self.bus.get_object(owner, "/org/gnome/Mutter/RemoteDesktop"), owner).CreateSession()
        self.input = dbus.Interface(self.bus.get_object(owner, path), owner + ".Session")
        self.input.Start()
        # Pictures of the whole screen go only to who has this name.
        self.bus.request_name("org.freedesktop.impl.portal.desktop.gnome")
        time.sleep(3)
        # The desktop starts with its overview open.
        self.move(5, 5)
        self.escape()
        time.sleep(1.5)

    def shot(self, path):
        """A picture of the whole screen, with the input method's choices."""
        shooter = self.dbus.Interface(
            self.bus.get_object("org.gnome.Shell.Screenshot", "/org/gnome/Shell/Screenshot"),
            "org.gnome.Shell.Screenshot")
        done, saved = shooter.Screenshot(False, False, path)
        if not done:
            raise SystemExit("FAIL: no picture of the screen")
        return saved


def write(h, out, site, engine, keys, half, whole, finish):
    root = h.info["gui_root"]
    h.point(900, 300)
    h.compositor.button(True)
    h.compositor.button(False)
    panel.settings(h, "Browser")
    h.wait("Browser panel")
    os.makedirs(f"{root}/data/harlo", exist_ok=True)
    os.symlink(panel.RUNTIME, f"{root}/data/harlo/browser")
    h.click("Browser panel", role="Checkbox")
    h.settle()
    panel.close_sheet(h)
    h.click("Browser")
    h.wait("Address", "TextInput")
    # (Addresses aren't typed here: the input method would have them.)
    h.fill("Address", site)
    h.click("Address", "TextInput")
    h.key("Return")
    h.tab("Writing", 20)
    h.settle(1)
    h.at(250, 170)
    h.settle(0.5)
    h.type(keys)
    h.wait_tab("writing ")
    h.settle(1)
    h.compositor.shot(os.path.abspath(f"{out}/typing-{engine}.png"))
    shown = h.wait_tab("writing ")
    print("      while", shown)
    if half not in shown:
        raise SystemExit(f"FAIL: the page doesn't show {half}")
    h.key(*finish)
    h.tab(f"wrote {whole}")
    h.type(keys[:2])
    h.wait_tab("writing ")
    h.key("Escape")
    h.until("it to be given up", lambda: h.find(f"wrote {whole}", "Tab"))
    ok(f"{engine}: {keys} writes {whole}, and Escape gives up what's being written")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", default=f"{REPO}/target/browser/shots")
    parser.add_argument("--scale", type=float, default=1)
    args = parser.parse_args()
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    site = f"http://127.0.0.1:{server.server_port}/"
    for engine, *words in (("libpinyin", "nihao", "你好", "你好", ["space"]),
                           ("anthy", "nihongo", "にほ", "日本語", ["space", "Return"])):
        panel.compare.Compositor = lambda size, _rate, engine=engine: Desktop(size, engine)
        panel.drive(args, lambda h: write(h, args.out, site, engine, *words))


if __name__ == "__main__":
    main()
