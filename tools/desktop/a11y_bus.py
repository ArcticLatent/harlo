"""Stands in for at-spi-bus-launcher on a private session bus.

Starts a dbus-daemon for accessibility, then answers org.a11y.Bus.GetAddress
and keeps org.a11y.Status's IsEnabled switch, so toolkits and clients find
it. The switch starts on, or off with HARLO_A11Y_ENABLED=0.
"""

import ctypes
import os
import signal
import subprocess
import sys

from gi.repository import Gio, GLib

daemon = subprocess.Popen(
    ["dbus-daemon", "--config-file=/usr/share/defaults/at-spi2/accessibility.conf",
     "--nofork", "--print-address"],
    stdout=subprocess.PIPE, text=True,
    # The bus ends with this process, however it ends.
    preexec_fn=lambda: ctypes.CDLL(None).prctl(1, signal.SIGTERM))
ADDRESS = daemon.stdout.readline().strip()
print(ADDRESS, flush=True)

XML = """
<node>
  <interface name="org.a11y.Bus"><method name="GetAddress"><arg type="s" direction="out"/></method></interface>
  <interface name="org.a11y.Status">
    <property name="IsEnabled" type="b" access="readwrite"/>
    <property name="ScreenReaderEnabled" type="b" access="readwrite"/>
  </interface>
</node>"""
info = Gio.DBusNodeInfo.new_for_xml(XML)


def call(_conn, _sender, _path, _iface, method, _params, invocation):
    if method == "GetAddress":
        invocation.return_value(GLib.Variant("(s)", (ADDRESS,)))


switches = {"IsEnabled": os.environ.get("HARLO_A11Y_ENABLED", "1") != "0",
            "ScreenReaderEnabled": False}


def get(_conn, _sender, _path, _iface, prop):
    return GLib.Variant("b", switches.get(prop, False))


def set_(conn, _sender, path, iface, prop, value):
    switches[prop] = value.get_boolean()
    conn.emit_signal(None, path, "org.freedesktop.DBus.Properties", "PropertiesChanged",
                     GLib.Variant("(sa{sv}as)", (iface, {prop: value}, [])))
    return True


def acquired(conn, _name):
    for iface in info.interfaces:
        conn.register_object("/org/a11y/bus", iface, call, get, set_)


Gio.bus_own_name(Gio.BusType.SESSION, "org.a11y.Bus", Gio.BusNameOwnerFlags.NONE,
                 acquired, None, lambda *_: sys.exit(1))
try:
    GLib.MainLoop().run()
finally:
    daemon.terminate()
