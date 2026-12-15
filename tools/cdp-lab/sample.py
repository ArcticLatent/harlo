#!/usr/bin/env python3
"""Sample one running Linux CDP lab, including its Chromium descendants."""

import argparse
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import time


helpers = runpy.run_path(str(Path(__file__).resolve().parents[1] / 'transcript-lab/memory.py'))


def ticks(root):
    totals = {}
    for proc in helpers['processes'](root):
        try:
            # Skip the parenthesized name, which can itself contain spaces.
            fields = (proc / 'stat').read_text().rsplit(') ', 1)[1].split()
            totals[proc.name] = int(fields[11]) + int(fields[12])
        except FileNotFoundError:
            continue
    return totals


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('pid', type=int, help='PID printed by run.sh')
    args = parser.parse_args()
    if (Path('/proc') / str(args.pid) / 'comm').read_text().strip() != 'harlo-cdp-lab':
        parser.error('expected a running harlo-cdp-lab PID')
    before = ticks(args.pid)
    start = time.monotonic()
    rows = []
    if shutil.which('nvidia-smi'):
        result = subprocess.run(['nvidia-smi', 'pmon', '-s', 'um', '-c', '5'],
                                capture_output=True, text=True, check=False)
        if not result.returncode:
            rows = result.stdout.splitlines()
    time.sleep(max(0, 4 - (time.monotonic() - start)))
    after = ticks(args.pid)
    seconds = time.monotonic() - start
    for row in rows:
        fields = row.split()
        if row.startswith('#') or (len(fields) > 1 and fields[1] in after):
            print(row)
    elapsed = sum(after[k] - before[k] for k in before.keys() & after.keys())
    percent = 100 * elapsed / os.sysconf('SC_CLK_TCK') / seconds
    print(f'CPU: {percent:.1f}% of one core over {seconds:.2f}s (surviving processes)')
    helpers['sample'](args.pid)


if __name__ == '__main__':
    main()
