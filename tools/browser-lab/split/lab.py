#!/usr/bin/env python3
"""Runs the browser helper through its life and measures it.

    tools/browser-lab/split/lab.py [--no-build] [--json FILE] [--options "--…"]

The host window runs on a headless mutter of its own (tools/parley-lab's), so
nothing shows on the desktop, with a scratch home and the local page.html; it
never goes on the network. Memory is the PSS of the host and all the browser's
processes. Each check prints as it passes; one that fails ends the run.
"""

import argparse
import json
import os
import queue
import random
import signal
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.join(REPO, "tools", "parley-lab"))
import compare  # noqa: E402

TARGET = os.path.join(REPO, "target", "browser-split")
CEF = os.environ.get("CEF_PATH") or os.path.join(REPO, "target", "browser-lab", "cef")
RUNTIME = os.path.join(CEF, "156.0.31", "cef_linux_x86_64")
# (Real, as /proc names it: `target` may be a link.)
HELPER = os.path.realpath(os.path.join(RUNTIME, "harlo-browser-helper"))
HOST = os.path.join(TARGET, "release", "browser-host")
OPTIONS = ""
TICK = os.sysconf("SC_CLK_TCK")


def build():
    env = dict(os.environ, CARGO_TARGET_DIR=TARGET, CEF_PATH=CEF, CARGO_BUILD_JOBS="4")
    subprocess.run(["systemd-run", "--user", "--scope", "-q", "-p", "MemoryMax=12G", "-p", "MemorySwapMax=0",
                    "cargo", "build", "--release"], cwd=HERE, env=env, check=True)
    subprocess.run(["install", "-m", "755", os.path.join(TARGET, "release", "browser-helper"), HELPER], check=True)


def browsers():
    """Every process of the helper's program, the browser's own included."""
    found = []
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            if os.readlink(f"/proc/{pid}/exe").removesuffix(" (deleted)") == HELPER:
                found.append(int(pid))
        except OSError:
            pass
    return found


def confined():
    """How many page processes the browser's sandbox holds: system calls
    filtered, in user, process and network namespaces apart from ours.

    Page processes are forked, so they keep their parent's name: they are
    told by where they run. One with a page's name outside, or a browser
    started without its sandbox, counts as none.
    """
    def spaces(pid):
        return [os.readlink(f"/proc/{pid}/ns/{kind}") for kind in ("user", "pid", "net")]
    ours, held = spaces("self"), 0
    for pid in browsers():
        with open(f"/proc/{pid}/cmdline", "rb") as f:
            words = f.read().split(b"\0")
        with open(f"/proc/{pid}/status") as f:
            filtered = "Seccomp:\t2" in f.read()
        apart = all(a != b for a, b in zip(spaces(pid), ours))
        if b"--no-sandbox" in words or (b"--type=renderer" in words and not (filtered and apart)):
            return 0
        held += filtered and apart
    return held


def pss(pids):
    total = 0
    for pid in pids:
        try:
            with open(f"/proc/{pid}/smaps_rollup") as f:
                total += next(int(line.split()[1]) for line in f if line.startswith("Pss:"))
        except (OSError, StopIteration):
            pass
    return round(total / 1024, 1)


def cpu(pids):
    total = 0
    for pid in pids:
        try:
            with open(f"/proc/{pid}/stat") as f:
                fields = f.read().rsplit(")", 1)[1].split()
            total += int(fields[11]) + int(fields[12])
        except OSError:
            pass
    return total / TICK


def gpu(pids):
    """Graphics memory in MiB, as the driver counts it."""
    out = subprocess.run(["nvidia-smi"], capture_output=True, text=True).stdout
    total = 0
    for line in out.splitlines():
        words = line.replace("|", " ").split()
        if words and words[-1].endswith("MiB") and any(w == str(p) for p in pids for w in words[:5]):
            total += int(words[-1][:-3])
    return total


