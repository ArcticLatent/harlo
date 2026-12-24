#!/usr/bin/env python3
"""Runs one coding task with four agents in Harbor's containers, and counts their tokens.

    tools/bench/harbor/run.py [--reps 3] [--agents harlo,codex,opencode,claude] [--effort medium]
    tools/bench/harbor/run.py --report FOLDER

The task is in `task/`: a feature for a real Python library, with checks the
agents don't see. Each run has a container of its own; the agents of one
repetition run side by side, the repetitions one after another.

Needs Harbor (`--harbor`, by default ~/scratch/harbor/venv/bin/harbor), Podman
with podman-compose, and a `harlo-server` that runs on Debian 12
(HARLO_SERVER_BIN). The agent `harlo-claude` is Harlo on a Claude model, which
it runs through Claude Code, to set beside `claude`. `--second FILE` with the agent `harlo2` runs another build
of it beside the first, to compare the two. Results go to ~/scratch/harbor/jobs, outside this repository.

The agents use the accounts signed in on this computer. A container gets a
copy of the access token alone, never the refresh token, so it can use a
sign-in but not renew it, which would sign the owner out. The copies are in
memory (/dev/shm) and are deleted when a repetition ends. Harlo's comes from
the benchmark's own sign-in (`--plan`, see tools/bench/cold-cache.py).
"""
import argparse
import datetime
import importlib.util
import json
import os
import shutil
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import usage  # noqa: E402

HOME = Path.home()
MODEL, CLAUDE_MODEL = "gpt-6.2-sol", "claude-opus-5-5"
NAMES = {"harlo": "Harlo", "harlo2": "Harlo, the other build", "codex": "Codex", "opencode": "OpenCode", "claude": "Claude Code",
         "harlo-claude": "Harlo on Claude"}
NEEDED = 12 * 60  # seconds a sign-in must still be good for; a run takes about five minutes


def left(at):
    return at / 1000 - time.time()


def plan_token(folder):
    """The benchmark's own sign-in for Harlo; its server renews it when it is about to run out."""
    spec = importlib.util.spec_from_file_location("cold_cache", HERE.parent / "cold-cache.py")
    cold = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(cold)
    database = Path(folder) / "data/harlo/server.db"

    def read():
        with sqlite3.connect(database) as c:
            [(value,)] = c.execute("select value from credential where integration = 'openai'").fetchall()
        return json.loads(value)
    if left(read()["expires"]) < NEEDED:
        with sqlite3.connect(database) as c:  # told that it ran out, the server renews it within a minute
            c.execute("update credential set value = ? where integration = 'openai'",
                      (json.dumps({**read(), "expires": 1}),))
        server = cold.Server(keep=folder)
        try:
            for _ in range(100):
                if left(read()["expires"]) > NEEDED:
                    break
                time.sleep(1)
        finally:
            server.close()
    return read()


def sign_ins(agents, folder, plan):
    """Writes each agent's copy into `folder`; returns the environment that names them."""
    env = {}

    def keep(name, value):
        path = Path(folder) / f"{name}.json"
        path.touch(mode=0o600)
        path.write_text(json.dumps(value))
        return str(path)

    def fresh(name, seconds):
        if seconds < NEEDED:
            raise SystemExit(f"{NAMES[name]}'s sign-in has {seconds / 60:.0f} minutes left: too few for a run")
    if {"harlo", "harlo2"} & set(agents):
        value = plan_token(plan)
        fresh("harlo", left(value["expires"]))
        env["HARLO_BENCH_HARLO_AUTH"] = keep("harlo", {**value, "refresh": ""})
    if "opencode" in agents:
        said = subprocess.run([str(HOME / ".opencode/bin/opencode"), "auth", "export", "openai"],
                              capture_output=True, text=True, timeout=60)
        exported = json.loads(said.stdout)
        for one in exported:
            fresh("opencode", left(one["value"]["expires"]))
            one["value"]["refresh"] = "none"
        env["HARLO_BENCH_OPENCODE_AUTH"] = keep("opencode", exported)
    if "codex" in agents:
        value = json.loads((HOME / ".codex/auth.json").read_text())
        value["tokens"]["refresh_token"] = "none"
        env["CODEX_AUTH_JSON_PATH"] = keep("codex", value)
    if {"claude", "harlo-claude"} & set(agents):
        value = json.loads((HOME / ".claude/.credentials.json").read_text())["claudeAiOauth"]
        fresh("claude", left(value["expiresAt"]))
        env["CLAUDE_CODE_OAUTH_TOKEN"], env["CLAUDE_FORCE_OAUTH"] = value["accessToken"], "1"
        env["HARLO_BENCH_CLAUDE_AUTH"] = keep("claude", {"token": value["accessToken"]})
    return env


