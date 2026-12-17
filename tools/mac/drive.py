"""tools/gui-drive.py on macOS: the same commands, without a private display.

macOS has no Xvfb, so Harlo's window opens on the real screen. Nothing is
sent through the system, though: no real pointer moves, no real key is
pressed, and no permission (Screen Recording, Accessibility) is needed.
Harlo is built with Slint's two test channels and driven through them:

- Slint's MCP server (`slint/mcp`): screenshots, keys, the wheel, moving the
  pointer, the window's size and its elements.
- Slint's system-testing channel (`slint/system-testing`), through
  tools/mac/pointer.py: pressing and releasing the pointer at any point.

What differs from Linux:

- The window is visible, and may take the keyboard when it opens.
- Coordinates are logical pixels of the window, as on Linux; screenshots
  are the window's own contents, larger than that by the scale it draws at
  (the screen's own, or less when the asked size wouldn't fit the screen:
  on a 1512-point laptop screen a 1588x947 window draws at 1.5).
- `ctrl+…` is Slint's "control", which on a Mac is the ⌘ key: the same
  combinations drive the same shortcuts.
- The clipboard is the real one (macOS has one per login); `stop` puts back
  the text that was there before the first `clip-text`/`clip-image`.
- `resize` and a `--size` other than the window's own ask System Events,
  which needs Accessibility for the terminal; they say so when it's missing.
  A window can't grow past the screen.
- Notifications are written to a file (HARLO_NOTIFICATIONS_LOG), which
  `notifications` prints; none reaches the screen.
  HARLO_GUI_BUNDLE=1 runs Harlo from an app bundle instead, and its
  notifications are real ones.
- Sounds are off (HARLO_SOUNDS=off), a server Harlo starts is a plain
  process (HARLO_SERVICE_MANAGER=none), never a launchd job, and git reads
  no system settings (GIT_CONFIG_NOSYSTEM=1: they name the login keychain).
- Memory is capped by tools/mac/capped, a watchdog, not a kernel limit.
"""

import base64
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import time
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
CAPPED = os.path.join(HERE, "capped")
REPO = os.path.dirname(os.path.dirname(HERE))
LSREGISTER = ("/System/Library/Frameworks/CoreServices.framework/Frameworks/"
              "LaunchServices.framework/Support/lsregister")

# xdotool's names for keys, as Slint's key texts.
KEYS = {
    "Return": "\n", "KP_Enter": "\n", "Escape": "\x1b", "BackSpace": "\x08", "Tab": "\t",
    "ISO_Left_Tab": "\x19", "Delete": "\x7f", "space": " ",
    "Up": "", "Down": "", "Left": "", "Right": "",
    "Insert": "", "Home": "", "End": "",
    "Prior": "", "Page_Up": "", "Next": "", "Page_Down": "",
    "plus": "+", "minus": "-", "comma": ",", "period": ".", "slash": "/", "backslash": "\\",
    "grave": "`", "equal": "=", "semicolon": ";", "apostrophe": "'",
    "bracketleft": "[", "bracketright": "]",
    **{f"F{n}": chr(0xF703 + n) for n in range(1, 25)},
}
MODIFIERS = {"shift": "\x10", "ctrl": "\x11", "control": "\x11", "alt": "\x12",
             "super": "\x17", "meta": "\x17", "cmd": "\x17"}


def fail(message):
    print(f"gui-drive: {message}", file=sys.stderr)
    sys.exit(1)


# The cap for builds: the compiler and its parallel jobs together take more
# than a running window may.
BUILD_MEMORY = "14G"


def scoped(argv, memory):
    """Runs argv, a build, under the watchdog's cap."""
    del memory
    return [CAPPED, "--max", BUILD_MEMORY, *argv]


def spawn(argv, env, log, memory):
    """Starts argv on its own, watched by the cap; the pid is argv's own."""
    out = open(log, "ab")
    marker = ".app/Contents/MacOS/"
    if marker in argv[0]:
        pid = opened(argv, env, log)
    else:
        pid = subprocess.Popen(argv, env=env, stdout=out, stderr=subprocess.STDOUT,
                               stdin=subprocess.DEVNULL, start_new_session=True).pid
    subprocess.Popen([CAPPED, "--max", memory, "--watch", str(pid)],
                     stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                     start_new_session=True)
    return pid


