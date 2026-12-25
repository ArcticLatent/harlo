#!/usr/bin/env python3
"""Drives an agent using another app on the desktop, in the real window.

    tools/desktop-agents.py [--umbriel] [--out DIR]

Harlo runs through tools/gui-drive.py on an invisible X display with a
private session bus and a scratch home, against a sandbox server whose
scripted model calls the desktop's tools. This script starts an
accessibility bus on that private bus, and the test app of
tools/desktop/probe_app.py on that display, so the agent reads and uses an
app of its own; nothing of the user's desktop is reached.

It runs inside bwrap with no /dev/input, so nothing it starts could send
input to the real desktop, and refuses to run if /dev/uinput is reachable.

With --umbriel, Harlo and the test app are Wayland windows on a headless
Umbriel (tools/desktop/umbriel.py) instead.

It needs the window built with Slint's MCP server:
SLINT_EMIT_DEBUG_INFO=1 cargo build -p harlo --features slint/mcp
--target-dir target/mcp, and the server: cargo build -p harlo-server.

Each check prints as it passes; one that fails ends the run.
"""

import argparse
import glob
import json
import os
import re
import subprocess
import sys
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
sys.dont_write_bytecode = True
sys.path[:0] = [os.path.join(REPO, "tools", "desktop"), os.path.join(REPO, "tools", "verify"), os.path.join(REPO, "tools", "verify", "scenarios")]
import driver  # noqa: E402
from umbriel import Umbriel  # noqa: E402
from _common import close_sheet, open_project_session, settings  # noqa: E402

BINARY = f"{REPO}/target/mcp/debug/harlo"
TOOLS = f"{REPO}/tools/desktop"
ALLOW, REFUSE = "Allow for this chat", "Don't allow"
APP = "python3"


KEYS = {"Escape": "\u001b", "Return": "\n", "Tab": "\t"}


class WaylandHarlo(driver.Harlo):
    """A Harlo window on a headless Umbriel: its keys go through Slint's test
    server, as there is no X display to send them on."""

    def __init__(self, name, shots_dir, env=None):
        self.umbriel = Umbriel()
        super().__init__(name, shots_dir, size=(1500, 950), env={
            **(env or {}), "HARLO_GUI_WAYLAND": self.umbriel.socket, "HARLO_GUI_DISPLAY": ":none"})

    def key(self, *combos):
        for combo in combos:
            self.call("dispatch_key_event", text=KEYS[combo])
        self.settle()

    def measure(self):
        """Takes the size the compositor gave the window."""
        size = self.call("get_window_properties")["size"]
        self.size = (round(size["width"]), round(size["height"]))

    def start(self):
        super().start()
        self.measure()
        return self

    def stop(self):
        super().stop()
        self.umbriel.stop()


def window(name, out, umbriel, env=None):
    """A Harlo window on a private X display, or on a headless Umbriel."""
    env = {"HARLO_GUI_BINARY": BINARY, **(env or {})}
    if umbriel:
        return WaylandHarlo(name, out, env=env)
    return driver.Harlo(name, out, size=(1500, 950), env=env)


def sandboxed(script):
    """Runs `script` again inside bwrap, without /dev/input or /dev/uinput."""
    if os.environ.get("HARLO_DESKTOP_SANDBOX"):
        if os.path.exists("/dev/uinput"):
            raise SystemExit(f"{os.path.basename(script)}: /dev/uinput is reachable; refusing to run")
        return
    gpu = [arg for device in ("/dev/dri", *glob.glob("/dev/nvidia*"))
           for arg in ("--dev-bind-try", device, device)]
    os.execvp("bwrap", ["bwrap", "--dev-bind", "/", "/", "--dev", "/dev", *gpu, "--tmpfs", "/dev/input",
                        "--setenv", "HARLO_DESKTOP_SANDBOX", "1",
                        sys.executable, "-I", os.path.abspath(script), *sys.argv[1:]])


