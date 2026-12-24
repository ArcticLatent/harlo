"""In the container: runs one task on Harlo's server through its API.

    drive.py MODEL INSTRUCTION-FILE LOG-FOLDER EXPERIMENTAL

The server runs with its defaults, apart from the model. The session is in
Unattended mode, as the person would pick it in the window's shield menu.
On a `claude-agent` model the server is connected to the Claude Code in the
container, as Settings does it, and runs the session through that.
"""
import base64
import json
import os
import secrets
import sqlite3
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

PORT, PASSWORD = 41999, secrets.token_hex(16)
HOME = Path.home()
PRIVATE = Path(__file__).resolve().parent


def call(method, path, body=None):
    auth = base64.b64encode(f"harlo:{PASSWORD}".encode()).decode()
    request = urllib.request.Request(
        f"http://127.0.0.1:{PORT}{path}", method=method, data=None if body is None else json.dumps(body).encode(),
        headers={"Authorization": f"Basic {auth}", "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as response:
        raw = response.read()
    return json.loads(raw) if raw else None


def start(log, extra):
    dead = "http://127.0.0.1:9"
    env = {**os.environ, **extra, "HARLO_SERVER_PASSWORD": PASSWORD, "HARLO_RELAY": dead, "HARLO_MODEL_SOURCES": dead,
           "HARLO_UPDATE_MANIFEST_URL": dead, "HARLO_UPDATE_CHANGELOG_URL": dead,
           "XDG_DATA_HOME": str(PRIVATE / "data")}
    server = subprocess.Popen(["harlo-server", "serve", "--hostname", "127.0.0.1", "--port", str(PORT)],
                              cwd=HOME, env=env, stdout=log, stderr=log, stdin=subprocess.DEVNULL)
    for _ in range(200):
        try:
            call("GET", "/api/info")
            return server
        except (urllib.error.URLError, ConnectionError):
            time.sleep(0.05)
    raise SystemExit("harlo-server didn't start")


def stop(server):
    server.terminate()
    server.wait()


def sign_in_to_chatgpt():
    auth = PRIVATE / "auth.json"
    c = sqlite3.connect(PRIVATE / "data/harlo/server.db")
    c.execute("insert into credential (id, integration, label, active, value, created) values (?, ?, ?, 1, ?, ?)",
              ("cred_bench", "openai", "ChatGPT", auth.read_text(), int(time.time() * 1000)))
    c.commit()
    c.close()
    auth.unlink()


def claude_code(logs, family, version):
    """The environment Claude Code gets, as Harbor's own adapter for it sets it, and a stand-in that starts it.

    Claude Code lists its models to Harlo by family, "opus", and picks the
    version itself; it is told which.

    Claude Code keeps no record of a request that only names a session, so
    the stand-in copies the answer to such a one, with its count, to the logs.
    """
    auth, side, program = PRIVATE / "auth.json", logs / "side", PRIVATE / "claude"
    token = json.loads(auth.read_text())["token"]
    auth.unlink()
    side.mkdir()
    program.write_text(
        '#!/bin/sh\ncase " $* " in\n'
        f'*" --no-session-persistence "*) "$HOME/.local/bin/claude" "$@" | tee "{side}/$$.json" ;;\n'
        '*) exec "$HOME/.local/bin/claude" "$@" ;;\nesac\n')
    program.chmod(0o755)
    return {"HARLO_CLAUDE_PATH": str(program), "CLAUDE_CODE_OAUTH_TOKEN": token,
            "CLAUDE_CONFIG_DIR": str(logs / "sessions"), "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "IS_SANDBOX": "1",
            f"ANTHROPIC_DEFAULT_{family.upper()}_MODEL": version}


def connect_claude(model):
    """Connects Claude Agent and waits until its models are there."""
    call("POST", "/api/integration/claude-agent/connect/external", {"methodID": "claude-login"})
    where = urllib.parse.urlencode({"location[directory]": os.getcwd()})
    for _ in range(120):
        listed = [m["id"] for m in call("GET", f"/api/model?{where}")["data"] if m["providerID"] == "claude-agent"]
        if model in listed:
            return
        time.sleep(0.5)
    raise SystemExit(f"Claude Code didn't list {model}: {listed}")


def main():
    model, instruction, logs = sys.argv[1], Path(sys.argv[2]).read_text(), Path(sys.argv[3])
    logs.mkdir(parents=True, exist_ok=True)
    provider, _, name = model.partition("/")
    family = None
    if provider == "claude-agent":  # "claude-agent/claude-opus-5-5#medium" is Harlo's "claude-agent/opus#medium"
        version, _, effort = name.partition("#")
        family = version.split("-")[1]
        model = f"{provider}/{family}#{effort}"
    (HOME / ".config/harlo").mkdir(parents=True, exist_ok=True)
    (HOME / ".config/harlo/harlo.json").write_text(json.dumps({
        "model": model,
        "experimental": {k: v == "true" for k, v in (pair.split("=") for pair in sys.argv[4].split(",") if pair)}}))
    with open(logs / "server.log", "a") as log:
        if family:
            server = start(log, claude_code(logs, family, version))
        else:
            stop(start(log, {}))  # makes the database
            sign_in_to_chatgpt()
            server = start(log, {})
        try:
            if family:
                connect_claude(family)
            session = call("POST", "/api/session", {"location": {"directory": os.getcwd()}})["data"]["id"]
            call("PATCH", f"/api/session/{session}",
                 {"permissions": [{"action": "unattended", "resource": "*", "effect": "allow"}]})
            began = time.time()
            call("POST", f"/api/session/{session}/prompt", {"text": instruction, "delivery": "queue"})
            asked = []
            while True:
                for ask in call("GET", f"/api/session/{session}/permission")["data"]:
                    asked.append(ask)
                    call("POST", f"/api/session/{session}/permission/{ask['id']}/reply", {"decision": "once"})
                for form in call("GET", f"/api/session/{session}/form")["data"]:
                    asked.append(form)  # nobody is there to answer
                    call("DELETE", f"/api/session/{session}/form/{form['id']}")
                history = call("GET", f"/api/session/{session}/message")["data"]
                if any(m.get("type") == "idle" for m in history) and session not in call("GET", "/api/session/active")["data"]:
                    break
                time.sleep(1)
            sessions = [s for s in call("GET", "/api/session")["data"]]
            told = {s["id"]: call("GET", f"/api/session/{s['id']}/message")["data"] for s in sessions}
            (logs / "sessions.json").write_text(json.dumps(
                {"model": model, "main": session, "seconds": time.time() - began, "asked": asked,
                 "sessions": sessions, "messages": told}, indent=1))
            errors = [m["error"] for m in history if m.get("type") == "assistant" and m.get("error")]
            last = [p.get("text", "") for m in history if m.get("type") == "assistant"
                    for p in m.get("content", []) if p.get("type") == "text"]
            print(last[-1] if last else "(no answer)")
            if errors and not last:
                raise SystemExit(f"the run failed: {json.dumps(errors[-1])[:500]}")
        finally:
            stop(server)


main()