def command(agent, args, folder, name):
    mine = args.second_experimental if agent == "harlo2" else args.experimental
    said = {
        "harlo": ["-a", "agents:Harlo", "-m", f"openai/{MODEL}", "--ak", f"reasoning_effort={args.effort}",
                  "--ak", f"experimental={json.dumps(mine)}", "--ak", f"rules={json.dumps(args.rules)}"],
        "opencode": ["-a", "agents:OpenCodePlan", "-m", f"openai/{MODEL}", "--ak", f"reasoning_effort={args.effort}",
                     "--ak", f"version={args.opencode}"],
        "codex": ["-a", "codex", "-m", f"openai/{MODEL}", "--ak", f"reasoning_effort={args.effort}",
                  "--ak", f"version={args.codex}"],
        "claude": ["-a", "claude-code", "-m", f"anthropic/{CLAUDE_MODEL}", "--ak", f"reasoning_effort={args.effort}",
                   "--ak", f"version={args.claude}"],
        "harlo-claude": ["-a", "agents:HarloClaude", "-m", f"claude-agent/{CLAUDE_MODEL}", "--ak",
                         f"reasoning_effort={args.effort}", "--ak", f"claude={args.claude}",
                         "--ak", f"experimental={json.dumps(args.experimental)}"],
    }[agent.removesuffix("2")]
    return [args.harbor, "run", "-p", str(HERE / "task"), "-e", "agents:Podman", "-o", str(folder), "--job-name", name,
            "-k", "1", "-n", "1", "-r", "0", "--skip-credential-checks", "-y", "-q", *said]


def repetition(number, args, folder):
    secrets = tempfile.mkdtemp(prefix="harlo-bench.", dir="/dev/shm")
    try:
        tokens = sign_ins(args.agents, secrets, args.plan)
        env = {k: v for k, v in os.environ.items() if not k.endswith("_API_KEY")}
        env.update(tokens, PYTHONPATH=str(HERE), PYTHONDONTWRITEBYTECODE="1",
                   PODMAN_COMPOSE_WARNING_LOGS="false",  # Harbor would read the notice as output
                   HARLO_BENCH_SERVER=str(args.server))
        running = []
        for agent in args.agents:
            name = f"{agent}-{number}"
            log = open(folder / f"{name}.log", "w")
            mine = {**env, "HARLO_BENCH_SERVER": str(args.second)} if agent == "harlo2" else env
            running.append((name, subprocess.Popen(command(agent, args, folder, name), env=mine, cwd=folder,
                                                   stdout=log, stderr=log, stdin=subprocess.DEVNULL)))
        for name, process in running:
            print(f"{name}: exit {process.wait()}", flush=True)
    finally:
        shutil.rmtree(secrets, ignore_errors=True)


