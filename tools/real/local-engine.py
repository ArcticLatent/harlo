#!/usr/bin/env python3
"""A real engine with a real model, set up through Harlo's server as Settings → Local models does.

    tools/real/local-engine.py ENGINE --keep DIR [--search TEXT] [--model ID] [--context N] [--stop-only]

ENGINE is ollama, llamacpp, vllm, strata, basalt or ninfer. On a private
server with scratch HOME and XDG folders in DIR (on a disk, not /tmp: an
engine and a model are gigabytes), it:

    1. has the server look at this computer, and says what suits it
    2. installs the engine's newest release from where it is published
    3. lists the models offered for it (for --search), and gets one: --model,
       else the smallest offered that fits
    4. serves it, and waits until the server answers
    5. finds the model in the server's model menu, and asks it a question in
       a session
    6. stops the model server, and checks that nothing of it is left running

The model servers get ports of their own, so one this computer already runs
is neither seen nor touched, and nothing in the real home folder is on the
server's PATH, so an engine installed there is not found either. DIR is kept, so a second run finds the engine
and the model there; remove it when done. --stop-only stops what an
interrupted run left running in DIR.
"""

import argparse
import importlib.util
import json
import os
import signal
import sys
import time
import urllib.parse
from pathlib import Path

TOOLS = Path(__file__).resolve().parent.parent


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


BENCH = load("cold_cache", TOOLS / "bench/cold-cache.py")


def free_ports():
    """Six ports in a row that nothing listens on; the first of them."""
    import socket
    for base in range(41000, 60000, 16):
        held = []
        try:
            for port in range(base, base + 6):
                s = socket.socket()
                s.bind(("127.0.0.1", port))
                held.append(s)
            return base
        except OSError:
            continue
        finally:
            for s in held:
                s.close()
    raise SystemExit("no free ports")


def state(server, engine):
    data = server.call("GET", "/harlo/local")["data"]
    return data, next(e for e in data["engines"] if e["id"] == engine)


def wait(server, engine, what, done, limit):
    """Polls the engine's state until `done(engine)`; prints each new step of its job."""
    said = None
    deadline = time.monotonic() + limit
    while time.monotonic() < deadline:
        _, now = state(server, engine)
        job = now.get("job")
        if job:
            line = f"{job['step']} {job.get('detail') or ''}".strip()
            if job.get("progress") is not None:
                line = f"{job['step']} {round(job['progress'] * 10) * 10}%"
            if line != said:
                print(f"    {line}", flush=True)
                said = line
        if now.get("error"):
            raise SystemExit(f"{what} failed: {now['error']}")
        if now["server"]["state"] == "failed":
            raise SystemExit(f"{what} failed: {now['server']['why']}")
        if done(now):
            return now
        time.sleep(1)
    raise SystemExit(f"{what} didn't finish in {limit} s")


