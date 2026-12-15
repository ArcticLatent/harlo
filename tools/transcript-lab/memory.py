#!/usr/bin/env python3
"""Run the Linux transcript lab and sample the whole WebKit process tree."""

import argparse
import ctypes
import os
from pathlib import Path
import subprocess


def compact():
    # Process-local, inherited across exec and by WebKit's helper processes.
    # Never change the host's transparent_hugepage policy or graphics settings.
    pr_set_thp_disable = 41  # linux/prctl.h
    prctl = ctypes.CDLL(None, use_errno=True).prctl
    if prctl(pr_set_thp_disable, *(ctypes.c_ulong(v) for v in (1, 0, 0, 0))):
        err = ctypes.get_errno()
        raise OSError(err, os.strerror(err))
    os.environ["MALLOC_TRIM_THRESHOLD_"] = "65536"


def processes(pid):
    root = Path("/proc") / str(pid)
    yield root
    # Children can be spawned by any thread, not just the thread group leader.
    for children in root.glob("task/*/children"):
        try:
            pids = children.read_text().split()
        except FileNotFoundError:  # The spawning thread exited.
            continue
        for child in pids:
            yield from processes(child)


def sample(pid):
    fields = ("Pss", "Pss_Anon", "Pss_File", "Pss_Shmem", "AnonHugePages")
    print(f'{"MiB":>24}', *(f"{field:>13}" for field in fields))
    totals = [0] * len(fields)
    for proc in processes(pid):
        name = (proc / "comm").read_text().strip()
        lines = (proc / "smaps_rollup").read_text().splitlines()
        stats = {k: int(v) for k, v, *_ in map(str.split, lines) if k.endswith(":")}
        values = [stats[field + ":"] for field in fields]
        totals = [a + b for a, b in zip(totals, values)]
        print(f"{proc.name:>8} {name:<15}", *(f"{v / 1024:13.1f}" for v in values))
    print(f'{"Total":>24}', *(f"{v / 1024:13.1f}" for v in totals), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="path to harlo-transcript-lab")
    parser.add_argument("--shell-only", action="store_true", help="omit the browser")
    parser.add_argument("--compact", action="store_true", help="test small pages and earlier heap trimming")
    parser.add_argument("--keep-open", action="store_true", help="leave the lab open after sampling")
    args = parser.parse_args()
    if args.compact:
        compact()
    command = [args.binary.resolve(strict=True)]
    if args.shell_only:
        command.append("--shell-only")
    with subprocess.Popen(command) as lab:
        try:
            try:
                lab.wait(timeout=5)
            except subprocess.TimeoutExpired:
                sample(lab.pid)
            else:
                raise SystemExit(f"Lab exited before sampling (status {lab.returncode})")
            if args.keep_open:
                return lab.wait()
        finally:
            if lab.poll() is None:
                lab.terminate()


if __name__ == "__main__":
    raise SystemExit(main())
