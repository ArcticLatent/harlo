#!/usr/bin/env python3
"""Whether a newer Chromium is out than the one Harlo's browser runs on.

Harlo pins one build of CEF (Chromium as a library). It follows the line that
Chrome's extended stable channel is on: each stays there for months and gets
security fixes every week or two. So this looks for:

- A newer build of the line Harlo is on: exits 1. Only the pin changes.
- Chrome's extended channel on a newer line: exits 1 once there is a build of
  it and the `cef` crate supports it, or once the wait is longer than PATIENCE,
  as the old line gets no more fixes.

Otherwise it exits 0. Anything it can't read or fetch is an error (exit 2),
never a pass.

    tools/browser-version.py
"""

import datetime
import json
import re
import sys
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
PINNED = REPO / "crates/harlo-browser/src/runtime.rs"
BUILDS = "https://cef-builds.spotifycdn.com/index.json"
# CEF's names for the systems Harlo's browser runs on.
SYSTEMS = ("linux64", "macosarm64")
CRATE = "https://crates.io/api/v1/crates/cef/versions"
# What Chrome's extended stable channel serves now. Linux has no such channel,
# but the fixes are the same.
EXTENDED = (
    "https://versionhistory.googleapis.com/v1/chrome/platforms/win64/channels/extended"
    "/versions/all/releases?filter=endtime=none"
)

# How long a new line may wait for a build or the crate: both usually follow
# within days. After this, somebody should look at why they haven't.
PATIENCE = datetime.timedelta(days=14)


def number(version):
    """`158.0.7+g8900448+chromium-…` as (158, 0, 7), to compare."""
    found = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(\+.*)?", version)
    if not found:
        raise ValueError(f"not a CEF version: {version!r}")
    return tuple(int(part) for part in found.groups()[:3])


def dotted(version):
    return ".".join(str(part) for part in version)


def pinned(source):
    """The build Harlo runs on."""
    found = re.search(r'^const VERSION: &str = "([^"]+)";$', source, re.M)
    if not found:
        raise ValueError(f"no VERSION in {PINNED}")
    return number(found.group(1))


def stable(index):
    """Every stable build there is for all of Harlo's systems: its Chromium and
    the day the last of them came out."""
    lists = [listed(index[system]["versions"]) for system in SYSTEMS]
    builds = {
        build: (lists[0][build][0], max(there[build][1] for there in lists))
        for build in set.intersection(*map(set, lists))
    }
    if not builds:
        raise ValueError("no stable builds in CEF's list")
    return builds


def listed(versions):
    """The stable builds among one system's."""
    builds = {}
    for build in versions:
        days = [file["last_modified"][:10] for file in build["files"]]
        # Those of 2019 and before are numbered another way, as in 3.3683.1920.
        old = build["cef_version"].startswith("3.")
        if build["channel"] == "stable" and days and not old:
            out = datetime.date.fromisoformat(min(days))
            builds[number(build["cef_version"])] = (build["chromium_version"], out)
    return builds


def supported(versions):
    """The crate's newest release for each line, by the line's number."""
    found = {}
    for release in versions["versions"]:
        ours, _, cef = release["num"].partition("+")
        if cef and "-" not in ours and not release["yanked"]:
            line, best = number(cef)[0], (number(cef), number(ours))
            found[line] = max(found.get(line, best), best)
    if not found:
        raise ValueError("no releases in the crate's list")
    return {line: dotted(ours) for line, (_, ours) in found.items()}


def extended(releases):
    """The line most of the extended channel is on, and the day it got there.

    A new line starts with a few computers, or none."""
    most = max(releases["releases"], key=lambda release: release["fraction"])
    since = datetime.date.fromisoformat(most["serving"]["startTime"][:10])
    return int(most["version"].split(".")[0]), since


def verdict(ours, builds, crate, channel, today):
    """What to say, and whether somebody has to act."""
    line, since = channel
    here = f"Harlo's browser is on {dotted(ours)}."
    steps = "browser-helper/README.md says how."
    if line <= ours[0]:
        newest = max((build for build in builds if build[0] == ours[0]), default=ours)
        if newest <= ours:
            return f"{here} It's the newest build of its line.", False
        chromium, out = builds[newest]
        return (
            f"{here} Update to {dotted(newest)} (Chromium {chromium}), "
            f"out since {out}: {steps}"
        ), True
    moved = f"{here} Chrome's extended stable channel is on {line} now."
    ready = [build for build in builds if build[0] == line]
    if ready and line in crate:
        return (
            f"{moved} Update to {dotted(max(ready))}, with the cef crate "
            f"{crate[line]}: {steps}"
        ), True
    lacks = "The cef crate doesn't support it yet" if ready else "CEF has no build of it yet"
    return f"{moved} {lacks}.", today - since > PATIENCE


def fetch(url):
    # crates.io refuses requests that don't name their program.
    request = urllib.request.Request(url, headers={"User-Agent": "cef-version-check"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return json.load(answer)


def main():
    try:
        said, act = verdict(
            pinned(PINNED.read_text()),
            stable(fetch(BUILDS)),
            supported(fetch(CRATE)),
            extended(fetch(EXTENDED)),
            datetime.datetime.now(datetime.timezone.utc).date(),
        )
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"Couldn't compare the versions: {error!r}", file=sys.stderr)
        return 2
    print(said)
    return 1 if act else 0


if __name__ == "__main__":
    sys.exit(main())