def left_running(home):
    """The processes whose HOME is the scratch one, other than the Harlo server's own."""
    found = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            env = (entry / "environ").read_bytes().split(b"\0")
            line = (entry / "cmdline").read_bytes().replace(b"\0", b" ").decode(errors="replace")
        except OSError:
            continue
        if f"HOME={home}".encode() in env and "harlo-server serve" not in line and "harlo-server" not in line.split(" ")[0]:
            found.append((int(entry.name), line.strip()[:100]))
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("engine", choices=["ollama", "llamacpp", "vllm", "strata", "basalt", "ninfer"])
    parser.add_argument("--keep", required=True, help="the scratch folder, on a disk")
    parser.add_argument("--search", default="")
    parser.add_argument("--model")
    parser.add_argument("--context", type=int)
    parser.add_argument("--stop-only", action="store_true")
    args = parser.parse_args()
    keep = Path(args.keep).resolve()
    if str(keep).startswith("/tmp"):
        raise SystemExit("--keep is in /tmp, which is memory here: give a folder on a disk")
    if not BENCH.SERVER.exists():
        raise SystemExit(f"no harlo-server at {BENCH.SERVER}: cargo build -p harlo-server")
    home = keep / "home"
    if args.stop_only:
        for pid, line in left_running(home):
            print(f"stopping {pid}: {line}")
            os.kill(pid, signal.SIGTERM)
        return

    ports = free_ports()
    # Nothing of the real home is on the server's PATH: an engine installed there would be taken for
    # one on this computer, and run from the scratch folders.
    real_home = os.path.expanduser("~")
    path = ":".join(entry for entry in os.environ["PATH"].split(":")
                    if entry and not os.path.realpath(entry).startswith(real_home + "/"))
    server = BENCH.Server(keep=keep, env={"HARLO_MODEL_SOURCES": None, "HARLO_LOCAL_PORT_BASE": str(ports),
                                          "PATH": path})
    engine = args.engine
    failed = True
    try:
        server.call("POST", "/harlo/local/look", {})
        deadline = time.monotonic() + 60
        while True:
            data, now = state(server, engine)
            if data.get("computer") and (now.get("latest") or now.get("latestError") or now.get("installed") or not now["suits"]):
                break
            if time.monotonic() > deadline:
                raise SystemExit("the server never told of its computer")
            time.sleep(0.5)
        computer = data["computer"]
        print(f"computer: {computer['graphics']} · {computer['memory']} · {computer.get('disk')}")
        for each in data["engines"]:
            print(f"  {each['name']:10} {'suits' if each['suits'] else 'no'}  {each['why']}")
        if not now["suits"]:
            raise SystemExit(f"{now['name']} doesn't suit this computer: {now['why']}")

        if now.get("installed"):
            print(f"{now['name']} is installed: {now['installed']['version']}")
        else:
            if now.get("latestError"):
                raise SystemExit(f"no release: {now['latestError']}")
            print(f"installing {now['name']} {now['latest']['version']}")
            started = time.monotonic()
            server.call("POST", "/harlo/local/install", {"engine": engine})
            now = wait(server, engine, "the install", lambda e: not e.get("job") and e.get("installed"), 3600)
            print(f"installed {now['installed']['version']} in {time.monotonic() - started:.0f} s")

        if args.context is not None:
            server.call("POST", "/harlo/local/context", {"engine": engine, "context": args.context})
        query = urllib.parse.urlencode({"engine": engine, "search": args.search})
        offers = server.call("GET", f"/harlo/local/models?{query}")["data"]
        print(f"offered{' for ' + repr(args.search) if args.search else ''}:")
        for offer in offers[:12]:
            print(f"  {offer['id']:50} {offer['about']}  [{offer['state']}]{'' if offer['fits'] else '  (does not fit)'}")
        fitting = [o for o in offers if o["fits"]]
        if args.model:
            chosen = next((o for o in offers if o["id"] == args.model), None)
            if chosen is None:
                raise SystemExit(f"{args.model} isn't offered")
        elif fitting:
            # Strata's are listed lightest first; the others' sizes are in what each says of itself.
            chosen = fitting[0] if engine == "strata" else fitting[-1]
        else:
            raise SystemExit("nothing offered fits")
        print(f"model: {chosen['id']}")

        started = time.monotonic()
        if chosen["state"] == "none" and engine != "strata":
            started = time.monotonic()
            # Ollama gets models through its own server, which getting one starts.
            was = state(server, engine)[1]["server"]["state"]
            server.call("POST", "/harlo/local/get", {"engine": engine, "model": chosen["id"]})
            wait(server, engine, "the download", lambda e: not e.get("job"), 7200)
            print(f"downloaded in {time.monotonic() - started:.0f} s (its server was {was})")
        elif engine == "ollama":
            server.call("POST", "/harlo/local/server", {"engine": engine, "on": True})

        if engine != "ollama":
            started = time.monotonic()
            server.call("POST", "/harlo/local/serve", {"engine": engine, "model": chosen["id"]})
        now = wait(server, engine, "the start", lambda e: not e.get("job") and e["server"]["state"] == "ready", 1800)
        print(f"serving at {now['server']['address']} after {time.monotonic() - started:.0f} s: {now['server']['models']}")

        project = server.project()
        query = urllib.parse.urlencode({"directory": str(project)})
        deadline = time.monotonic() + 30
        while True:
            menu = [m for m in server.call("GET", f"/api/model?{query}")["data"] or [] if m.get("providerID") == engine]
            if menu or time.monotonic() > deadline:
                break
            time.sleep(0.5)
        if not menu:
            raise SystemExit("the served model isn't in the model menu")
        for model in menu:
            print(f"in the model menu: {engine}/{model['id']} ({model.get('name')})")
        served = now["server"]["models"]
        entry = next((m for m in menu if m["id"] in served), menu[0])
        if engine == "ollama":
            entry = next((m for m in menu if chosen["id"].split(":")[0].split("/")[-1].lower() in m["id"].lower()), entry)
        server.configure({"model": f"{engine}/{entry['id']}",
                          "permissions": [{"action": "*", "resource": "*", "effect": "deny"}]})
        session = server.call("POST", "/api/session", {"location": {"directory": str(project)}})["data"]["id"]
        started = time.monotonic()
        history = BENCH.turn(server, session, "What is 17 + 25? Answer with the number only.", 600)
        said = " ".join(part.get("text", "") for message in history if message.get("type") == "assistant"
                        for part in message.get("content", []) if part.get("type") == "text").strip()
        print(f"the session's answer after {time.monotonic() - started:.0f} s: {said[:200]!r}")
        if "42" not in said:
            raise SystemExit("the model's answer isn't 42")

        server.call("POST", "/harlo/local/server", {"engine": engine, "on": False})
        wait(server, engine, "the stop", lambda e: not e.get("job") and e["server"]["state"] == "stopped", 120)
        time.sleep(1)
        left = left_running(home)
        if left:
            raise SystemExit(f"still running after the stop: {left}")
        menu = [m for m in server.call("GET", f"/api/model?{query}")["data"] or [] if m.get("providerID") == engine]
        if menu:
            raise SystemExit("its models are still in the model menu after the stop")
        print("stopped: nothing of it is left running, and its models left the model menu")
        failed = False
    finally:
        if failed:
            try:
                server.call("POST", "/harlo/local/cancel", {"engine": engine})
                server.call("POST", "/harlo/local/server", {"engine": engine, "on": False})
                time.sleep(3)
            except Exception:
                pass
            for pid, line in left_running(home):
                print(f"stopping {pid}: {line}", file=sys.stderr)
                try:
                    os.kill(pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
        server.close()
    print("ok")


if __name__ == "__main__":
    main()