class Host:
    def __init__(self, screen, page, **more):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("XDG_", "CLAUDE", "DISPLAY"))}
        home = os.path.join(screen.root, "host")
        os.makedirs(os.path.join(home, "tmp"), exist_ok=True)
        self.scratch = os.path.join(home, "tmp")
        env.update(HOME=home, TMPDIR=self.scratch, XDG_RUNTIME_DIR=os.environ["XDG_RUNTIME_DIR"],
                   WAYLAND_DISPLAY=screen.name, DBUS_SESSION_BUS_ADDRESS="unix:path=/nonexistent",
                   BROWSER_LAB_HELPER=HELPER, BROWSER_LAB_PAGE=page if "://" in page else "file://" + page, BROWSER_LAB_OPTIONS=OPTIONS, LD_LIBRARY_PATH=RUNTIME)
        env.update(more)
        self.log = open(os.path.join(screen.root, "host.log"), "ab")
        self.process = subprocess.Popen([HOST], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=self.log, text=True, bufsize=1)
        self.pid, self.events = self.process.pid, queue.Queue()
        # The page's titles since the last command.
        self.titles = []
        threading.Thread(target=self.read, daemon=True).start()
        self.gpu = self.wait("window")["gpu"]

    def read(self):
        for line in self.process.stdout:
            event = json.loads(line)
            if event["event"] == "title":
                self.titles.append(event["title"])
            self.events.put(event)
        self.events.put(None)

    def do(self, line):
        self.titles = []
        self.process.stdin.write(line + "\n")

    def wait(self, event, timeout=20, **fields):
        """The next `event` with `fields`; others before it are let go."""
        deadline = time.time() + timeout
        while True:
            try:
                got = self.events.get(timeout=max(0.01, deadline - time.time()))
            except queue.Empty:
                raise SystemExit(f"FAIL: no {event} {fields} in {timeout} s") from None
            if got is None:
                raise SystemExit(f"FAIL: the host ended before {event}")
            if got["event"] in ("error", "unsupported") and event != got["event"]:
                raise SystemExit(f"FAIL: {got}")
            if got["event"] == event and all(got.get(k) == v for k, v in fields.items()):
                return got

    def open(self):
        self.do("open")
        return self.wait("first frame")

    def close(self):
        self.do("close")
        return self.wait("ended")

    def stats(self):
        self.do("stats")
        return self.wait("stats")

    def pixel(self, x, y, want, timeout=5):
        """Waits until the frame has about the colour `want` at x, y."""
        deadline = time.time() + timeout
        while True:
            self.do(f"pixel {x} {y}")
            got = self.wait("pixel")["rgba"]
            if all(abs(a - b) <= 3 for a, b in zip(got, want)):
                return
            if time.time() > deadline:
                raise SystemExit(f"FAIL: {got} at {x},{y}, not {want}")
            time.sleep(0.05)

    def tree(self):
        return [self.pid, *browsers()]

    def busy(self, seconds):
        """CPU in percent of a core, of the host and of the browser."""
        pids = browsers()
        before = cpu([self.pid]), cpu(pids)
        time.sleep(seconds)
        return [round((now - then) / seconds * 100, 1) for now, then in zip((cpu([self.pid]), cpu(pids)), before)]


def gone(timeout=5):
    """How long the browser's processes took to go, all of them."""
    start = time.time()
    while browsers():
        if time.time() - start > timeout:
            raise SystemExit(f"FAIL: processes left: {browsers()}")
        time.sleep(0.02)
    return round(time.time() - start, 2)


def emptied(h, timeout=3):
    """What is left in the folder for scratch files, once it's had a moment."""
    deadline = time.time() + timeout
    while (left := os.listdir(h.scratch)) and time.time() < deadline:
        time.sleep(0.05)
    return left


def check(condition, what):
    if not condition:
        raise SystemExit(f"FAIL: {what}")
    print(f"ok   {what}", flush=True)


