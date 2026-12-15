#!/usr/bin/env python3
"""Prints compare.py's runs as a Markdown table: each figure's mean over the
rounds, with its lowest and highest.

    tools/parley-lab/summary.py target/parley-compare/runs.json
"""

import json
import statistics
import sys


def flat(value, path=""):
    if isinstance(value, dict):
        for key, inner in value.items():
            yield from flat(inner, f"{path}.{key}" if path else key)
    elif isinstance(value, (int, float)) and path != "round":
        yield path, value


with open(sys.argv[1]) as f:
    runs = json.load(f)
seen = {}
for run in runs:
    for path, value in flat(run):
        seen.setdefault(path, {}).setdefault(run["mode"], []).append(value)
print("| Figure | Native | Parley |\n| --- | ---: | ---: |")
for path, modes in seen.items():
    cells = [f"{statistics.fmean(v):.2f} ({min(v):.2f}–{max(v):.2f})" if (v := modes.get(m)) else "–"
             for m in ("native", "parley")]
    print(f"| {path} | {cells[0]} | {cells[1]} |")
