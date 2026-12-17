#!/usr/bin/env python3
"""Runs the browser on a Mac through its life and measures it.

    tools/browser-lab/mac/lab.py [--no-build] [--json FILE] [--folder PATH]

A real window opens on the screen for as long as it runs. The browser has a
scratch home and profile, the local page of the Linux lab and a stand-in for
the keychain; nothing goes on the network. Memory is what Activity Monitor
counts, of the window and all the browser's processes. Each check prints as it
passes; one that fails ends the run.

CEF_PATH is the unpacked CEF for macosarm64, and CMAKE may name a cmake.
"""

import argparse
import ctypes
import json
import os
import queue
import random
import shutil
import signal
import subprocess
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.realpath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
ROOT = os.path.join(REPO, "target", "browser", "mac")
TARGET = os.path.join(ROOT, "lab")
CEF = os.environ.get("CEF_PATH") or os.path.join(ROOT, "cef")
# Chromium's sandbox lets its processes read the folder (or the app) that the
# program lies in, so the program goes beside Chromium.
FOLDER = os.path.realpath(os.path.join(CEF, "Release"))
HELPER = os.path.join(FOLDER, "harlo-browser")
FRAMEWORK = os.path.join(FOLDER, "Chromium Embedded Framework.framework")
HOST = os.path.join(TARGET, "release", "browser-mac-host")
PAGE = os.path.join(HERE, "..", "split", "page.html")

system = ctypes.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True)


class Usage(ctypes.Structure):
    """The start of `rusage_info_v2`."""
    _fields_ = [("uuid", ctypes.c_uint8 * 16)] + [(name, ctypes.c_uint64) for name in (
        "user", "system", "idle_wakeups", "interrupt_wakeups", "pageins", "wired", "resident", "footprint",
        "start", "exit", "child_user", "child_system", "child_idle", "child_interrupt", "child_pageins",
        "child_elapsed", "read", "written")]


