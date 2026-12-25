"""A small GTK 4 window with known contents, for desktop-control tests.

"Name" is a text field whose text "Typed: …" repeats, "Password" a password
field, "Press me" a button counted by "Clicked N times", and "Rebuild"
puts a new "Press me" button where the old one was. "Mouse: …" tells what
the mouse did last: a right or double click on "Spot", "Card" dropped on
"Tray", or how far the list of lines was scrolled.
"""

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gio, Gtk  # noqa: E402


def build(app):
    win = Gtk.ApplicationWindow(application=app, title="Probe Target")
    win.set_default_size(480, 600)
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

    mouse = Gtk.Label(label="Mouse: nothing")
    for thing in mouse_things(lambda what: mouse.set_label(f"Mouse: {what}")):
        box.append(thing)
    box.append(mouse)

    win.set_child(box)
    win.present()


def mouse_things(tell):
    """What only a mouse can use: a row of buttons and a list."""
    row = Gtk.Box(spacing=8, homogeneous=True)
    spot, card, tray, more = (Gtk.Button(label=name) for name in ("Spot", "Card", "Tray", "More"))
    for button in (spot, card, tray, more):
        row.append(button)

    # A menu on the right button, as most things have.
    actions = Gio.SimpleActionGroup()
    items = Gio.Menu()
    for name in ("Paint", "Fold"):
        action = Gio.SimpleAction.new(name.lower(), None)
        action.connect("activate", lambda _action, _value, name=name: tell(f"menu {name}"))
        actions.add_action(action)
        items.append(name, f"more.{name.lower()}")
    more.insert_action_group("more", actions)
    menu = Gtk.PopoverMenu.new_from_model(items)
    menu.set_parent(more)
    opens = Gtk.GestureClick(button=Gdk.BUTTON_SECONDARY)
    opens.connect("pressed", lambda *_: menu.popup())
    more.add_controller(opens)

    clicks = Gtk.GestureClick(button=0, propagation_phase=Gtk.PropagationPhase.CAPTURE)

    def pressed(gesture, times, _x, _y):
        if gesture.get_current_button() == Gdk.BUTTON_SECONDARY:
            tell("right click")
        elif times == 2:
            tell("double click")

    clicks.connect("pressed", pressed)
    spot.add_controller(clicks)

    # (Some compositors call a drop inside one app cancelled once it is done,
    # so whether it was taken is noted here.)
    taken = []

    def dropped(_target, what, _x, _y):
        taken.append(what)
        tell(f"{what} dropped")
        return True

    source = Gtk.DragSource(propagation_phase=Gtk.PropagationPhase.CAPTURE)
    source.connect("prepare", lambda *_: taken.clear() or Gdk.ContentProvider.new_for_value("card"))
    source.connect("drag-end", lambda *_: taken or tell("not dropped"))
    card.add_controller(source)
    target = Gtk.DropTarget.new(str, Gdk.DragAction.COPY)
    target.connect("drop", dropped)
    tray.add_controller(target)

    lines = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    lines.append(Gtk.Button(label="First line"))
    for number in range(60):
        lines.append(Gtk.Label(label=f"line {number}", accessible_role=Gtk.AccessibleRole.PRESENTATION))
    scrolled = Gtk.ScrolledWindow(child=lines, vexpand=True, min_content_height=200)
    scrolled.get_vadjustment().connect(
        "value-changed", lambda way: tell(f"scrolled to {way.get_value():.0f}"))
    return row, scrolled


app = Gtk.Application(application_id="run.harlo.ProbeTarget")
app.connect("activate", build)
app.run(None)