def ok(what):
    print(f"ok: {what}", flush=True)


def must(said, *words):
    for word in words:
        if word not in said:
            raise SystemExit(f"FAIL: no {word!r} in: {said[:3000]}")


def mustnt(said, *words):
    for word in words:
        if word in said:
            raise SystemExit(f"FAIL: {word!r} in: {said[:3000]}")


def said(result):
    """The text a call's result gave the agent."""
    text = "".join(part.get("text", "") for part in json.loads(result).get("content") or [])
    try:
        return json.loads(text)
    except ValueError:
        return text


def ref(read, what):
    """The number of the control whose outline line holds `what`."""
    text = said(read)
    for line in text.splitlines():
        found = re.search(r"\[(\d+)\]", line)
        if what in line and found:
            return int(found.group(1))
    raise SystemExit(f"FAIL: no {what} in:\n{text}")


class Agent:
    """The scripted agent of a session."""

    def __init__(self, h, session):
        self.h, self.session = h, session

    def results(self):
        found = []
        for message in self.h.api("GET", f"/api/session/{self.session}/message")["data"]:
            for part in message.get("content") or []:
                if part.get("type") == "tool" and part["state"]["status"] in ("completed", "error"):
                    found.append(part["state"])
        return found

    def start(self, code):
        self.before = len(self.results())
        words = f"tool execute {json.dumps({'code': code})} ;; say done"
        self.h.api("POST", f"/api/session/{self.session}/prompt", {"text": words})

    def over(self, timeout=40):
        self.h.until("the agent's call to end", lambda: len(self.results()) > self.before, timeout)
        self.h.settle(0.3)
        return json.dumps(self.results()[-1], ensure_ascii=False)

    def run(self, code, timeout=40):
        self.start(code)
        return self.over(timeout)

    def call(self, tool, **args):
        return self.run(f"return await tools.harlo_desktop.{tool}({json.dumps(args)})")

    def answer(self, choice):
        self.h.wait(choice, role=None, timeout=15)
        self.h.click(choice, role=None)
        self.h.click("Send answer")


def helpers(h):
    """The process IDs of the window's desktop helpers."""
    window = json.load(open(h.state_file)).get("harlo_pid")
    found = []
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            with open(f"/proc/{pid}/cmdline", "rb") as f:
                argv = f.read().split(b"\0")
            with open(f"/proc/{pid}/stat") as f:
                parent = int(f.read().rsplit(")", 1)[1].split()[1])
        except OSError:
            continue
        if argv[1:2] == [b"desktop-helper"] and parent == window:
            found.append(int(pid))
    return found


def desktop(h):
    """Starts the accessibility bus and the test app on the window's display
    and bus; returns their processes."""
    gui = json.load(open(h.state_file))
    env = {k: v for k, v in os.environ.items() if not k.startswith(("XDG_", "WAYLAND", "DBUS", "AT_SPI"))}
    home = os.path.join(gui["gui_root"], "probe-home")
    os.makedirs(home, exist_ok=True)
    env.update(HOME=home, DISPLAY=gui["display"], DBUS_SESSION_BUS_ADDRESS=gui["bus"],
               XDG_RUNTIME_DIR=gui["gui_root"], XDG_SESSION_TYPE="x11", GDK_BACKEND="x11",
               GDK_DEBUG="no-portals", GSETTINGS_BACKEND="memory", NO_AT_BRIDGE="0")
    if isinstance(h, WaylandHarlo):
        env.pop("DISPLAY")
        env.update(WAYLAND_DISPLAY=h.umbriel.socket, XDG_SESSION_TYPE="wayland", GDK_BACKEND="wayland")
    log = open(os.path.join(gui["gui_root"], "probe.log"), "w")
    started = [subprocess.Popen([sys.executable, "-I", f"{TOOLS}/a11y_bus.py"],
                                env=env | {"HARLO_A11Y_ENABLED": "0"},
                                stdout=subprocess.DEVNULL, stderr=log)]
    time.sleep(1)
    # Fedora and Arch keep it in different folders.
    registry = next(p for p in ("/usr/libexec/at-spi2-registryd", "/usr/lib/at-spi2-registryd")
                    if os.path.exists(p))
    started.append(subprocess.Popen([registry], env=env, stdout=log, stderr=log))
    time.sleep(0.5)
    started.append(subprocess.Popen([sys.executable, "-I", f"{TOOLS}/probe_app.py"], env=env,
                                    stdout=log, stderr=log))
    time.sleep(2)
    if isinstance(h, WaylandHarlo):
        h.measure()
    return started