def opened(argv, env, log):
    """Starts an app bundle's program as opening the app does, which is
    what macOS wants before it lets an app ask to show notifications.
    Returns the program's pid."""
    app = argv[0][:argv[0].index(".app/") + len(".app")]
    command = ["/usr/bin/open", "-n", "-a", app, "--stdout", log, "--stderr", log]
    for key, value in env.items():
        command += ["--env", f"{key}={value}"]
    subprocess.run(command + ["--args", *argv[1:]], check=True, timeout=30)
    deadline = time.time() + 15
    while time.time() < deadline:
        found = subprocess.run(["/usr/bin/pgrep", "-f", argv[0]],
                               capture_output=True, text=True).stdout.split()
        if found:
            return int(found[0])
        time.sleep(0.1)
    raise RuntimeError(f"{app} didn't start")


def running(pid):
    """Whether the process is there and not a zombie."""
    out = subprocess.run(["/bin/ps", "-o", "stat=", "-p", str(pid)],
                         capture_output=True, text=True).stdout.strip()
    return bool(out) and not out.startswith("Z")


def bundle(state):
    """Wraps the built Harlo in an app bundle (HARLO_GUI_BUNDLE=1) and runs
    that: macOS then shows its notifications for real, on the user's screen,
    after asking whether Harlo may."""
    stage = f"{state['gui_root']}/bundle-from"
    # macOS serves notifications only to an app it knows, and it leaves out
    # apps in temporary folders: this one sits with the build's output, and
    # macOS is told of it, until `stop`.
    out = f"{REPO}/target/mac-bundles/{os.path.basename(state['gui_root'])}"
    os.makedirs(stage)
    shutil.copy2(state["binary"], f"{stage}/harlo")
    shutil.copy2(f"{REPO}/target/debug/harlo-server", f"{stage}/harlo-server")
    # The browser's program, when it's there (browser-helper/README.md).
    browser = os.path.join(os.path.dirname(state["binary"]), "harlo-browser-helper")
    if os.path.exists(browser):
        shutil.copy2(browser, stage)
    # HARLO_GUI_INSTALLED=mac: marked as a release, so it looks for updates.
    release = ["--release"] if state.get("installed") == "mac" else []
    subprocess.run([f"{REPO}/packaging/macos/bundle.sh", "--from", stage, *release], check=True,
                   env=dict(os.environ, HARLO_BUNDLE_OUT=out),
                   stdout=subprocess.DEVNULL)
    app = f"{out}/Harlo.app"
    subprocess.run([LSREGISTER, "-f", app], check=True)
    state["binary"] = f"{app}/Contents/MacOS/harlo"
    state["bundled"] = app


def environment(env, state):
    """What a driven Harlo gets on macOS, beside the scratch folders."""
    for key in ("DBUS_SESSION_BUS_ADDRESS", "ALSA_CONFIG_PATH", "PULSE_SERVER",
                "PIPEWIRE_REMOTE", "DISPLAY"):
        env.pop(key, None)
    env.update(HARLO_SOUNDS="off", HARLO_SERVICE_MANAGER="none", GIT_CONFIG_NOSYSTEM="1")
    # Notifications go to a file, never to the user's screen: but for a
    # window run from an app bundle, which is how the real ones are tried.
    if state.get("gui_root") and not state.get("bundled"):
        env["HARLO_NOTIFICATIONS_LOG"] = f"{state['gui_root']}/notifications.log"
    if state.get("scale"):
        env["SLINT_SCALE_FACTOR"] = str(state["scale"])
    if state.get("pointer_app_port"):
        env["SLINT_TEST_SERVER"] = f"127.0.0.1:{state['pointer_app_port']}"
    return env


# ---- Slint's MCP server ----------------------------------------------------

