#!/usr/bin/env python3
"""Compares Harlo's native transcript with the Parley one, on the graphics card.

    tools/parley-lab/compare.py [--rounds 2] [--size 1400x900]
    tools/parley-lab/summary.py target/parley-compare/runs.json

Build the two programs first, one after the other:

    cargo build --locked --release -p harlo --features slint/mcp --target-dir target/mcp
    cargo build --locked --release -p harlo-server

One release binary runs both ways, `HARLO_PARLEY=0` and `HARLO_PARLEY=1`,
against one private server holding one scripted session. The order turns
around every round. Each window is a Wayland one in a headless mutter of its
own, which composites with the graphics card and refreshes at --refresh Hz, so
nothing shows on the desktop, and the wheel and the pointer are the
compositor's own events. Frame times are when the compositor says each was
shown (wp_presentation), and `wheel_to_frame` is from a wheel notch reaching
the window until it hands over its next frame. Both come from libwayland's own
log (WAYLAND_DEBUG), which costs both modes the same.

Every window, cold: opens the session, then scrolls six alternating legs of 56
wheel notches 30 ms apart, each followed by 400 ms. It then repeats those legs
warm, rests, follows a streaming answer, opens a short session, and comes back.
The run fails when the transcript didn't move, or a round trip doesn't end on
the picture it began with.

Everything else (scratch HOME, the private bus, the scripted model) is
tools/gui-drive.py's and tools/sandbox.sh's.
"""

import argparse
import base64
import json
import os
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.join(REPO, "tools", "verify"))
import driver  # noqa: E402

LEGS, NOTCHES, GAP, TAIL = 6, 56, 0.030, 0.400
# The first session's row in the sidebar, and the next one's under it.
ROW, STEP = 265, 38
# Where the button that folds the sidebar is while it's open, and folded.
TOGGLE = (299, 27)
TICK = os.sysconf("SC_CLK_TCK")

SECTION = """## {n}. Reading a file once

The loader keeps **one copy** of the text and hands out *slices* of it, so \
`Source::open` runs once for a file however many readers ask. ~~Every reader \
had its own copy.~~ 日本語の文章も、Ελληνικά και עברית too, wrap with the rest.
{link}
- The first read fills the cache
  - a second one, nested, finds it there
- A write drops what was kept

```python
def load_{n}(path: str, limit: int = {n}) -> list[str]:
    # Only the part that fits.
    with open(path, encoding="utf-8") as source:
        return [line.rstrip() for line in source][:limit]
```

| Reader | Before | After |
| --- | ---: | ---: |
| Outline of a long file | {a} ms | {b} ms |
| Search with many matches | {b}0 ms | {a} ms |

> Measured on one machine, {n} runs, the slowest left out.

"""


def answer(turn, sections):
    parts = []
    for i in range(sections):
        n = turn * sections + i + 1
        link = "\nSee [the notes](https://example.invalid/notes) for the rest.\n" if i % 2 else ""
        parts.append(SECTION.format(n=n, a=n * 7 + 3, b=n * 3 + 1, link=link))
    return "".join(parts)


