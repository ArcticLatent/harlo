"""A small GTK 4 window with known contents, for desktop-control tests.

"Name" is a text field whose text "Typed: …" repeats, "Password" a password
field, "Press me" a button counted by "Clicked N times", and "Rebuild"
puts a new "Press me" button where the old one was.
"""

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk  # noqa: E402


def build(app):
    win = Gtk.ApplicationWindow(application=app, title="Probe Target")
    win.set_default_size(480, 360)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
    for side in ("top", "bottom", "start", "end"):
        getattr(box, f"set_margin_{side}")(16)

    name = Gtk.Entry()
    name.set_placeholder_text("Name")
    name.update_property([Gtk.AccessibleProperty.LABEL], ["Name"])
    box.append(name)

    secret = Gtk.PasswordEntry()
    secret.set_text("hunter2-secret")
    secret.update_property([Gtk.AccessibleProperty.LABEL], ["Password"])
    box.append(secret)

    count = Gtk.Label(label="Clicked 0 times")
    clicks = {"n": 0}

    def on_click(_button):
        clicks["n"] += 1
        count.set_label(f"Clicked {clicks['n']} times")

    slot = Gtk.Box()
    box.append(slot)

    def place_button():
        child = slot.get_first_child()
        if child is not None:
            slot.remove(child)
        button = Gtk.Button(label="Press me", hexpand=True)
        button.connect("clicked", on_click)
        slot.append(button)

    place_button()
    rebuild = Gtk.Button(label="Rebuild")
    rebuild.connect("clicked", lambda _b: place_button())
    box.append(rebuild)
    box.append(count)

    echo = Gtk.Label(label="")
    name.connect("changed", lambda e: echo.set_label(f"Typed: {e.get_text()}"))
    box.append(echo)

    win.set_child(box)
    win.present()


app = Gtk.Application(application_id="run.harlo.ProbeTarget")
app.connect("activate", build)
app.run(None)