def mcp(state, tool, arguments=None, timeout=30):
    """Calls one of the window's MCP tools; the JSON it answers, or for a
    screenshot the PNG's bytes."""
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                       "params": {"name": tool, "arguments": arguments or {}}}).encode()
    request = urllib.request.Request(
        f"http://127.0.0.1:{state['mcp_port']}/mcp", body,
        {"Content-Type": "application/json", "Accept": "application/json, text/event-stream"})
    with urllib.request.urlopen(request, timeout=timeout) as response:
        answer = json.load(response)
    if answer.get("error"):
        raise RuntimeError(answer["error"].get("message", "the window refused"))
    result = answer.get("result") or {}
    content = (result.get("content") or [{}])[0]
    if result.get("isError"):
        raise RuntimeError(content.get("text", "the window refused"))
    if content.get("type") == "image":
        return base64.b64decode(content["data"])
    return result.get("structuredContent") or json.loads(content.get("text") or "{}")


def window(state):
    return mcp(state, "list_windows")["windowHandles"][0]


def wait_window(state, fail_with):
    """Waits until the window answers on its MCP server and has taken its
    place on the pointer channel."""
    for _ in range(300):
        try:
            if mcp(state, "list_windows", timeout=2).get("windowHandles"):
                break
        except (OSError, RuntimeError, ValueError, KeyError):
            pass
        if not running(state["harlo_pid"]):
            fail_with()
        time.sleep(0.1)
    else:
        fail_with()
    state["window"] = "mcp"
    for _ in range(100):
        if "error" not in pointer(state, "move", 0, 0, check=False):
            return
        time.sleep(0.1)
    fail("the window didn't join the pointer channel; see harlo.log")


def pointer(state, event, x, y, button=0, check=True):
    """Sends one pointer event through tools/mac/pointer.py."""
    try:
        with socket.create_connection(("127.0.0.1", state["pointer_port"]), timeout=10) as s:
            s.sendall((json.dumps({"event": event, "x": float(x), "y": float(y),
                                   "button": button}) + "\n").encode())
            answer = json.loads(s.makefile().readline() or '{"error": "no answer"}')
    except OSError as e:
        answer = {"error": str(e)}
    if check and "error" in answer:
        fail(f"pointer {event}: {answer['error']}")
    return answer


def keys(state, text, kind="PressAndRelease"):
    mcp(state, "dispatch_key_event",
        {"windowHandle": window(state), "text": text, "eventType": kind})


# ---- what `start` does differently ------------------------------------------

def open_display(state, gui, width, height):
    """No display or bus to start: the pointer channel instead."""
    state["scale"] = scale_for(width, height)
    state["display"] = "the real screen"
    state["bus"] = ""
    state["pointer_app_port"] = gui.free_port()
    state["pointer_port"] = gui.free_port()
    state["pointer_pid"] = gui.spawn(
        [sys.executable, "-I", os.path.join(HERE, "pointer.py"),
         str(state["pointer_app_port"]), str(state["pointer_port"])],
        dict(os.environ), f"{state['gui_root']}/pointer.log")
    for _ in range(50):
        try:
            socket.create_connection(("127.0.0.1", state["pointer_port"]), timeout=1).close()
            return
        except OSError:
            time.sleep(0.1)
    fail("tools/mac/pointer.py didn't start")


def content_size(state):
    """The size of the window's contents, in logical pixels."""
    size = mcp(state, "get_window_properties", {"windowHandle": window(state)})
    scale = size.get("scaleFactor") or 1
    return (round(size["size"]["width"] / scale), round(size["size"]["height"] / scale))


def place_window(state, width, height):
    """The window opens at its own size; another one is asked for."""
    if content_size(state) != (int(width), int(height)):
        resize(state, width, height)


def system_events(script, tries=20):
    """Runs a line of AppleScript for System Events; what it answered. A
    process that just started isn't known there for a moment: tried again."""
    for attempt in range(tries):
        done = subprocess.run(["/usr/bin/osascript", "-e",
                               f'tell application "System Events" to {script}'],
                              capture_output=True, text=True)
        if done.returncode == 0:
            return done.stdout.strip()
        if "-1719" not in done.stderr and "-1728" not in done.stderr or attempt == tries - 1:
            fail("couldn't resize the window: System Events refused "
                 f"({done.stderr.strip()}). Allow this terminal under System Settings → "
                 "Privacy & Security → Accessibility, or keep the window's own size")
        time.sleep(0.25)


