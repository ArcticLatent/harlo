#!/usr/bin/env python3
"""Whether a newer Chromium is out than the one Harlo's browser runs on.

Harlo pins one build of CEF (Chromium as a library), and Chromium fixes
security problems every week or two. This compares the pinned build with the
newest stable one, and with the newest one the `cef` crate supports:

- The crate supports a newer build: exits 1, as Harlo can be updated.
- A newer build is out, but the crate doesn't support it yet: says so, and
  exits 1 once the wait is longer than PATIENCE.
- Otherwise exits 0.

Anything it can't read or fetch is an error (exit 2), never a pass.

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
CRATE = "https://crates.io/api/v1/crates/cef/versions"

# How long a newer build may wait for the crate. The crate usually follows
# within days; after this, somebody should look at why it hasn't.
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
    """Every stable Linux build: its Chromium and the day it came out."""
    builds = {}
    for build in index["linux64"]["versions"]:
        days = [file["last_modified"][:10] for file in build["files"]]
        # Those of 2019 and before are numbered another way, as in 3.3683.1920.
        old = build["cef_version"].startswith("3.")
        if build["channel"] == "stable" and days and not old:
            out = datetime.date.fromisoformat(min(days))
            builds[number(build["cef_version"])] = (build["chromium_version"], out)
    if not builds:
        raise ValueError("no stable builds in CEF's list")
    return builds


def supported(versions):
    """Every build the crate has a release for, with that release."""
    found = {}
    # Newest release first: the first one for a build is the one to take.
    for release in versions["versions"]:
        ours, _, cef = release["num"].partition("+")
        if cef and "-" not in ours and not release["yanked"]:
            found.setdefault(number(cef), ours)
    if not found:
        raise ValueError("no releases in the crate's list")
    return found


def verdict(ours, builds, crate, today):
    """What to say, and whether somebody has to act."""
    newer = sorted(build for build in builds if build > ours)
    if not newer:
        return f"Harlo's browser is on the newest stable build, {dotted(ours)}.", False
    newest = newer[-1]
    chromium, out = builds[newest]
    said = [
        f"Harlo's browser is on {dotted(ours)}. The newest stable build is "
        f"{dotted(newest)} (Chromium {chromium}), out since {out}."
    ]
    ready = [build for build in newer if build in crate]
    if ready:
        said.append(
            f"Update to {dotted(ready[-1])}, with the cef crate {crate[ready[-1]]}: "
            "browser-helper/README.md says how."
        )
        return " ".join(said), True
    waited = today - builds[newer[0]][1]
    said.append(
        f"The cef crate supports none of the newer ones yet, after {waited.days} days."
    )
    return " ".join(said), waited > PATIENCE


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
            datetime.datetime.now(datetime.timezone.utc).date(),
        )
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"Couldn't compare the versions: {error!r}", file=sys.stderr)
        return 2
    print(said)
    return 1 if act else 0


if __name__ == "__main__":
    sys.exit(main())
