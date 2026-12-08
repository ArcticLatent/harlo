#!/usr/bin/env python3
"""The simulators the iPhone scripts run on: Harlo's own, never a person's.

    tools/ios/sim.py runs quick|full     the UI tests' runs, a line each:
                                         name udid look text-size device
    tools/ios/sim.py one pro|max|small   that phone's udid, and its name
    tools/ios/sim.py remove              deletes Harlo's simulators

Each is a simulator named "harlo-test <run or kind>", made on the newest
iOS installed from the matching iPhone, so what a person has open in their
own simulators is never touched, and every run has a phone to itself: they
go side by side. A simulator made for an older iOS is replaced.
"""
import json
import re
import subprocess
import sys

PREFIX = "harlo-test "
LARGE_TEXT = "UICTContentSizeCategoryAccessibilityL"
# A run: its name, its phone, its colour mode and its text size. One colour
# mode is enough for the tests.
RUNS = [
    ("pro-light", "pro", "light", ""),
    ("small-light", "small", "light", ""),
    ("max-light", "max", "light", ""),
    ("pro-light-largetext", "pro", "light", LARGE_TEXT),
]
SETS = {"quick": ["pro-light"], "full": [name for name, *_ in RUNS]}
KINDS = {
    "pro": [r"^iPhone \d+ Pro$"],
    "max": [r"Pro Max$"],
    "small": [r"iPhone SE", r"mini$", r"^iPhone \d+e$", r"^iPhone \d+$"],
}


def simctl(*args):
    """What `xcrun simctl` prints for `args`."""
    return subprocess.run(
        ["xcrun", "simctl", *args], check=True, capture_output=True, text=True
    ).stdout


def version(runtime):
    """The iOS version in a runtime's identifier, as numbers."""
    return [int(n) for n in re.findall(r"\d+", runtime.split("iOS")[-1])][:2]


def newest():
    """The newest iOS installed, and its iPhones as (runtime, device).

    One version can come as two runtimes, the folding iPhone Duo in its
    own, which is left out while there are others.
    """
    devices = json.loads(simctl("list", "devices", "available", "-j"))["devices"]
    phones = [
        (runtime, device)
        for runtime, listed in devices.items()
        if "iOS" in runtime
        for device in listed
        if device["name"].startswith("iPhone")
    ]
    if not phones:
        sys.exit("No iPhone simulator is installed.")
    top = max(version(runtime) for runtime, _ in phones)
    phones = [(r, d) for r, d in phones if version(r) == top]
    return top, [p for p in phones if "Duo" not in p[1]["name"]] or phones


def own():
    """Harlo's simulators, by name, as (runtime, device)."""
    devices = json.loads(simctl("list", "devices", "-j"))["devices"]
    return {
        device["name"]: (runtime, device)
        for runtime, listed in devices.items()
        for device in listed
        if device["name"].startswith(PREFIX)
    }


def phone(kind, label, made):
    """Harlo's simulator `label` of `kind`, made when it isn't there.

    Gives its udid and the name of the iPhone it is.
    """
    _, phones = newest()
    model = next(
        (
            p
            for pattern in KINDS[kind]
            for p in phones
            if re.search(pattern, p[1]["name"])
        ),
        phones[0],
    )
    runtime, device = model
    name = PREFIX + label
    have = made.get(name)
    if have and have[0] == runtime and have[1].get("isAvailable", True):
        return have[1]["udid"], device["name"]
    if have:
        simctl("delete", have[1]["udid"])
    udid = simctl("create", name, device["deviceTypeIdentifier"], runtime).strip()
    made[name] = (runtime, {"udid": udid, "name": name})
    return udid, device["name"]


def main():
    args = sys.argv[1:]
    if args[:1] == ["remove"] and len(args) == 1:
        for _, device in own().values():
            simctl("delete", device["udid"])
        return
    if args[:1] == ["one"] and len(args) == 2 and args[1] in KINDS:
        udid, name = phone(args[1], args[1], own())
        print(udid, name.replace(" ", "_"))
        return
    if args[:1] == ["runs"] and len(args) == 2 and args[1] in SETS:
        made = own()
        for name, kind, look, size in RUNS:
            if name in SETS[args[1]]:
                udid, device = phone(kind, name, made)
                print(name, udid, look, size or "-", device.replace(" ", "_"))
        return
    sys.exit(__doc__)


if __name__ == "__main__":
    main()
