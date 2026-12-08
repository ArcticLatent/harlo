#!/usr/bin/env python3
"""Puts the video player's GStreamer inside Harlo.app:

    packaging/macos/gstreamer.py dist/Harlo.app

Copies the plugins Harlo plays videos with (PLUGINS) from Homebrew's
GStreamer, and every library they and Harlo load that macOS doesn't have,
into Contents/Frameworks (the plugins: Contents/Resources/gstreamer-1.0);
points each at its neighbours instead of at
Homebrew; adds GStreamer's plugin scanner beside Harlo; and copies the
licence of every Homebrew package it took from. Run it before the bundle
is signed: a changed library needs signing again (bundle.sh does that).

Only libraries under licences Harlo can ship beside its own code go in
(LGPL, BSD, MIT and the like): a library on the REFUSED list stops it. The
decoders are Apple's own (VideoToolbox, AudioToolbox) plus VP8/VP9, AV1,
Opus and Vorbis; nothing from FFmpeg.

Needs: Homebrew's gstreamer, and Xcode's otool and install_name_tool.
"""

import json
import os
import re
import shutil
import subprocess
import sys

# The plugins, by file name without "libgst" and ".dylib".
PLUGINS = [
    # What every pipeline is made of, and playbin.
    "coreelements", "typefindfunctions", "playback", "app", "autodetect",
    # Frames and sound between elements.
    "videoconvertscale", "videorate", "videofilter", "deinterlace", "opengl",
    "audioconvert", "audioresample", "volume",
    # Apple's decoders and sound output.
    "applemedia", "osxaudio",
    # Containers and their parsers.
    "isomp4", "matroska", "ogg", "videoparsersbad", "audioparsers",
    # Decoders Apple has none of.
    "vpx", "dav1d", "opus", "vorbis",
    # Videos on another computer's server.
    "curl",
]

# Libraries whose licence doesn't allow shipping them here (GPL builds,
# FFmpeg as Homebrew configures it). One in the closure is a mistake in
# PLUGINS, not something to ship.
REFUSED = re.compile(r"lib(av(codec|format|util|filter|device)|sw(scale|resample)|postproc|"
                     r"x264|x265|xvidcore|rubberband|mpeg2|a52|dvdread|dvdnav|cdio|fdk-aac)\b")

# Packages with GPL programs whose library is LGPL: only that library may
# be taken from them.
LGPL_LIBRARY = {"gettext": "libintl."}

SYSTEM = ("/usr/lib/", "/System/")

# A package's licence texts, as Homebrew keeps them at its top.
TEXTS = re.compile(r"(COPYING|LICEN[SC]E|COPYRIGHT|NOTICE|PATENTS|"
                   r"(L?GPL|BSD|MIT|Apache|MPL|ISC|Zlib)[-.\w]*\.txt)", re.I)


def run(*argv):
    return subprocess.run(argv, check=True, capture_output=True, text=True).stdout


def needs(binary):
    """The libraries `binary` loads that macOS doesn't have, as it names them."""
    lines = run("otool", "-L", binary).splitlines()[1:]
    names = [line.split(" (")[0].strip() for line in lines]
    return [n for n in names if not n.startswith(SYSTEM)]


def own_name(binary):
    out = run("otool", "-D", binary).splitlines()
    return out[1].strip() if len(out) > 1 else None


def rpaths(binary):
    out = run("otool", "-l", binary)
    return re.findall(r"cmd LC_RPATH\n\s+cmdsize \d+\n\s+path (\S+)", out)


def resolve(name, user, prefix):
    """The file a library name stands for, as `user` would find it."""
    if name.startswith("@rpath/"):
        rest = name[len("@rpath/"):]
        folders = [r.replace("@loader_path", os.path.dirname(user)) for r in rpaths(user)]
        for folder in folders + [f"{prefix}/lib"]:
            path = os.path.join(folder, rest)
            if os.path.exists(path):
                return os.path.realpath(path)
        raise SystemExit(f"gstreamer.py: {user} needs {name}, found nowhere")
    if name.startswith("@loader_path/"):
        return os.path.realpath(os.path.join(os.path.dirname(user), name[len("@loader_path/"):]))
    return os.path.realpath(name)


def formula(path):
    """The Homebrew package a file is from, and that package's folder."""
    found = re.match(r"(.*/Cellar/([^/]+)/[^/]+)/", path)
    return (found.group(2), found.group(1)) if found else (None, None)


