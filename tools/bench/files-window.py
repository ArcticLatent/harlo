#!/usr/bin/env python3
"""Runs the file browser's benchmark (crates/harlo/examples/files_bench.rs)
and prints the middle run of several.

    cargo build --release -p harlo --example files_bench
    python3 -I tools/bench/files-window.py [BINARY] [--runs 5]

BINARY is target/release/examples/files_bench unless another build is named,
such as a copy kept from before a change, to compare.

Each run has a display of its own (Xvfb), a scratch HOME and XDG folders, a
D-Bus address nothing answers at and a null sound device, so nothing of the
real setup is read or written. It runs with the renderer Harlo picks itself,
Skia on the display's OpenGL. The display's refresh rate caps the frames, so
the time to draw one and the processor time one takes tell the cost; on a
display with no graphics card most of that processor time is the driver
drawing in software. The software renderers can't report their frames, so
they aren't timed here; tools/startup-time.py films a start with one.

Run it under a memory cap (`systemd-run --user --scope -q -p MemoryMax=4G`),
and write what it prints into tools/bench/HISTORY.md.
"""

import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
SIZE = "1280x900x24"


def free_display():
    for number in range(91, 120):
        if not os.path.exists(f"/tmp/.X11-unix/X{number}") and not os.path.exists(f"/tmp/.X{number}-lock"):
            return f":{number}"
    raise SystemExit("no free display")


def environment(scratch, display):
    env = {key: value for key, value in os.environ.items()
           if not key.startswith(("XDG_", "CLAUDE", "WAYLAND")) or key == "XDG_RUNTIME_DIR"}
    alsa = os.path.join(scratch, "asound.conf")
    with open(alsa, "w") as f:
        f.write("pcm.!default { type null }\nctl.!default { type null }\n")
    env.update(
        DISPLAY=display,
        HOME=os.path.join(scratch, "home"),
        XDG_CONFIG_HOME=os.path.join(scratch, "config"),
        XDG_DATA_HOME=os.path.join(scratch, "data"),
        XDG_STATE_HOME=os.path.join(scratch, "state"),
        XDG_CACHE_HOME=os.path.join(scratch, "cache"),
        DBUS_SESSION_BUS_ADDRESS=f"unix:path={scratch}/no-bus",
        ALSA_CONFIG_PATH=alsa,
        PULSE_SERVER=f"unix:{scratch}/no-pulse",
        PIPEWIRE_REMOTE=f"{scratch}/no-pipewire",
        HARLO_RELAY="http://127.0.0.1:9",
        HARLO_UPDATE_MANIFEST_URL="http://127.0.0.1:9",
        HARLO_UPDATE_CHANGELOG_URL="http://127.0.0.1:9",
        HARLO_PHONE_PORT="0",
    )
    for name in ("home", "config", "data", "state", "cache"):
        os.makedirs(os.path.join(scratch, name), exist_ok=True)
    return env


def middle(values):
    return statistics.median(values)


def main():
    args = sys.argv[1:]
    runs = int(args[args.index("--runs") + 1]) if "--runs" in args else 5
    named = [a for i, a in enumerate(args) if not a.startswith("--") and (i == 0 or args[i - 1] != "--runs")]
    binary = os.path.abspath(named[0]) if named else os.path.join(ROOT, "target", "release", "examples", "files_bench")
    if not os.path.exists(binary):
        raise SystemExit(f"no {binary}: cargo build --release -p harlo --example files_bench")
    scratch = tempfile.mkdtemp(prefix="harlo-files-bench.")
    display = free_display()
    screen = subprocess.Popen(["Xvfb", display, "-screen", "0", SIZE, "-nolisten", "tcp"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        time.sleep(1.0)
        print(f"{binary} ({os.path.getsize(binary) / 1e6:.1f} MB), {runs} runs each")
        for renderer, extra in (("Skia, the renderer Harlo picks itself", {}),):
            results = []
            for _ in range(runs):
                home = tempfile.mkdtemp(prefix="run.", dir=scratch)
                env = dict(environment(home, display), **extra)
                out = os.path.join(home, "results.json")
                done = subprocess.run([binary, out], env=env, cwd=home, stdout=subprocess.DEVNULL,
                                      stderr=subprocess.PIPE, text=True, timeout=120)
                if not os.path.exists(out):
                    raise SystemExit(f"a run wrote no results:\n{done.stderr[-2000:]}")
                with open(out) as f:
                    results.append(json.load(f))
                shutil.rmtree(home, ignore_errors=True)
            pick = lambda *path: middle([_dig(r, path) for r in results])
            print(f"{renderer}:")
            print(f"  first frame {pick('first_frame_ms'):.0f} ms; the listing presented in {pick('listing_ms'):.1f} ms")
            print(f"  memory {pick('memory_mb', 'first_frame'):.1f} MB at the first frame, "
                  f"{pick('memory_mb', 'after_scroll'):.1f} after scrolling, "
                  f"{pick('memory_mb', 'after_themes'):.1f} after the theme switches")
            print(f"  scrolling: {pick('scroll_frame_ms', 'n'):.0f} frames in 10 s; a frame every "
                  f"{pick('scroll_frame_ms', 'mean'):.2f} ms on average, p50 {pick('scroll_frame_ms', 'p50'):.2f}, "
                  f"p95 {pick('scroll_frame_ms', 'p95'):.2f}, p99 {pick('scroll_frame_ms', 'p99'):.2f}, "
                  f"longest {pick('scroll_frame_ms', 'max'):.1f}")
            print(f"  drawing a frame: {pick('scroll_draw_ms', 'mean'):.2f} ms on average, "
                  f"p50 {pick('scroll_draw_ms', 'p50'):.2f}, p95 {pick('scroll_draw_ms', 'p95'):.2f}, "
                  f"p99 {pick('scroll_draw_ms', 'p99'):.2f}, longest {pick('scroll_draw_ms', 'max'):.1f}; "
                  f"{pick('scroll_cpu_ms_per_frame'):.2f} ms of processor time a frame")
            print(f"  a theme switch: presented in {pick('theme_present_ms', 'p50'):.2f} ms "
                  f"(longest {pick('theme_present_ms', 'max'):.1f}), drawn {pick('theme_to_frame_ms', 'p50'):.1f} ms "
                  f"after it began (longest {pick('theme_to_frame_ms', 'max'):.1f})")
            if all("icons_read" in result for result in results):
                print(f"  file icons read: {pick('icons_read'):.0f}")
    finally:
        screen.terminate()
        screen.wait(timeout=5)
        shutil.rmtree(scratch, ignore_errors=True)


def _dig(result, path):
    for key in path:
        result = result[key]
    return result


if __name__ == "__main__":
    main()