def call(sandbox, method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(sandbox["URL"] + path, data, method=method)
    token = base64.b64encode(f"harlo:{sandbox['PASSWORD']}".encode()).decode()
    request.add_header("Authorization", "Basic " + token)
    if data is not None:
        request.add_header("Content-Type", "application/json")
    with urllib.request.urlopen(request, timeout=60) as reply:
        text = reply.read()
    return json.loads(text) if text else None


def prompt(sandbox, session, text):
    call(sandbox, "POST", f"/api/session/{session}/prompt", {"text": text})


def settled(sandbox, session, answers, timeout=60):
    """Waits until `session` holds `answers` finished answers."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        messages = call(sandbox, "GET", f"/api/session/{session}/message?limit=200")["data"]
        done = [m for m in messages if m.get("type") == "assistant" and (m.get("time") or {}).get("completed")]
        if len(done) >= answers:
            return
        time.sleep(0.2)
    raise SystemExit(f"session {session} didn't reach {answers} answers")


class Compositor:
    """A headless mutter on the graphics card, on a bus of its own, and the
    pointer and wheel it lends to whoever asks on that bus."""

    def __init__(self, size, refresh):
        self.size = size
        self.root = tempfile.mkdtemp(prefix="harlo-compare.")
        self.name = f"harlo-compare-{os.getpid()}"
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(("XDG_", "CLAUDE")) and k not in ("WAYLAND_DISPLAY", "DISPLAY")}
        for var, sub in (("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                         ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache")):
            env[var] = os.path.join(self.root, sub)
            os.makedirs(env[var])
        env["XDG_RUNTIME_DIR"] = os.environ["XDG_RUNTIME_DIR"]
        env["GSETTINGS_BACKEND"] = "memory"
        socket = os.path.join(self.root, "bus")
        config = os.path.join(self.root, "bus.conf")
        with open(config, "w") as f:
            f.write(BUS.format(socket=socket))
        self.children = [subprocess.Popen(
            ["dbus-daemon", f"--config-file={config}", "--nofork", "--nopidfile"], env=env)]
        while not os.path.exists(socket):
            time.sleep(0.05)
        self.address = env["DBUS_SESSION_BUS_ADDRESS"] = f"unix:path={socket}"
        display = os.path.join(self.root, "display")
        self.log = open(os.path.join(self.root, "mutter.log"), "wb")
        self.children.append(subprocess.Popen(
            ["mutter", "--headless", "--wayland", "--virtual-monitor", f"{size[0]}x{size[1]}@{refresh}",
             "--wayland-display", self.name, "--",
             "sh", "-c", f"echo $DISPLAY > {display}.new; mv {display}.new {display}; exec sleep infinity"],
            env=env, stdout=self.log, stderr=subprocess.STDOUT, start_new_session=True))
        deadline = time.time() + 20
        while not os.path.exists(display):
            if time.time() > deadline or self.children[-1].poll() is not None:
                raise SystemExit(f"mutter didn't start; see {self.root}/mutter.log")
            time.sleep(0.1)
        with open(display) as f:
            self.display = f.read().strip()
        import dbus
        self.dbus = dbus
        self.bus = dbus.bus.BusConnection(self.address)
        owner = "org.gnome.Mutter.RemoteDesktop"
        path = dbus.Interface(self.bus.get_object(owner, "/org/gnome/Mutter/RemoteDesktop"), owner).CreateSession()
        self.input = dbus.Interface(self.bus.get_object(owner, path), owner + ".Session")
        self.input.Start()

    def move(self, x, y):
        """Puts the pointer at x, y: into the corner, then from there."""
        d = self.dbus.Double
        # (The first move makes the pointer; a far larger one than the
        # screen isn't taken.)
        for dx, dy in ((1, 1), (-self.size[0], -self.size[1]), (x, y)):
            self.input.NotifyPointerMotionRelative(d(dx), d(dy))
            time.sleep(0.1)

    def nudge(self, dx, dy):
        self.input.NotifyPointerMotionRelative(self.dbus.Double(dx), self.dbus.Double(dy))

    def button(self, down):
        self.input.NotifyPointerButton(self.dbus.Int32(0x110), self.dbus.Boolean(down))

    def escape(self):
        for down in (True, False):
            self.input.NotifyKeyboardKeysym(self.dbus.UInt32(0xFF1B), self.dbus.Boolean(down))
            time.sleep(0.05)

    def wheel(self, steps):
        self.input.NotifyPointerAxisDiscrete(self.dbus.UInt32(0), self.dbus.Int32(steps))

    def stop(self):
        for child in reversed(self.children):
            if child.poll() is None:
                try:
                    if child is self.children[-1]:
                        os.killpg(child.pid, signal.SIGTERM)
                    else:
                        child.terminate()
                    child.wait(5)
                except (ProcessLookupError, subprocess.TimeoutExpired):
                    child.kill()
        shutil.rmtree(self.root, ignore_errors=True)


BUS = """<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path={socket}</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/>
<allow own="*"/></policy></busconfig>
"""


def cpu(pid):
    """Seconds of processor time the program has used."""
    with open(f"/proc/{pid}/stat") as f:
        fields = f.read().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / TICK


def memory(pid):
    """The program's proportional memory and the private part, in MiB."""
    with open(f"/proc/{pid}/smaps_rollup") as f:
        rows = dict(line.split(":", 1) for line in f if ":" in line and "-" not in line.split()[0])
    return {key: int(rows[key].split()[0]) / 1024 for key in ("Pss", "Pss_Anon")}


def graphics(pid):
    """The program's graphics memory in MiB, as NVIDIA's driver tells it."""
    try:
        out = subprocess.run(["nvidia-smi", "pmon", "-s", "m", "-c", "1"],
                             capture_output=True, text=True, timeout=20).stdout
    except (OSError, subprocess.TimeoutExpired):
        return None
    for line in out.splitlines():
        words = line.split()
        if len(words) > 3 and words[1] == str(pid) and words[3].isdigit():
            return int(words[3])
    return None


class Sampler(threading.Thread):
    """Memory four times a second, while something else goes on."""

    def __init__(self, pid):
        super().__init__(daemon=True)
        self.pid, self.seen, self.over = pid, [], threading.Event()

    def run(self):
        while not self.over.wait(0.25):
            self.seen.append(memory(self.pid)["Pss"])

    def __enter__(self):
        self.start()
        return self

    def __exit__(self, *_):
        self.over.set()
        self.join()


STAMP = re.compile(rb"^\[(\d+):(\d+):([\d.]+)\]\s+(?:\{[^}]*\}\s*)?(.*)$")


class Log:
    """What the window printed: libwayland's calls, stamped in milliseconds."""

    def __init__(self, path):
        self.path = path

    def mark(self):
        return os.path.getsize(self.path)

    def since(self, start, end=None):
        with open(self.path, "rb") as f:
            f.seek(start)
            text = f.read(None if end is None else end - start)
        for line in text.splitlines():
            found = STAMP.match(line)
            if found:
                yield (int(found[1]) * 3600 + int(found[2]) * 60 + float(found[3])) * 1000, found[4]
            elif line.startswith(b"trace"):
                yield None, line

    def frames(self, start, end=None):
        """When each of the window's frames was shown, by the compositor's
        word (wp_presentation), and when it was handed over."""
        shown, handed, fresh = [], [], set()
        for at, what in self.since(start, end):
            if at is None:
                continue
            found = re.match(rb"wp_presentation_feedback#\d+\.presented\((\d+), (\d+), (\d+)", what)
            if found:
                high, low, nanos = map(int, found.groups())
                shown.append(((high << 32) + low) * 1000 + nanos / 1e6)
                continue
            surface = re.search(rb"wl_surface#(\d+)\.(attach|commit)", what)
            if surface and surface[2] == b"attach":
                fresh.add(surface[1])
            elif surface and surface[1] in fresh:
                fresh.discard(surface[1])
                handed.append(at)
        return shown, handed

    def pointer(self, kind, start, end=None):
        """When the pointer's events came. (The toolkit listens twice.)"""
        by = {}
        for at, what in self.since(start, end):
            found = at is not None and re.match(rb"wl_pointer#(\d+)\." + kind + rb"\(", what)
            if found:
                by.setdefault(found[1], []).append(at)
        return max(by.values(), key=len, default=[])


def stills(handed, inputs, shown):
    """How long each frame stayed up while input kept coming: a frame whose
    successor answers no input within 100 ms was the last before a rest. The
    two clocks differ, so frames are matched by their order."""
    out, at = [], 0
    count = min(len(handed), len(shown))
    for n in range(count - 1):
        while at < len(inputs) and inputs[at] < handed[n] - 100:
            at += 1
        if at < len(inputs) and inputs[at] <= handed[n] + 15:
            out.append(shown[n + 1] - shown[n])
    return out


def answers(inputs, handed):
    """From each input to the next frame, where one came before the next
    input but one; an input that changed nothing has no frame."""
    out, at = [], 0
    for n, when in enumerate(inputs):
        while at < len(handed) and handed[at] < when:
            at += 1
        limit = inputs[n + 2] if n + 2 < len(inputs) else when + 50
        if at < len(handed) and handed[at] <= limit:
            out.append(handed[at] - when)
    return out


def spread(values):
    if not values:
        return {}
    ordered = sorted(values)
    pick = lambda q: ordered[min(len(ordered) - 1, int(q * len(ordered)))]  # noqa: E731
    return {"n": len(ordered), "mean": statistics.fmean(ordered), "p50": pick(0.5),
            "p95": pick(0.95), "p99": pick(0.99), "max": ordered[-1]}


class Window(driver.Harlo):
    def __init__(self, mode, size, sandbox, compositor, binary, out):
        super().__init__(f"compare-{mode}", out, size=size, env={
            "HARLO_GUI_ATTACH": json.dumps({"dir": sandbox["DIR"], "url": sandbox["URL"],
                                            "password": sandbox["PASSWORD"], "project": sandbox["PROJECT"]}),
            "HARLO_GUI_WAYLAND": compositor.name, "HARLO_GUI_DISPLAY": compositor.display,
            "HARLO_GUI_BINARY": binary, "WAYLAND_DEBUG": "client", "HARLO_TRACE": "1",
            "SLINT_DEBUG_PERFORMANCE": "refresh_lazy,console",
            "HARLO_PARLEY": "1" if mode == "parley" else "0"})
        self.mode, self.compositor, self.sandbox = mode, compositor, sandbox

    def start(self):
        # (Not the driver's own start: finding elements by name needs a build
        # with Slint's debug info, which isn't the program people run.)
        self.gui("start", "--mcp", "--size", f"{self.size[0]}x{self.size[1]}")
        for line in self.gui("env").splitlines():
            key, _, value = line.partition("=")
            self.info[key] = value
        self.mcp = f"http://127.0.0.1:{self.info['mcp_port']}/mcp"
        self.window = self.call("list_windows")["windowHandles"][0]
        with open(self.state_file) as f:
            self.pid = json.load(f)["harlo_pid"]
        self.wire = Log(os.path.join(self.info["gui_root"], "harlo.log"))
        time.sleep(3)
        # The window fills the screen; its title bar, which the app doesn't
        # draw into, takes what its picture leaves.
        shown = subprocess.run(["magick", "identify", "-format", "%w %h", self.shot(f"{self.mode}-home")],
                               capture_output=True, text=True, check=True).stdout.split()
        if int(shown[0]) != self.size[0]:
            raise driver.Failed(f"the window is {shown[0]} wide, not {self.size[0]}")
        self.top = self.size[1] - int(shown[1])
        self.size = (int(shown[0]), int(shown[1]))
        return self

    def picture(self, name):
        """The transcript's pixels, as one hash, and the screenshot's path."""
        path = self.shot(f"{self.mode}-{name}")
        crop = f"{self.size[0] - 400}x{self.size[1] - 420}+320+190"
        out = subprocess.run(["magick", path, "-crop", crop, "+repage", "-depth", "8", "rgb:-"],
                             capture_output=True, check=True).stdout
        return hash(out), path

    def legs(self):
        """The wheel's six legs, and what they cost."""
        start, used, began = self.wire.mark(), cpu(self.pid), time.time()
        with Sampler(self.pid) as memories:
            for leg in range(LEGS):
                for _ in range(NOTCHES):
                    tick = time.time()
                    self.compositor.wheel(-1 if leg % 2 == 0 else 1)
                    time.sleep(max(0, GAP - (time.time() - tick)))
                time.sleep(TAIL)
        used, took = cpu(self.pid) - used, time.time() - began
        (shown, frames), wheels = self.wire.frames(start), self.wire.pointer(b"axis", start)
        moving = stills(frames, wheels, shown)
        waits, at = [], 0
        for wheel in wheels:
            while at < len(frames) and frames[at] < wheel:
                at += 1
            if at < len(frames):
                waits.append(frames[at] - wheel)
        return {"cpu_percent": 100 * used / took, "cpu_ms_notch": 1000 * used / (LEGS * NOTCHES),
                "cpu_ms_frame": 1000 * used / max(1, len(shown)), "wheels": len(wheels),
                "frames": spread(moving), "stalls_over_33ms": sum(g > 33.4 for g in moving),
                "wheel_to_frame": spread(waits),
                "pss_mean": statistics.fmean(memories.seen), "pss_peak": max(memories.seen),
                "pss_samples": len(memories.seen)}

    def measure(self, sessions, sandbox):
        out = {"mode": self.mode, "renderer": self.said("Slint: Build config")}
        out["pss_start"] = memory(self.pid)["Pss"]
        # Opening: from the click to the last frame of the burst it starts.
        middle = self.middle = (self.size[0] * 0.6, self.top + self.size[1] * 0.45)
        out["open_cold"] = self.open("Long transcript")
        self.compositor.move(*middle)
        time.sleep(1)
        before, _ = self.picture("end")
        out["scroll_cold"] = self.legs()
        after, _ = self.picture("back")
        if before != after:
            raise driver.Failed(f"{self.mode}: the round trip didn't end where it began")
        for _ in range(NOTCHES):
            self.compositor.wheel(-1)
            time.sleep(GAP)
        time.sleep(TAIL)
        moved, _ = self.picture("middle")
        if moved == before:
            raise driver.Failed(f"{self.mode}: the transcript didn't move")
        for _ in range(NOTCHES):
            self.compositor.wheel(1)
            time.sleep(GAP)
        time.sleep(TAIL)
        out["scroll_warm"] = self.legs()
        out["drag"] = self.drag()
        self.compositor.escape()
        out["reflow"] = self.reflow()
        out["gpu_mib"] = graphics(self.pid)
        time.sleep(1)
        start, used = self.wire.mark(), cpu(self.pid)
        time.sleep(5)
        out["idle"] = {"cpu_percent": 100 * (cpu(self.pid) - used) / 5, "frames": len(self.wire.frames(start)[0])}
        out["pss_after_scroll"] = memory(self.pid)["Pss"]
        out["open_other"] = self.open("Short transcript")
        time.sleep(2)
        out["pss_other_session"] = memory(self.pid)["Pss"]
        # A streaming answer, followed at the end, in a session of its own.
        self.open(f"Streaming {self.mode}")
        self.compositor.move(*middle)
        time.sleep(1)
        start, used, began = self.wire.mark(), cpu(self.pid), time.time()
        prompt(sandbox, sessions[self.mode], "Stream it")
        settled(sandbox, sessions[self.mode], self.streamed(sandbox, sessions) + 1)
        time.sleep(0.5)
        took, used = time.time() - began, cpu(self.pid) - used
        frames, _ = self.wire.frames(start)
        gaps = [b - a for a, b in zip(frames, frames[1:])]
        out["stream"] = {"cpu_percent": 100 * used / took, "seconds": took, "cpu_ms_frame": 1000 * used / max(1, len(frames)),
                         "frames": spread(gaps), "stalls_over_33ms": sum(g > 33.4 for g in gaps)}
        self.picture("streamed")
        out["open_again"] = self.open("Long transcript")
        time.sleep(2)
        out["pss_end"] = memory(self.pid)["Pss"]
        return out

    def streamed(self, sandbox, sessions):
        return self.mode_answers

    def said(self, words):
        with open(self.wire.path, errors="replace") as f:
            return next((line.strip() for line in f if words in line), None)

    def row(self, title):
        """Where the sidebar lists a session: the latest changed first."""
        listed = call(self.sandbox, "GET", "/api/session?limit=50")["data"]
        listed.sort(key=lambda s: -s["time"]["updated"])
        place = next(n for n, s in enumerate(listed) if s["title"] == title)
        return 140, self.top + ROW + place * STEP

    def open(self, title):
        """Opens a session from the sidebar; how long until its frames end,
        and the longest the window stood still meanwhile."""
        x, y = self.row(title)
        self.compositor.move(x, y)
        time.sleep(0.5)
        start, used = self.wire.mark(), cpu(self.pid)
        self.compositor.button(True)
        time.sleep(0.03)
        self.compositor.button(False)
        time.sleep(2.0)
        pressed = next(iter(self.wire.pointer(b"button", start)), None)
        frames = [at for at in self.wire.frames(start)[1] if pressed is not None and at >= pressed]
        if not frames:
            raise driver.Failed(f"{self.mode}: {title!r} didn't open")
        # The burst ends at the first rest; after it only the cursor blinks.
        burst = [frames[0]]
        for at in frames[1:]:
            if at - burst[-1] > 200:
                break
            burst.append(at)
        gaps = [b - a for a, b in zip([pressed, *burst], burst)]
        return {"settled_ms": burst[-1] - pressed, "longest_gap_ms": max(gaps), "frames": len(burst),
                "cpu_ms": 1000 * (cpu(self.pid) - used)}

    def drag(self):
        """Selects down over the transcript and back, the button held, a
        pointer move every 8 ms, sweeping sideways so that nearly every move
        reaches another character. (Native text doesn't select across blocks:
        its figures are what moving over it costs.)"""
        x, top, bottom = self.size[0] * 0.35, self.top + 200, self.top + self.size[1] - 190
        self.compositor.move(x, top)
        time.sleep(0.5)
        start, used, began = self.wire.mark(), cpu(self.pid), time.time()
        self.compositor.button(True)
        steps = 120
        for leg in range(4):
            for step in range(steps):
                tick = time.time()
                sign = 1 if leg % 2 == 0 else -1
                self.compositor.nudge(12 if step // 20 % 2 == 0 else -12, sign * (bottom - top) / steps)
                time.sleep(max(0, 0.008 - (time.time() - tick)))
            if leg == 2:
                self.picture("selected")
        self.compositor.button(False)
        took, used = time.time() - began, cpu(self.pid) - used
        (shown, handed), moves = self.wire.frames(start), self.wire.pointer(b"motion", start)
        self.compositor.move(*self.middle)
        return {"cpu_percent": 100 * used / took, "cpu_ms_move": 1000 * used / (4 * steps),
                "count": len(shown), "move_to_frame": spread(answers(moves, handed))}

    def reflow(self):
        """Folds the sidebar away and back, twice, which changes the
        transcript's width."""
        begin, used, gaps = self.wire.mark(), cpu(self.pid), []
        for x in TOGGLE * 2:
            self.compositor.move(x, self.top + 22)
            time.sleep(0.6)
            here = self.wire.mark()
            self.compositor.button(True)
            time.sleep(0.03)
            self.compositor.button(False)
            time.sleep(0.3)
            self.picture("folding")
            time.sleep(0.7)
            handed = self.wire.frames(here)[1]
            gaps += [b - a for a, b in zip(handed, handed[1:]) if b - handed[0] < 450]
        used = cpu(self.pid) - used
        self.compositor.move(*self.middle)
        return {"cpu_ms": 1000 * used, "frames": spread(gaps), "shown": len(self.wire.frames(begin)[0])}


def build(sandbox, turns, sections):
    """The sessions every window opens, made once."""
    folder = {"location": {"directory": sandbox["PROJECT"]}}
    scripts, total = {}, 0
    for turn in range(turns):
        text = answer(turn, sections)
        total += len(text.encode())
        scripts[f"Explain part {turn + 1}"] = [[["say", text]]]
    scripts["Say little"] = [[["say", "Nothing to add."]]]
    scripts["Stream it"] = [[["pace", "12"], ["say", answer(0, sections * 2)]]]
    with open(os.path.join(sandbox["DIR"], "scripts.json"), "w") as f:
        json.dump(scripts, f)
    made = {}
    for key, title, prompts in (("long", "Long transcript", [f"Explain part {t + 1}" for t in range(turns)]),
                                ("short", "Short transcript", ["Say little"]),
                                ("native", "Streaming native", ["Say little"]),
                                ("parley", "Streaming parley", ["Say little"])):
        session = call(sandbox, "POST", "/api/session", folder)["data"]["id"]
        call(sandbox, "PATCH", f"/api/session/{session}", {"title": title})
        for n, text in enumerate(prompts):
            prompt(sandbox, session, text)
            settled(sandbox, session, n + 1)
        call(sandbox, "PATCH", f"/api/session/{session}", {"title": title})
        made[key] = session
    return made, total


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rounds", type=int, default=2)
    parser.add_argument("--size", default="1400x900")
    parser.add_argument("--refresh", type=int, default=144)
    parser.add_argument("--turns", type=int, default=6)
    parser.add_argument("--sections", type=int, default=4)
    parser.add_argument("--binary", default=f"{REPO}/target/mcp/release/harlo")
    parser.add_argument("--server", default=f"{REPO}/target/release/harlo-server")
    parser.add_argument("--out", default=f"{REPO}/target/parley-compare")
    args = parser.parse_args()
    size = tuple(map(int, args.size.split("x")))
    os.makedirs(args.out, exist_ok=True)
    env = dict(os.environ, HARLO_SERVER_BIN=args.server)
    sandbox = dict(line.split("=", 1) for line in subprocess.run(
        [f"{REPO}/tools/sandbox.sh"], env=env, capture_output=True, text=True, check=True).stdout.split())
    runs = []
    try:
        sessions, total = build(sandbox, args.turns, args.sections)
        print(f"{args.turns} turns, {args.turns * args.sections} sections, {total} bytes of answers", flush=True)
        answers = {"native": 1, "parley": 1}
        for number in range(args.rounds):
            order = ("native", "parley") if number % 2 == 0 else ("parley", "native")
            for mode in order:
                compositor = Compositor(size, args.refresh)
                try:
                    window = Window(mode, size, sandbox, compositor, args.binary, args.out)
                    window.mode_answers = answers[mode]
                    try:
                        window.start()
                        run = window.measure(sessions, sandbox)
                    finally:
                        log = getattr(window, "wire", None)
                        if log and os.path.exists(log.path):
                            shutil.copy(log.path, f"{args.out}/{number + 1}-{mode}.log")
                        window.stop()
                    answers[mode] += 1
                    run["round"] = number + 1
                    runs.append(run)
                    print(json.dumps(run), flush=True)
                finally:
                    compositor.stop()
    finally:
        subprocess.run([f"{REPO}/tools/sandbox.sh", "stop", sandbox["DIR"]], check=False)
        with open(f"{args.out}/runs.json", "w") as f:
            json.dump(runs, f, indent=1)


if __name__ == "__main__":
    main()