def main():
    if len(sys.argv) != 2 or not os.path.isdir(f"{sys.argv[1]}/Contents/MacOS"):
        raise SystemExit(__doc__)
    app = os.path.abspath(sys.argv[1])
    brew = run("brew", "--prefix").strip()
    gst = os.path.realpath(run("brew", "--prefix", "gstreamer").strip())
    frameworks = f"{app}/Contents/Frameworks"
    # (Not under Frameworks: a folder there has to be a bundle of its own
    # to be signed.)
    plugins = f"{app}/Contents/Resources/gstreamer-1.0"
    os.makedirs(plugins, exist_ok=True)
    os.makedirs(frameworks, exist_ok=True)

    harlo = f"{app}/Contents/MacOS/harlo"
    scanner = f"{app}/Contents/MacOS/gst-plugin-scanner"
    shutil.copy2(f"{gst}/libexec/gstreamer-1.0/gst-plugin-scanner", scanner)
    os.chmod(scanner, 0o755)

    # Every file to fix, with where it came from (to resolve what it needs).
    placed = {harlo: harlo, scanner: f"{gst}/libexec/gstreamer-1.0/gst-plugin-scanner"}
    for name in PLUGINS:
        source = f"{gst}/lib/gstreamer-1.0/libgst{name}.dylib"
        if not os.path.exists(source):
            raise SystemExit(f"gstreamer.py: Homebrew's GStreamer has no {name} plugin")
        target = f"{plugins}/libgst{name}.dylib"
        shutil.copy2(source, target)
        placed[target] = source

    # The libraries they need, and the ones those need, each copied once
    # under the name it's asked for by.
    libraries = {}
    queue = list(placed.items())
    while queue:
        target, source = queue.pop()
        for name in needs(target):
            if name == own_name(target):
                continue
            path = resolve(name, source, brew)
            if REFUSED.search(os.path.basename(path)):
                raise SystemExit(f"gstreamer.py: {os.path.basename(source)} needs {path}, "
                                 "which can't be shipped")
            if path not in libraries:
                copy = f"{frameworks}/{os.path.basename(name)}"
                shutil.copy2(path, copy)
                os.chmod(copy, 0o644)
                libraries[path] = copy
                queue.append((copy, path))

    # Each file names itself and its neighbours through the bundle.
    for target, source in {**placed, **{copy: path for path, copy in libraries.items()}}.items():
        changes = []
        for name in needs(target):
            if name == own_name(target):
                continue
            copy = libraries[resolve(name, source, brew)]
            changes += ["-change", name, f"@rpath/{os.path.basename(copy)}"]
        if target.endswith(".dylib"):
            changes += ["-id", f"@rpath/{os.path.basename(target)}"]
        else:
            for old in rpaths(target):
                changes += ["-delete_rpath", old]
            changes += ["-add_rpath", "@executable_path/../Frameworks"]
        os.chmod(target, os.stat(target).st_mode | 0o200)
        subprocess.run(["install_name_tool", *changes, target], check=True,
                       stderr=subprocess.DEVNULL)

    # The licences of what was taken: each package's texts, and what
    # Homebrew says its licence is. A GPL-only package stops here.
    packages, taken = {}, {}
    for path in [*placed.values(), *libraries]:
        name, folder = formula(path)
        if name:
            packages[name] = folder
            taken.setdefault(name, []).append(os.path.basename(path))
    said = json.loads(run("brew", "info", "--json=v2", *sorted(packages)))["formulae"]
    licences = {f["name"]: f.get("license") for f in said}
    for name, folder in sorted(packages.items()):
        licence = json.dumps(licences.get(name))
        only = LGPL_LIBRARY.get(name)
        lgpl_part = only and all(file.startswith(only) for file in taken[name])
        if re.search(r"(?<!L)GPL", licence) and "any_of" not in licence and not lgpl_part:
            raise SystemExit(f"gstreamer.py: {name} is under {licence}, which can't be shipped")
        out = f"{app}/Contents/Resources/licenses/video/{name}"
        os.makedirs(out, exist_ok=True)
        with open(f"{out}/LICENCE-NAME.txt", "w") as f:
            f.write(f"{name}: {licence}\n")
        for text in os.listdir(folder):
            if TEXTS.match(text) and os.path.isfile(f"{folder}/{text}"):
                shutil.copy2(f"{folder}/{text}", f"{out}/{text}")

    left = [f"{t}: {n}" for t in [*placed, *libraries.values()] for n in needs(t)
            if not n.startswith("@rpath/")]
    if left:
        raise SystemExit("gstreamer.py: still pointing outside the bundle:\n  " + "\n  ".join(left))
    print(f"GStreamer in {app}: {len(PLUGINS)} plugins, {len(libraries)} libraries, "
          f"from {', '.join(f'{n} ({json.dumps(licences.get(n))})' for n in sorted(packages))}")


if __name__ == "__main__":
    main()
