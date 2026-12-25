"""What gets in the way of a click or a key, for desktop-control tests:

    scene.py cover|panel|launcher|lock|old

"cover" is a window over others, "panel" a sheet over the whole screen that
takes no keys, "launcher" a small panel that takes them all, "lock" a locked
screen, which "unlock" on standard input opens again. "old" is a GTK 3 app
that draws its own title bar and shadow, with a button counted by "Clicked N
times" and a field "Name".

Prints "ready" once it shows. The first four aren't on the accessibility bus,
so they are never taken for the app under test.
"""

import ctypes
import os
import sys

KIND = sys.argv[1]
if KIND != "old":
    os.environ["GTK_A11Y"] = "none"
if KIND in ("panel", "launcher", "lock"):
    # It must be loaded before Wayland's own library is.
    ctypes.CDLL("libgtk4-layer-shell.so.0")

import gi  # noqa: E402

gi.require_version("Gtk", "3.0" if KIND == "old" else "4.0")
from gi.repository import GLib, Gtk  # noqa: E402


def ready():
    print("ready", flush=True)
    return False


def old():
    # The name accessibility gives it: the probe app's, whose place it takes.
    GLib.set_prgname("python3")
    win = Gtk.Window(title="Old Probe")
    bar = Gtk.HeaderBar(title="Old Probe", show_close_button=True)
    win.set_titlebar(bar)
    win.set_default_size(420, 300)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, margin=12)
    name = Gtk.Entry()
    name.get_accessible().set_name("Name")
    count = Gtk.Label(label="Clicked 0 times")
    clicks = [0]

    def clicked(_button):
        clicks[0] += 1
        count.set_label(f"Clicked {clicks[0]} times")

    button = Gtk.Button(label="Press me")
    button.connect("clicked", clicked)
    for child in (name, button, count):
        box.pack_start(child, False, False, 0)
    win.add(box)
    win.connect("destroy", Gtk.main_quit)
    win.show_all()
    GLib.timeout_add(500, ready)
    Gtk.main()


def main():
    app = Gtk.Application(application_id=f"run.harlo.Scene.{KIND}")

    def activate(app):
        if KIND == "lock":
            from gi.repository import Gdk, Gtk4SessionLock

            lock = Gtk4SessionLock.Instance.new()
            lock.connect("locked", lambda _lock: ready())
            app.hold()

            def monitor(_lock, monitor):
                sheet = Gtk.ApplicationWindow(application=app)
                sheet.set_child(Gtk.Entry(text=""))
                _lock.assign_window_to_monitor(sheet, monitor)

            lock.connect("monitor", monitor)
            lock.lock()

            def opened(_source, _condition):
                if sys.stdin.readline().strip() == "unlock":
                    lock.unlock()
                    Gdk.Display.get_default().sync()
                    ready()
                    return False
                return True

            GLib.io_add_watch(0, GLib.IO_IN, opened)
            return
        win = Gtk.ApplicationWindow(application=app, title=KIND.capitalize())
        win.set_child(Gtk.Label(label=KIND))
        win.set_default_size(400, 300)
        if KIND != "cover":
            from gi.repository import Gtk4LayerShell as Layer

            Layer.init_for_window(win)
            Layer.set_layer(win, Layer.Layer.OVERLAY if KIND == "panel" else Layer.Layer.TOP)
            if KIND == "panel":
                for edge in (Layer.Edge.LEFT, Layer.Edge.RIGHT, Layer.Edge.TOP, Layer.Edge.BOTTOM):
                    Layer.set_anchor(win, edge, True)
            else:
                win.set_default_size(80, 40)
                Layer.set_anchor(win, Layer.Edge.LEFT, True)
                Layer.set_keyboard_mode(win, Layer.KeyboardMode.EXCLUSIVE)
        win.present()
        GLib.timeout_add(500, ready)

    app.connect("activate", activate)
    app.run(None)


if KIND == "old":
    gi.require_version("Gdk", "3.0")
    old()
else:
    if KIND == "lock":
        gi.require_version("Gtk4SessionLock", "1.0")
    elif KIND != "cover":
        gi.require_version("Gtk4LayerShell", "1.0")
    main()