def read(folder):
    """One row for each run that has a result."""
    rows = []
    for path in sorted(Path(folder).glob("*-*/*/result.json")):
        result = json.loads(path.read_text())
        agent, number = path.parent.parent.name.rsplit("-", 1)
        row = {"agent": agent, "rep": int(number), "folder": str(path.parent)}
        row["checks"] = ((result.get("verifier_result") or {}).get("rewards")) or {}
        row["error"] = (result.get("exception_info") or {}).get("exception_type")
        when = result.get("agent_execution") or {}
        if when.get("finished_at"):
            row["seconds"] = (datetime.datetime.fromisoformat(when["finished_at"])
                              - datetime.datetime.fromisoformat(when["started_at"])).total_seconds()
        try:
            row["requests"] = usage.READERS[agent.removesuffix("2")](path.parent / "agent")
            row.update(usage.total(row["requests"]))
        except (OSError, ValueError, KeyError) as why:
            row["error"] = f"{row['error'] or ''} no usage: {type(why).__name__} {why}".strip()
        rows.append(row)
    return rows


def report(folder):
    rows = read(folder)
    print("| agent | run | passed | requests | input, all | from cache | written to cache | input at full price | output | of it reasoning | time | at API prices |")
    print("|---|---|---|---|---|---|---|---|---|---|---|---|")

    def show(label, rep, passed, r):
        print(f"| {label} | {rep} | {passed} | {r['requests']:.0f} | {r['prompt']:,.0f} | {r['read']:,.0f} | {r['write']:,.0f} "
              f"| {r['fresh']:,.0f} | {r['output']:,.0f} | {r['reasoning']:,.0f} | {r['seconds'] / 60:.1f} min | ${r['dollars']:.3f} |")
    for agent, label in NAMES.items():
        mine = [r for r in rows if r["agent"] == agent]
        for r in mine:
            if "prompt" not in r:
                print(f"| {label} | {r['rep']} | {r['error']} |")
                continue
            missed = [k for k, v in r["checks"].items() if not v and k != "reward"]
            show(label, r["rep"], "yes" if r["checks"].get("reward") else f"no: {', '.join(missed) or r['error']}", r)
        whole = [r for r in mine if "prompt" in r and "seconds" in r]
        if len(whole) > 1:
            keys = ("requests", "prompt", "read", "write", "fresh", "output", "reasoning", "seconds", "dollars")
            show(f"**{label}**", "mean", f"{sum(bool(r['checks'].get('reward')) for r in whole)}/{len(whole)}",
                 {k: statistics.mean(r[k] for r in whole) for k in keys})


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--first", type=int, default=1, help="the first repetition's number")
    parser.add_argument("--agents", type=lambda s: s.split(","), default=["harlo", "codex", "opencode", "claude"])
    parser.add_argument("--effort", default="medium")
    parser.add_argument("--name", default=datetime.datetime.now().strftime("%Y-%m-%d-%H%M"))
    parser.add_argument("--plan", default=str(HOME / "scratch/harlo-plan"))
    parser.add_argument("--server", default=os.environ.get("HARLO_SERVER_BIN"))
    parser.add_argument("--second", help="another harlo-server, run as the agent harlo2")
    parser.add_argument("--experimental", default="", metavar="KEY=true,…", help="Harlo's experimental settings")
    parser.add_argument("--second-experimental", default="", metavar="KEY=true,…", help="the same for harlo2")
    parser.add_argument("--rules", action="store_true", help="give Harlo's copy of the project an AGENTS.md")
    parser.add_argument("--harbor", default=str(HOME / "scratch/harbor/venv/bin/harbor"))
    parser.add_argument("--codex", default="0.179.0")
    parser.add_argument("--opencode", default="2.6.7")
    parser.add_argument("--claude", default="2.1.358")
    parser.add_argument("--report", metavar="FOLDER")
    args = parser.parse_args()
    if args.report:
        return report(args.report)
    for agent, option, server in (("harlo", "--server", args.server), ("harlo-claude", "--server", args.server),
                                  ("harlo2", "--second", args.second)):
        if agent in args.agents and not (server and Path(server).is_file()):
            raise SystemExit(f"{option} FILE: a harlo-server that runs on Debian 12")
    folder = HOME / "scratch/harbor/jobs" / args.name
    folder.mkdir(parents=True, exist_ok=True)
    for number in range(args.first, args.first + args.reps):
        repetition(number, args, folder)
    print(folder)
    report(folder)


if __name__ == "__main__":
    main()
