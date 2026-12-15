#!/usr/bin/env python3
"""Counts what the window asks its server for, against a private sandbox.

    tools/count-requests.py [--show] [--trace]

It opens Harlo (target/mcp/debug/harlo, see tools/gui-drive.py) through a
proxy that writes each request down, then does what people do most: sends a
first prompt, sends a second one, opens another session and comes back. Every
step prints its requests that were made more than once; --show prints all, and
--trace also prints them in order, between the live events they follow.
"""

import collections
import json
import os
import re
import select
import socket
import subprocess
import sys
import threading
import time
import urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "verify"), os.path.join(HERE, "verify", "scenarios")]
sys.dont_write_bytecode = True

import driver  # noqa: E402
from _common import COMPOSER_NEW, open_project_session, send  # noqa: E402

EVENT = re.compile(rb'^data: ?\{.*?"type":"([a-z0-9_.-]+)"', re.M)
LINE = re.compile(rb"(GET|POST|PUT|PATCH|DELETE) (/[^ \r\n]*) HTTP/1\.1\r\n")


class Proxy:
    """Passes bytes on as they are and keeps the request lines."""

    def __init__(self, port):
        self.to, self.seen, self.trace, self.start = port, [], [], time.time()
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.port = self.listener.getsockname()[1]
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        while True:
            near, _ = self.listener.accept()
            far = socket.create_connection(("127.0.0.1", self.to))
            threading.Thread(target=self.pump, args=(near, far), daemon=True).start()

    def note(self, line):
        self.trace.append(f"  {(time.time() - self.start) * 1000:7.0f} {line}")

    def pump(self, near, far):
        try:
            while True:
                for ready in select.select([near, far], [], [])[0]:
                    data = ready.recv(65536)
                    if not data:
                        return
                    if ready is near:
                        for method, path in LINE.findall(data):
                            self.seen.append(f"{method.decode()} {path.decode()}")
                            self.note(self.seen[-1])
                    else:
                        for event in EVENT.findall(data):
                            self.note("      " + event.decode())
                    (far if ready is near else near).sendall(data)
        except OSError:
            pass
        finally:
            near.close()
            far.close()


def main():
    show = "--show" in sys.argv
    values = dict(line.split("=", 1) for line in subprocess.run(
        [f"{HERE}/sandbox.sh"], capture_output=True, text=True, check=True).stdout.split() if "=" in line)
    url = urllib.parse.urlsplit(values["URL"])
    proxy = Proxy(url.port)
    attach = {"dir": values["DIR"], "url": f"http://127.0.0.1:{proxy.port}",
              "password": values["PASSWORD"], "project": values["PROJECT"]}
    os.environ["HARLO_GUI_ATTACH"] = json.dumps(attach)

    def step(name, act):
        proxy.seen.clear()
        proxy.trace.clear()
        proxy.start = time.time()
        act()
        time.sleep(2.5)
        counts = collections.Counter(re.sub(r"(ses|msg)_\w+", r"\1", line) for line in proxy.seen)
        print(f"{name}: {sum(counts.values())} requests", flush=True)
        for line, n in sorted(counts.items(), key=lambda item: (-item[1], item[0])):
            if n > 1 or show:
                print(f"  {n}× {line}", flush=True)
        if "--trace" in sys.argv:
            print("\n".join(proxy.trace), flush=True)

    try:
        with driver.Harlo("requests", "/tmp/harlo-requests-shots") as h:
            def first():
                send(h, "say first answer", COMPOSER_NEW)
                h.wait_says("first answer", timeout=30)

            def second():
                send(h, "say second answer")
                h.wait_says("second answer", timeout=30)

            step("first prompt", first)
            step("second prompt", second)
            step("another session", lambda: open_project_session(h, title="Other"))
            step("back", lambda: h.click("say first answer", role=None, where=lambda e: e.x < 340))
    finally:
        subprocess.run([f"{HERE}/sandbox.sh", "stop", values["DIR"]], check=False)


if __name__ == "__main__":
    main()