def resize(state, width, height):
    """Gives the window's contents this size, as far as the screen has room."""
    width, height = int(width), int(height)
    target = f'window 1 of (first process whose unix id is {state["harlo_pid"]})'
    # System Events sizes the whole window, title bar included, in the
    # screen's points; the contents are in the window's own logical pixels.
    # What the window is now tells how the two relate.
    points = [float(n) for n in system_events(f"get size of {target}").split(",")]
    now = content_size(state)
    ratio = points[0] / now[0]
    bar = points[1] - ratio * now[1]
    system_events(f"set size of {target} to "
                  f"{{{round(ratio * width)}, {round(ratio * height + bar)}}}")
    time.sleep(0.4)
    now = content_size(state)
    if abs(now[0] - width) > 1 or abs(now[1] - height) > 1:
        print(f"gui-drive: the window is {now[0]}x{now[1]}, not {width}x{height}: "
              "the screen has no room for more", file=sys.stderr)


def scale_for(width, height):
    """The scale the window draws at so that width x height of its logical
    pixels fit this screen: the screen's own when there is room, less on a
    small one. HARLO_GUI_SCALE sets it."""
    if os.environ.get("HARLO_GUI_SCALE"):
        return float(os.environ["HARLO_GUI_SCALE"])
    script = ('ObjC.import("AppKit"); var s = $.NSScreen.mainScreen; var f = s.visibleFrame; '
              'JSON.stringify([f.size.width, f.size.height, s.backingScaleFactor])')
    done = subprocess.run(["/usr/bin/osascript", "-l", "JavaScript", "-e", script],
                          capture_output=True, text=True)
    try:
        wide, tall, backing = json.loads(done.stdout)
    except ValueError:
        return None
    # (Room for the title bar and a margin.)
    fits = min(wide * backing / int(width), (tall - 60) * backing / int(height))
    return max(0.5, int(min(backing, fits) * 20) / 20)


# ---- commands ---------------------------------------------------------------