def run(h, out):
    agent = Agent(h, open_project_session(h, "Calculator chores"))
    mustnt(agent.call("apps"), "Probe Target")
    ok("without the switch, agents have no desktop tools")

    settings(h, "Desktop control")
    h.wait("Agents use desktop apps", "Checkbox")
    h.click("Agents use desktop apps", role="Checkbox")
    h.settle(1)
    # The accessibility switch starts off: GTK apps show their controls
    # anyway, and the button turns it on for the rest.
    h.wait("On for GTK apps only", role=None, timeout=10)
    h.shot("settings")
    h.click("Turn on", role=None)
    h.wait("On for every app", role=None, timeout=10)
    h.settle(0.5)
    h.shot("settings-on")
    if h.find("Turn on", None):
        raise SystemExit("FAIL: Turn on still shows once the switch is on")
    ok("Settings says the accessibility switch is off, and turns it on")
    close_sheet(h)
    apps = agent.call("apps")
    must(apps, APP, "Probe Target")
    mustnt(apps.replace("harlo_desktop", ""), "harlo", "Harlo")
    ok("switched on, agents list the apps open, Harlo left out")

    agent.start(f"return await tools.harlo_desktop.read({{ app: '{APP}' }})")
    h.wait_says(f"Let the agent use {APP} on your desktop?", 15)
    h.settle(0.5)
    h.shot("question")
    agent.answer(REFUSE)
    must(agent.over(), "didn't allow")
    ok("an app is asked about in the chat, and a no keeps it out")

    agent.start(f"return await tools.harlo_desktop.read({{ app: '{APP}' }})")
    agent.answer(ALLOW)
    read = agent.over()
    must(read, "Probe Target", "Press me", "contents hidden")
    mustnt(read, "hunter2")
    ok("a yes reads the app, its password field without what's in it")

    name = ref(read, 'text_field "Name"')
    must(agent.call("act", app=APP, ref=name, action="set_text", text="hello"), "Typed: hello")
    press = ref(read, '"Press me"')
    must(agent.call("act", app=APP, ref=press, action="press"), "Clicked 1 times")
    ok("the agent fills in a field and presses a button")

    secret = None
    for line in said(read).splitlines():
        if "password" in line:
            secret = line
    if secret and re.search(r"\[\d+\]", secret):
        raise SystemExit(f"FAIL: the password field has a number: {secret}")
    nothing = agent.call("act", app=APP, ref=9999, action="press")
    must(nothing, "No control has that number")
    ok("a password field can't be acted on, nor a number read never gave")

    picture = agent.call("picture", app=APP)
    must(picture, "window as it shows", "pixels")
    h.settle(0.5)
    h.shot("picture")
    read = agent.call("read", app=APP)
    must(agent.call("click", app=APP, ref=ref(read, '"Press me"')), "Clicked 2 times")
    agent.call("click", app=APP, ref=ref(read, 'text_field "Name"'))
    must(agent.call("keys", app=APP, keys="ctrl+a b y e"), "Typed: bye")
    agent.call("keys", app=APP, keys="tab")
    must(agent.call("keys", app=APP, keys="x"), "password field")
    if isinstance(h, WaylandHarlo):
        must(agent.call("keys", app=APP, keys="super+q"), "the desktop's own")
    ok("the agent sees the window, clicks and types, never into the password")

    read = agent.call("read", app=APP)
    spot, card, tray = (ref(read, f'button "{name}"') for name in ("Spot", "Card", "Tray"))
    must(agent.call("click", app=APP, ref=spot, how="right"), "Mouse: right click")
    must(agent.call("click", app=APP, ref=spot, how="double"), "Mouse: double click")
    must(agent.call("click", app=APP, ref=card, how="drag", to=tray), "Mouse: card dropped")
    must(agent.call("click", app=APP, how="scroll_down"), "Mouse: scrolled to")
    must(agent.call("click", app=APP, ref=card, how="drag"), "to is missing")
    ok("the agent right-clicks, double-clicks, drags and scrolls")

    # What the helper costs: its memory after all that, and its processor
    # time while nobody asks it anything.
    pid = helpers(h)[0]
    def cpu():
        with open(f"/proc/{pid}/stat") as f:
            fields = f.read().rsplit(")", 1)[1].split()
        return int(fields[11]) + int(fields[12])
    with open(f"/proc/{pid}/status") as f:
        rss = next(int(line.split()[1]) for line in f if line.startswith("VmRSS:"))
    before = cpu()
    time.sleep(10)
    idle = (cpu() - before) / os.sysconf("SC_CLK_TCK")
    print(f"helper: {rss // 1024} MB resident, {idle:.2f} s of processor in 10 s idle")
    if rss > 150 * 1024 or idle > 0.2:
        raise SystemExit("FAIL: the helper costs too much")
    ok("the helper is small and quiet while idle")

    # A run that keeps reading, so its line shows above the message box.
    agent.start(f"for (let i = 0; i < 20000; i++) await tools.harlo_desktop.read({{ app: '{APP}' }}); "
                "return 'all read'")
    h.wait(f"The agent is using {APP}", role=None, timeout=20)
    h.settle(0.5)
    h.shot("using")
    if not helpers(h):
        raise SystemExit("FAIL: no desktop helper runs while the agent reads")
    line = h.find(f"The agent is using {APP}", role=None)[0]
    h.click("Stop", role=None, where=lambda e: abs(e.center[1] - line.center[1]) < 12)
    stopped = agent.over(60)
    must(stopped, "stopped you from using the desktop")
    h.wait_gone(f"The agent is using {APP}", role=None, timeout=10)
    h.until("the helper to end", lambda: not helpers(h), 10)
    ok("Stop ends what the agent does, and the helper")

    agent.start(f"return await tools.harlo_desktop.read({{ app: '{APP}' }})")
    h.wait_says(f"Let the agent use {APP} on your desktop?", 15)
    agent.answer(REFUSE)
    must(agent.over(), "didn't allow")
    ok("after Stop, the app is asked about again")

    settings(h, "Desktop control")
    h.click("Agents use desktop apps", role="Checkbox")
    h.settle(1)
    close_sheet(h)
    mustnt(agent.call("apps"), "Probe Target")
    ok("switched off, agents have no desktop")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", default=f"{REPO}/target/desktop/shots")
    parser.add_argument("--umbriel", action="store_true", help="on a headless Umbriel, not X")
    args = parser.parse_args()
    sandboxed(__file__)
    os.makedirs(args.out, exist_ok=True)
    h = window("desktop-agents", args.out, args.umbriel)
    started = []
    try:
        h.start()
        started = desktop(h)
        run(h, args.out)
    except BaseException:
        try:
            h.shot("last")
            print(h.gui("log", "60", check=False))
        except Exception:
            pass
        raise
    finally:
        for process in reversed(started):
            process.terminate()
        for process in started:
            try:
                process.wait(5)
            except subprocess.TimeoutExpired:
                process.kill()
        h.stop()


if __name__ == "__main__":
    main()