class Timebase(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


TIMEBASE = Timebase()
system.mach_timebase_info(ctypes.byref(TIMEBASE))


def usage(pid):
    found = Usage()
    return found if system.proc_pid_rusage(pid, 2, ctypes.byref(found)) == 0 else None


def build():
    env = dict(os.environ, CARGO_TARGET_DIR=TARGET, CEF_PATH=CEF)
    subprocess.run([os.path.join(REPO, "tools", "mac", "capped"), "--max", "12G", "cargo", "build", "--release",
                    "-j", "6", "--manifest-path", os.path.join(HERE, "Cargo.toml")], env=env, check=True)


def browsers():
    """Every process of the browser's program, as {pid: its kind}."""
    found = {}
    out = subprocess.run(["ps", "-axww", "-o", "pid=,command="], capture_output=True, text=True).stdout
    for line in out.splitlines():
        pid, _, command = line.strip().partition(" ")
        if command.startswith(HELPER):
            kind = command.partition("--type=")[2].split(" ")[0] or "browser"
            found[int(pid)] = "page" if kind == "renderer" else kind
    return found


def confined(pid):
    return system.sandbox_check(pid, None, 0) == 1


def memory(pids):
    return round(sum(found.footprint for pid in pids if (found := usage(pid))) / 2**20, 1)


def cpu(pids):
    ticks = sum(found.user + found.system for pid in pids if (found := usage(pid)))
    return ticks * TIMEBASE.numer / TIMEBASE.denom / 1e9


class Host:
    def __init__(self, root, page):
        home = os.path.join(root, "home")
        self.scratch = os.path.join(home, "tmp")
        os.makedirs(self.scratch, exist_ok=True)
        env = {k: v for k, v in os.environ.items() if not k.startswith(("XDG_", "CLAUDE", "DYLD_"))}
        env.update(HOME=home, CFFIXED_USER_HOME=home, TMPDIR=self.scratch, BROWSER_LAB_HELPER=HELPER,
                   BROWSER_LAB_FRAMEWORK=FRAMEWORK, BROWSER_LAB_PAGE="file://" + os.path.realpath(page))
        self.log = open(os.path.join(root, "host.log"), "ab")
        self.process = subprocess.Popen([HOST], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=self.log, text=True, bufsize=1)
        self.pid, self.events = self.process.pid, queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
        self.gpu = self.wait("window")["gpu"]

    def read(self):
        for line in self.process.stdout:
            self.events.put(json.loads(line))
        self.events.put(None)

    def do(self, line):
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
                raise SystemExit(f"FAIL: the window ended before {event}")
            if got["event"] in ("error", "unsupported", "stranger", "helper gone") and event != got["event"]:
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
            if all(abs(a - b) <= 6 for a, b in zip(got, want)):
                return
            if time.time() > deadline:
                raise SystemExit(f"FAIL: {got} at {x},{y}, not {want}")
            time.sleep(0.05)

    def busy(self, seconds):
        """CPU in percent of a core, of the window and of the browser."""
        pids = browsers()
        before = cpu([self.pid]), cpu(pids)
        time.sleep(seconds)
        return [round((now - then) / seconds * 100, 1) for now, then in zip((cpu([self.pid]), cpu(pids)), before)]


def gone(timeout=5):
    """How long the browser's processes took to go, all of them."""
    start = time.time()
    while left := browsers():
        if time.time() - start > timeout:
            raise SystemExit(f"FAIL: processes left: {left}")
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


def ports(pid):
    """How many Mach ports and files a process has open."""
    out = subprocess.run(["lsof", "-p", str(pid)], capture_output=True, text=True).stdout
    return len(out.splitlines())


def run(root, out, short):
    blue, red, green, yellow = (32, 64, 96), (192, 32, 32), (32, 192, 32), (192, 192, 32)
    h = Host(root, PAGE)
    try:
        out["gpu"] = h.gpu
        time.sleep(3)
        out["window_alone"] = {"memory": memory([h.pid]), "cpu": h.busy(3)[0]}
        out["first_frame_cold"] = h.open()
        time.sleep(4)
        h.pixel(400, 100, blue)
        h.pixel(50, 50, red)
        tree = browsers()
        out["open"] = {"memory": memory([h.pid, *tree]), "window": memory([h.pid]),
                       "each": sorted((kind, memory([pid])) for pid, kind in tree.items())}
        check(True, "a frame drawn in the browser's process shows in the window")
        held = {kind: confined(pid) for pid, kind in tree.items()}
        out["sandboxed"] = held
        check(held.get("page") and all(v for k, v in held.items() if k != "browser"),
              f"the browser's sandbox holds its other processes: {sorted(held)}")

        h.do("click 50 50")
        h.wait("title", title="pressed true")
        h.pixel(50, 50, green)
        h.do("click 100 115")
        h.do("type héllo 日本")
        h.wait("title", title="typed héllo 日本")
        check(True, "clicks and text reach the page")
        if short:
            h.close()
            out["close"] = gone()
            return

        h.stats()
        out["still"] = {"cpu": h.busy(5), "frames": h.stats()["frames"] - 1}
        h.do("click 40 240")
        h.wait("title", title="moving")
        time.sleep(1)
        h.stats()
        busy = h.busy(10)
        stats = h.stats()
        out["moving"] = {"cpu": busy, "fps": round((stats["frames"] - 1) / 10, 1), "take_us": stats["take_us"],
                         "memory": memory([h.pid, *browsers()])}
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
        for width, height, scale in ((720, 720, 1), (640, 500, 1.5), (500, 400, 2), (720, 720, 2)):
            h.do(f"size {width} {height} {scale}")
            want = [round(width * scale), round(height * scale)]
            deadline = time.time() + 5
            while (size := h.stats()["size"]) != want:
                if time.time() > deadline:
                    raise SystemExit(f"FAIL: {size} doesn't become {want}")
                time.sleep(0.05)
            h.pixel(want[0] - 5, want[1] - 5, yellow)
            # The same place of the page, at every scale.
            h.pixel(round(119 * scale) - 1, round(79 * scale) - 1, green)
            h.pixel(round(121 * scale) + 1, round(50 * scale), blue)
        check(True, "the page follows sizes and scales, to its last corner")
        h.stats()
        busy = h.busy(5)
        stats = h.stats()
        out["moving_2x"] = {"cpu": busy, "fps": round((stats["frames"] - 1) / 5, 1), "take_us": stats["take_us"]}

        h.do("crash-page")
        out["page_crash"] = h.wait("page gone")["why"]
        check(h.process.poll() is None, "a crashed page leaves the window running")
        out["close"] = {"ms": h.close()["ms"], "rest": gone(), "left": emptied(h)}
        check(out["close"]["left"] == [], "closing ends every process and removes the profile")
        time.sleep(2)
        out["after_close"] = memory([h.pid])

        first, after, files = [], [], []
        for _ in range(20):
            first.append(h.open()["ms"])
            h.close()
            gone()
            after.append(memory([h.pid]))
            files.append(ports(h.pid))
        check(emptied(h) == [], "nor files")
        out["reopened"] = {"first_frame_ms": first, "window": after, "files": files}
        check(max(files[5:]) <= files[4] + 2, f"20 more times leave no open files behind ({files[0]} to {files[-1]})")

        h.open()
        os.kill(next(pid for pid, kind in browsers().items() if kind == "browser"), signal.SIGKILL)
        h.wait("helper gone")
        out["killed"] = {"rest": gone(15), "left": emptied(h)}
        h.open()
        h.pixel(400, 100, blue)
        check(out["killed"]["left"] == [], "a killed browser is noticed, leaves nothing behind, and opens again")

        h.do("click 40 240")
        h.wait("title", title="moving")
        h.process.kill()
        h.process.wait()
        out["window_killed"] = {"rest": gone(15), "left": emptied(h)}
        check(out["window_killed"]["left"] == [], "a killed window takes the browser and its profile with it")
        h = Host(root, PAGE)
        h.open()
        h.do("quit")
        h.process.wait(10)
        gone(1)
        check(h.process.returncode == 0, "quitting with a browser open ends both")
    finally:
        if h.process.poll() is None:
            h.process.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--short", action="store_true", help="only that it starts, draws and takes input")
    parser.add_argument("--json")
    parser.add_argument("--folder", help="a folder with Chromium and a signed copy of the program in it")
    options = parser.parse_args()
    global HELPER, FRAMEWORK
    if not options.no_build:
        build()
    if options.folder:
        folder = os.path.realpath(options.folder)
        HELPER = os.path.join(folder, "harlo-browser")
        FRAMEWORK = os.path.join(folder, "Chromium Embedded Framework.framework")
    else:
        # A new file: macOS remembers the signature of one it has run.
        if os.path.exists(HELPER):
            os.remove(HELPER)
        shutil.copy2(os.path.join(TARGET, "release", "browser-mac-helper"), HELPER)
    if browsers():
        raise SystemExit("A browser of the lab runs already")
    root, out = os.path.realpath(tempfile.mkdtemp(prefix="harlo-browser-lab-")), {}
    try:
        run(root, out, options.short)
    finally:
        for pid in browsers():
            os.kill(pid, signal.SIGKILL)
        print(json.dumps(out, indent=1))
        if options.json:
            with open(options.json, "w") as f:
                json.dump(out, f, indent=1)
        print("log:", os.path.join(root, "host.log"), flush=True)


if __name__ == "__main__":
    main()