def run(screen, out):
    page = os.path.join(HERE, "page.html")
    blue, red, green, yellow = (32, 64, 96), (192, 32, 32), (32, 192, 32), (192, 192, 32)
    h = Host(screen, page)
    out["gpu"] = h.gpu
    time.sleep(4)
    out["host_alone"] = {"pss": pss([h.pid]), "gpu": gpu([h.pid]), "cpu": h.busy(4)[0]}

    out["first_frame_cold"] = h.open()
    time.sleep(5)
    h.pixel(400, 100, blue)
    h.pixel(50, 50, red)
    out["open"] = {"pss": pss(h.tree()), "host_pss": pss([h.pid]), "processes": len(browsers()),
                   "gpu": gpu(h.tree())}
    check(True, "a frame drawn in the browser's process shows in the host")

    out["sandboxed"] = confined()
    check(out["sandboxed"] > 0, f"the browser's sandbox holds its {out['sandboxed']} page processes")

    h.do("click 50 50")
    h.wait("title", title="pressed true")
    h.pixel(50, 50, green)
    h.do("click 100 115")
    h.do("type héllo 日本")
    h.wait("title", title="typed héllo 日本")
    check(True, "clicks and text reach the page")

    h.stats()
    out["still"] = {"cpu": h.busy(5), "frames": h.stats()["frames"] - 1}
    h.do("click 40 240")
    h.wait("title", title="moving")
    time.sleep(1)
    h.stats()
    busy = h.busy(10)
    stats = h.stats()
    out["moving"] = {"cpu": busy, "fps": round((stats["frames"] - 1) / 10, 1), "take_us": stats["take_us"],
                     "pss": pss(h.tree())}
    check(out["moving"]["fps"] > 50, f"it draws {out['moving']['fps']} frames a second")

    h.do("hide")
    time.sleep(1)
    h.stats()
    out["hidden"] = {"cpu": h.busy(5), "frames": h.stats()["frames"] - 1}
    check(out["hidden"]["frames"] == 0, "out of sight it draws nothing")
    h.do("show")
    time.sleep(1)
    check(h.stats()["frames"] > 20, "and goes on when it's back")

    random.seed(1)
    for _ in range(60):
        h.do(f"size {random.randrange(300, 1100)} {random.randrange(300, 760)} 1")
        time.sleep(random.choice((0, 0.01, 0.05)))
    for width, height, scale in ((720, 720, 1), (640, 500, 1.25), (640, 500, 1.5), (500, 400, 2), (720, 720, 1)):
        h.do(f"size {width} {height} {scale}")
        want = [round(width * scale), round(height * scale)]
        deadline = time.time() + 5
        while (size := h.stats()["size"]) != want:
            check(time.time() < deadline, f"{size} becomes {want}") if time.time() > deadline else time.sleep(0.05)
        h.pixel(want[0] - 5, want[1] - 5, yellow)
        # The same place of the page, at every scale.
        h.pixel(round(119 * scale) - 1, round(79 * scale) - 1, green)
        h.pixel(round(121 * scale) + 1, round(50 * scale), blue)
    check(True, "the page follows sizes and scales, to its last corner")

    h.do("crash-page")
    out["page_crash"] = h.wait("page gone")["why"]
    check(h.process.poll() is None, "a crashed page leaves the host running")
    out["close"] = {"ms": h.close()["ms"], "rest": gone(), "left": emptied(h)}
    check(out["close"]["left"] == [], "closing ends every process and removes the profile")
    time.sleep(2)
    out["after_close"] = {"pss": pss([h.pid]), "gpu": gpu([h.pid])}

    first, after, fds = [], [], []
    for _ in range(20):
        first.append(h.open()["ms"])
        h.close()
        gone()
        after.append(pss([h.pid]))
        fds.append(len(os.listdir(f"/proc/{h.pid}/fd")))
    check(emptied(h) == [], "nor files")
    out["reopened"] = {"first_frame_ms": first, "host_pss": after, "host_fds": fds}
    check(max(fds[5:]) <= fds[4] + 2, f"20 more times leave no descriptors behind ({fds[0]} to {fds[-1]})")

    h.open()
    helper = min(browsers())
    os.kill(helper, signal.SIGKILL)
    h.wait("helper gone")
    out["killed"] = {"rest": gone(15), "left": emptied(h)}
    h.open()
    h.pixel(400, 100, blue)
    check(out["killed"]["left"] == [], "a killed browser is noticed, leaves nothing behind, and opens again")

    h.do("click 40 240")
    h.wait("title", title="moving")
    h.process.kill()
    h.process.wait()
    out["host_killed"] = {"rest": gone(15), "left": emptied(h)}
    check(out["host_killed"]["left"] == [], "a killed host takes the browser and its profile with it, in the middle of a frame too")

    h = Host(screen, page)
    h.open()
    h.do("quit")
    h.process.wait(10)
    gone(1)
    check(h.process.returncode == 0, "quitting with a browser open ends both")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--json")
    parser.add_argument("--options", default="", help="more of the browser's own options")
    options = parser.parse_args()
    global OPTIONS
    OPTIONS = options.options
    if not options.no_build:
        build()
    if browsers():
        raise SystemExit("A browser helper runs already")
    screen, out = compare.Compositor((1400, 900), 144), {}
    try:
        run(screen, out)
    finally:
        for pid in browsers():
            os.kill(pid, signal.SIGKILL)
        print(json.dumps(out, indent=1))
        if options.json:
            with open(options.json, "w") as f:
                json.dump(out, f, indent=1)
        print("logs:", screen.root)
        screen.stop()


if __name__ == "__main__":
    main()