def commands(gui):
    """The commands that differ on macOS, for gui-drive's table."""

    def cmd_shot(args):
        state = gui.load()
        state["shots"] += 1
        name = args[0] if args else f"{state['shots']:03}"
        path = f"{state['gui_root']}/shots/{name}.png"
        time.sleep(0.25)  # let the last input settle into a frame
        with open(path, "wb") as f:
            f.write(mcp(state, "take_screenshot", {"windowHandle": window(state)}))
        gui.save(state)
        print(path)

    def cmd_click(args):
        state = gui.load()
        button = 1 if "--right" in args else 2 if "--middle" in args else 0
        x, y = [a for a in args if not a.startswith("--")][:2]
        pointer(state, "move", x, y)
        time.sleep(0.05)
        for _ in range(2 if "--double" in args else 1):
            pointer(state, "press", x, y, button)
            pointer(state, "release", x, y, button)
        state["pointer_at"] = [float(x), float(y)]
        gui.save(state)

    def cmd_move(args):
        state = gui.load()
        pointer(state, "move", args[0], args[1])
        state["pointer_at"] = [float(args[0]), float(args[1])]
        gui.save(state)

    def glide(state, x, y):
        """Moves to x y in small steps, as a hand would."""
        x0, y0 = state.get("pointer_at") or [x, y]
        for i in range(1, 9):
            pointer(state, "move", x0 + (x - x0) * i / 8, y0 + (y - y0) * i / 8)
            time.sleep(0.03)
        state["pointer_at"] = [x, y]

    def cmd_drag(args):
        state = gui.load()
        x1, y1, x2, y2 = (float(a) for a in args)
        pointer(state, "move", x1, y1)
        pointer(state, "press", x1, y1)
        state["pointer_at"] = [x1, y1]
        glide(state, x2, y2)
        pointer(state, "release", x2, y2)
        gui.save(state)

    def cmd_down(args):
        state = gui.load()
        x, y = float(args[0]), float(args[1])
        pointer(state, "move", x, y)
        pointer(state, "press", x, y)
        state["pointer_at"] = [x, y]
        gui.save(state)

    def cmd_up(args):
        state = gui.load()
        x, y = float(args[0]), float(args[1])
        glide(state, x, y)
        if "--keep" not in args:
            pointer(state, "release", x, y)
        gui.save(state)

    def cmd_scroll(args):
        state = gui.load()
        x, y, way = args[:3]
        n = int(args[3]) if len(args) > 3 else 3
        pointer(state, "move", x, y)
        for _ in range(n):
            # One notch of a wheel, as the X display sends it.
            mcp(state, "dispatch_pointer_scroll", {
                "windowHandle": window(state), "position": {"x": float(x), "y": float(y)},
                "deltaX": 0, "deltaY": 60 if way == "up" else -60})
            time.sleep(0.03)

    def cmd_type(args):
        state = gui.load()
        for character in " ".join(args):
            keys(state, "\n" if character == "\n" else character)
            time.sleep(0.015)

    def cmd_key(args):
        state = gui.load()
        for combo in args:
            *held, name = combo.split("+")
            unknown = [m for m in held if m.lower() not in MODIFIERS]
            text = KEYS.get(name, name if len(name) == 1 else None)
            if unknown or text is None:
                fail(f"key: don't know {combo!r}")
            if "shift" in [m.lower() for m in held] and name == "Tab":
                text = KEYS["ISO_Left_Tab"]
            for modifier in held:
                keys(state, MODIFIERS[modifier.lower()], "Press")
            keys(state, text)
            for modifier in reversed(held):
                keys(state, MODIFIERS[modifier.lower()], "Release")
            time.sleep(0.04)

    def keep_clipboard(state):
        """Remembers the real clipboard's text once, for `stop` to put back."""
        if "clipboard_before" not in state:
            state["clipboard_before"] = subprocess.run(
                ["/usr/bin/pbpaste"], capture_output=True).stdout.decode(errors="replace")
            gui.save(state)

    def cmd_clip_text(args):
        state = gui.load()
        keep_clipboard(state)
        subprocess.run(["/usr/bin/pbcopy"], input=" ".join(args).encode(), check=True)

    def cmd_clip_image(args):
        state = gui.load()
        keep_clipboard(state)
        script = f'set the clipboard to (read (POSIX file {json.dumps(os.path.abspath(args[0]))}) as «class PNGf»)'
        subprocess.run(["/usr/bin/osascript", "-e", script], check=True, capture_output=True)

    def cmd_clip_read(_args):
        gui.load()
        print(subprocess.run(["/usr/bin/pbpaste"], capture_output=True, timeout=10)
              .stdout.decode(errors="replace"), end="")

    def cmd_resize(args):
        resize(gui.load(), args[0], args[1])

    def cmd_notifications(_args):
        state = gui.load()
        try:
            with open(f"{state['gui_root']}/notifications.log", errors="replace") as f:
                print(f.read() or "none", end="")
        except FileNotFoundError:
            print("none")

    def cmd_kill(_args):
        state = gui.load()
        pid = state.get("harlo_pid")
        if pid:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            for _ in range(100):
                if not running(pid):
                    break
                time.sleep(0.05)
            else:
                sys.exit(f"Harlo ({pid}) is still running")
        state["harlo_pid"] = None
        gui.save(state)
        print(f"killed {pid}")

    return {
        "shot": cmd_shot, "click": cmd_click, "move": cmd_move, "drag": cmd_drag,
        "down": cmd_down, "up": cmd_up, "scroll": cmd_scroll, "type": cmd_type, "key": cmd_key,
        "clip-text": cmd_clip_text, "clip-image": cmd_clip_image, "clip-read": cmd_clip_read,
        "resize": cmd_resize, "notifications": cmd_notifications, "kill": cmd_kill,
    }


def stopped(state):
    """What `stop` also does on macOS: the clipboard's earlier text is back,
    and macOS forgets a scratch app bundle."""
    if state.get("bundled"):
        subprocess.run([LSREGISTER, "-u", state["bundled"]], check=False,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        shutil.rmtree(os.path.dirname(state["bundled"]), ignore_errors=True)
    if "clipboard_before" in state:
        subprocess.run(["/usr/bin/pbcopy"], input=state["clipboard_before"].encode(), check=False)
