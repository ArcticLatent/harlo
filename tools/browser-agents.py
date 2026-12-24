#!/usr/bin/env python3
"""Drives an agent in the browser's panel, in the real window.

    tools/browser-agents.py [--out DIR] [--scale 1.5] [--claude]

A scripted model calls the browser's tools through the sandbox's server, the
window asks about each site, and Chromium does what's asked on pages of this
script's own. It runs like tools/browser-panel.py, which says what it needs,
and touches nothing of the user's.

With --claude the chats are Claude Code's: a stand-in speaks its protocol, so
no sign-in is needed, and calls the same tools through Harlo's tool server. It
also checks that what the person points at on a page reaches Claude Code.
"""

import argparse
import base64
import http.server
import importlib.util
import json
import os
import struct
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.dont_write_bytecode = True
found = importlib.util.spec_from_file_location("panel", os.path.join(HERE, "browser-panel.py"))
panel = importlib.util.module_from_spec(found)
found.loader.exec_module(panel)
from _common import close_sheet, composer, open_project_session, settings  # noqa: E402

ok = panel.ok
ALLOW, REFUSE = "Allow for this chat", "Don't allow"

SHOP = """<!doctype html><meta charset=utf-8><title>Shop</title>
<style>body { font: 16px sans-serif; margin: 20px } #cover { position: fixed; inset: 0; background: #0008 }
 input, select, button { font: inherit; margin: 4px } #far { margin-top: 1600px }</style>
<h1>Fresh fruit</h1>
<p>Pick some of <a href=/about>our apples</a> today.</p>
<form onsubmit="event.preventDefault(); say('sent')">
 <label>Name <input id=name></label>
 <label>Notes <textarea id=notes></textarea></label>
 <label>Kind <select id=kind onchange="say('chose ' + value)"><option>Red<option>Green<option disabled>Blue</select></label>
 <label>Day <input id=day type=date onchange="say('day ' + value)"></label>
 <label><input id=gift type=checkbox onchange="say('gift ' + checked)"> As a gift</label>
 <label>Password <input id=secret type=password value=hunter2></label>
 <button>Order</button>
</form>
<button id=reveal onclick="secret.type = 'text'">Show password</button>
<button id=ask onclick="say('sure ' + confirm('Really sure?'))">Ask me</button>
<button id=slow onclick="setTimeout(() => later.textContent = 'All done now', 1200)">Slow</button><p id=later></p>
<a href=/about target=_blank>About in a new tab</a>
<a href="OTHER/pay?token=abc">Pay</a>
<button id=under>Under</button><button onclick="cover.hidden = false">Cover</button>
<label>File <input type=file></label>
<iframe src="OTHER/framed" title="Advert" width=300 height=60></iframe>
<div id=plain style="width:200px;height:40px;background:#9f9" onclick="say('plain')"></div>
<button id=far onclick="say('far ' + (scrollY > 0))">Far down</button>
<div id=cover hidden></div>
<script>
 const say = words => document.title = words;
 document.getElementById('name').addEventListener('input', e => say('name ' + e.target.value));
</script>"""


class Site(http.server.BaseHTTPRequestHandler):
    other = ""

    def log_message(self, *_):
        pass

    def do_GET(self):
        path, _, query = self.path.partition("?")
        page = {
            "/": SHOP.replace("OTHER", self.other),
            "/about": "<!doctype html><title>About</title><h1>About us</h1><button onclick=\"document.title='bought'\">Buy</button>",
            "/pay": "<!doctype html><title>Pay here</title><h1>Pay 5</h1>",
            "/framed": "<!doctype html><title>x</title><p>words of the frame</p>",
            # A frame of what the address names, and one with a card's field.
            "/within": f"<!doctype html><title>Checkout</title><h1>Pay</h1><iframe src='{query}'></iframe>",
            "/card": f"<!doctype html><title>x</title><input value=Ada><input name=cardnumber value='{query}'>",
        }.get(path)
        body = (page or "no").encode()
        self.send_response(200 if page else 404)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def site(other=""):
    handler = type("Handler", (Site,), {"other": other})
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_port}"


# A stand-in Claude Code. It lists one model. For a message as `Agent.start`
# writes it, it calls Harlo's tool as Claude Code does: over the channel it
# talks to Harlo on. What it's sent and told goes to claude.log beside it.
CLAUDE = r'''#!/usr/bin/env python3
import json, os, sys
LOG = os.path.join(os.path.dirname(os.path.abspath(__file__)), "claude.log")
if sys.argv[1:3] == ["auth", "status"]:
    print(json.dumps({"loggedIn": True, "authMethod": "claude.ai"}))
    sys.exit(0)
if "--input-format" not in sys.argv:
    # Asked for a name of a session, or its version.
    print(json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": "A chat"}))
    sys.exit(0)

def log(kind, what):
    with open(LOG, "a") as out:
        out.write(json.dumps({"kind": kind, "what": what}) + "\n")

def say(value):
    print(json.dumps(value), flush=True)

asked = 0
def harlo(method, params):
    """Asks Harlo's tool server, and waits for its answer."""
    global asked
    asked += 1
    say({"type": "control_request", "request_id": f"q{asked}", "request": {
        "subtype": "mcp_message", "server_name": "harlo",
        "message": {"jsonrpc": "2.0", "id": asked, "method": method, "params": params}}})
    for line in sys.stdin:
        response = json.loads(line).get("response") or {}
        if response.get("request_id") == f"q{asked}":
            return response["response"]["mcp_response"]["result"]
    sys.exit(0)

def step(number, part):
    say({"type": "assistant", "message": {"id": f"m{number}", "content": [part],
         "usage": {"input_tokens": 5, "output_tokens": 2}}})

for line in sys.stdin:
    message = json.loads(line)
    if message.get("type") == "control_request":
        say({"type": "control_response", "response": {"subtype": "success", "request_id": message["request_id"],
             "response": {"models": [{"value": "opus", "displayName": "Opus", "supportedEffortLevels": ["low"]}]}}})
        continue
    if message.get("type") != "user":
        continue
    content = message["message"]["content"]
    log("sent", content)
    say({"type": "system", "subtype": "init", "session_id": "stand-in"})
    said = harlo("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}})
    log("told", said["instructions"])
    words = next(part["text"] for part in content if part["type"] == "text")
    if words.startswith("tool "):
        _, tool, rest = words.split(" ", 2)
        arguments, _ = json.JSONDecoder().raw_decode(rest)
        offered = [each["name"] for each in harlo("tools/list", {})["tools"]]
        assert tool in offered, offered
        step(1, {"type": "tool_use", "id": "call-1", "name": f"mcp__harlo__{tool}", "input": arguments})
        result = harlo("tools/call", {"name": tool, "arguments": arguments,
                                      "_meta": {"claudecode/toolUseId": "call-1"}})
        log("result", result)
        say({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "call-1",
             "content": result["content"], "is_error": bool(result.get("isError"))}]}})
    step(2, {"type": "text", "text": "done"})
    say({"type": "result", "subtype": "success", "is_error": False, "session_id": "stand-in", "result": "done"})
    break
'''


class Claude:
    """The sandbox's Claude Code, when the chats are its."""

    def __init__(self, h):
        self.h = h
        folder = os.path.join(h.info["sandbox"], "bin")
        os.makedirs(folder, exist_ok=True)
        self.log = os.path.join(folder, "claude.log")
        with open(os.path.join(folder, "claude"), "w") as out:
            out.write(CLAUDE)
        os.chmod(out.name, 0o700)
        h.api("POST", "/api/integration/claude-agent/connect/external", {"methodID": "claude-login"})
        h.until("Claude Code's models", lambda: any(
            (model.get("providerID") or model.get("provider")) == "claude-agent"
            for model in h.api("GET", "/api/model")["data"]), 30)

    def choose(self, session):
        self.h.api("POST", f"/api/session/{session}/model",
                   {"model": {"providerID": "claude-agent", "id": "opus"}})

    def heard(self, kind):
        with open(self.log) as lines:
            return [line["what"] for line in map(json.loads, lines) if line["kind"] == kind]


class Agent:
    """The scripted agent of a session."""

    claude = None

    def __init__(self, h, session):
        self.h, self.session = h, session
        if self.claude:
            self.claude.choose(session)

    def results(self):
        """The calls of the session's agent that are over, oldest first."""
        found = []
        for message in self.h.api("GET", f"/api/session/{self.session}/message")["data"]:
            for part in message.get("content") or []:
                if part.get("type") == "tool" and part["state"]["status"] in ("completed", "error"):
                    found.append(part["state"])
        return found

    def start(self, code):
        self.before = len(self.results())
        words = f"tool execute {json.dumps({'code': code})} ;; say done"
        self.h.api("POST", f"/api/session/{self.session}/prompt", {"text": words})

    def over(self, timeout=40):
        self.h.until("the agent's call to end", lambda: len(self.results()) > self.before, timeout)
        # The turn ends, so the next prompt starts one of its own.
        self.h.settle(0.3)
        return json.dumps(self.results()[-1], ensure_ascii=False)

    def run(self, code, timeout=40):
        self.start(code)
        return self.over(timeout)

    def call(self, tool, **args):
        return self.run(f"return await tools.harlo_browser.{tool}({json.dumps(args)})")

    def answer(self, choice):
        self.h.wait(choice, role=None, timeout=15)
        self.h.click(choice, role=None)
        self.h.click("Send answer")


def ref(read, what):
    """The number of the thing that a page's text calls `what`."""
    text = read.replace("\\n", "\n").replace("\\", "")
    for line in text.splitlines():
        if what in line and "[" in line:
            return int(line.split("[")[1].split("]")[0])
    raise SystemExit(f"FAIL: no {what} in:\n{text}")


def must(said, *words):
    for word in words:
        if word not in said:
            raise SystemExit(f"FAIL: no {word!r} in: {said[:3000]}")


def mustnt(said, *words):
    for word in words:
        if word in said:
            raise SystemExit(f"FAIL: {word!r} in: {said[:3000]}")


def pointed(h, agent, shop):
    """What the person points at reaches Claude Code, words and picture."""
    h.click("Close Browser")
    h.click("Fruit shop", role=None, where=lambda e: e.x < 270)
    h.wait(None, role="TextInput", where=composer)
    h.click("Browser")
    h.click("New browser tab")
    h.settle(0.5)
    h.fill("Address", shop.removeprefix("http://") + "/about")
    h.key("Return")
    h.tab("About", 20)
    h.settle(1)
    h.click("Point at something on the page")
    h.at(60, 90)
    h.wait("Note about this", "TextInput")
    h.type("make it red")
    h.key("Return")
    h.wait_says("1 · make it red")
    h.click("Done")
    h.fill(None, "Please do this.", where=composer)
    h.key("Return")
    h.until("the message to arrive", lambda: any(
        "Please do this." in json.dumps(sent) for sent in agent.claude.heard("sent")))
    sent = next(s for s in agent.claude.heard("sent") if "Please do this." in json.dumps(s))
    words = "\n".join(part["text"] for part in sent if part["type"] == "text")
    must(words, "Please do this.", "make it red", "/about")
    pictures = [part["source"] for part in sent if part["type"] == "image"]
    assert len(pictures) == 1 and pictures[0]["media_type"] == "image/png", [p["media_type"] for p in pictures]
    with open(os.path.join(h.shots_dir, "claude-pointed.png"), "wb") as out:
        out.write(base64.b64decode(pictures[0]["data"]))
    h.settle(1)
    h.shot("claude-pointed")
    ok("what's pointed at reaches Claude Code, with its picture")


def run(h, shop, pay, claude=False):
    if claude:
        Agent.claude = Claude(h)
    root = h.info["gui_root"]
    h.point(900, 300)
    h.compositor.button(True)
    h.compositor.button(False)
    os.makedirs(f"{root}/data/harlo", exist_ok=True)
    files = f"{root}/data/harlo/browser"
    os.symlink(panel.RUNTIME, files)
    agent = Agent(h, open_project_session(h, "Fruit shop"))

    mustnt(agent.call("read"), "no page open")
    settings(h, "Browser")
    h.wait("Browser panel")
    if h.find("Agents use the browser", "Checkbox"):
        raise SystemExit("FAIL: agents are offered without the panel")
    h.click("Browser panel", role="Checkbox")
    h.settle(1)
    mustnt(agent.call("read"), "no page open", "The browser isn't turned on")
    h.click("Agents use the browser", role="Checkbox")
    h.settle(1)
    h.point(700, 860)
    h.shot("agents-settings")
    close_sheet(h)
    must(agent.call("read"), "no page open")
    ok("agents get the browser only once both switches are on")

    agent.start(f"return await tools.harlo_browser.open({{ url: '{shop}/' }})")
    h.wait_says(f"Let the agent use {shop} in the browser?", 15)
    h.settle(0.5)
    h.shot("agents-question")
    if panel.browsers(files):
        raise SystemExit("FAIL: the browser started before the person said yes")
    agent.answer(REFUSE)
    must(agent.over(), "didn't allow")
    if panel.browsers(files):
        raise SystemExit("FAIL: the browser started after a no")
    ok("a site is asked about in the chat, and a no keeps the browser closed")

    agent.start(f"return await tools.harlo_browser.open({{ url: '{shop}/' }})")
    agent.answer(ALLOW)
    must(agent.over(), "Shop", shop)
    h.wait("Stop agent", "Button")
    h.settle(0.5)
    h.shot("agents-open")
    ok("a yes opens the page beside the chat, with whose agent it is")

    read = agent.call("read")
    must(read, "Fresh fruit", "Pick some of", "our apples", "(a secret: only the person fills it in)",
         "Advert", "isn't read", "checkbox")
    mustnt(read, "hunter2", "words of the frame")
    ok("the page is read, without its password and its frame")

    must(agent.call("fill", ref=ref(read, "Name"), text="Ada Lovelace"), "name Ada Lovelace")
    must(agent.call("fill", ref=ref(read, "Name"), text="Grace"), "name Grace")
    mustnt(agent.call("fill", ref=ref(read, "Notes"), text="one\ntwo"), '"error"')
    must(agent.call("fill", ref=ref(read, "Kind"), text="green"), "chose Green")
    must(agent.call("fill", ref=ref(read, "Kind"), text="Pink"), "no such choice", "Red, Green")
    must(agent.call("fill", ref=ref(read, "Day"), text="2026-12-31"), "day 2026-12-31")
    must(agent.call("fill", ref=ref(read, "Day"), text="soon"), "takes a value such as 2026-12-31")
    must(agent.call("click", ref=ref(read, "As a gift")), "gift true")
    must(agent.call("click", ref=ref(read, "Order")), "sent")
    now = agent.call("read")
    must(now, '= \\\\\\"Grace', "(checked)")
    ok("fields, a list, a date, a checkbox and a button")

    must(agent.call("fill", ref=ref(read, "Password"), text="x"), "only the person fills in")
    must(agent.call("click", ref=ref(read, "Show password")), "sent")
    shown = agent.call("read")
    mustnt(shown, "hunter2")
    must(agent.call("picture"), "shows on the page as typed")
    must(agent.call("fill", ref=ref(read, "Password"), text="x"), "only the person fills in")
    ok("a password is neither read nor written, also once the page shows it")

    must(agent.call("click", ref=ref(read, "Ask me")), "Really sure?", "Use answer")
    h.settle(0.5)
    h.shot("agents-asked")
    must(agent.call("read"), "Use answer first")
    must(agent.call("answer", yes=True), "sure true")
    ok("a page's question, answered")

    must(agent.run(f"await tools.harlo_browser.click({{ ref: {ref(read, 'Slow')} }}); "
                   "return await tools.harlo_browser.wait({ text: 'all done' })"), '"completed"', "sure true")
    must(agent.call("wait", text="never", seconds=1), "didn't show within 1 seconds")
    ok("waiting for a text")

    must(agent.call("click", ref=ref(read, "Far down")), "far true")
    must(agent.call("scroll", screens=-5), shop)
    ok("what's further down is scrolled to")

    must(agent.call("click", ref=ref(read, '"Cover"')), "far true")
    must(agent.call("click", ref=ref(read, '"Under"')), "Something covers it")
    ok("what's covered isn't pressed")

    must(agent.call("click", ref=999999), "Read it again")
    must(agent.call("open", url=f"{shop}/"), "Shop")
    must(agent.call("click", ref=ref(read, "Order")), "Read it again")
    ok("numbers of a page that's gone are refused")

    read = agent.call("read")
    before = h.find("Page view")[0]
    picture = agent.run("await tools.harlo_browser.click({ ref: %d }); "
                        "return await tools.harlo_browser.picture()" % ref(read, "Show password"))
    must(picture, "as typed")
    # A frame of the page's own site, though another port's; one that Chromium
    # runs apart, as another site's; and one inside that.
    apart = pay.replace("127.0.0.1", "localhost")
    for frame in (f"{pay}/card?", f"{apart}/card?", f"{apart}/within?{pay}/card?"):
        must(agent.call("open", url=f"{shop}/within?{frame}4242"), "Checkout")
        must(agent.call("picture"), "as typed")
        must(agent.call("open", url=f"{shop}/within?{frame}"), "Checkout")
        must(agent.call("picture"), "The page as it shows", "image/png")
    ok("no picture is taken of a card's number, in a frame of another site either")
    must(agent.call("open", url=f"{shop}/about"), "About")
    picture = agent.call("picture")
    must(picture, "The page as it shows", "image/png")
    shot = [c for c in agent.results()[-1]["content"] if c.get("type") != "text"]
    print("      picture", {k: (v if len(str(v)) < 80 else len(v)) for k, v in shot[0].items()}, before.w, before.h)
    for value in shot[0].values():
        if isinstance(value, str) and len(value) > 1000:
            raw = base64.b64decode(value.split(",")[-1])
            with open(os.path.join(h.shots_dir, "agents-picture.png"), "wb") as f:
                f.write(raw)
            print("      its size", struct.unpack(">II", raw[16:24]))
    ok("a picture")

    must(agent.call("open", url=f"{shop}/"), "Shop")
    read = agent.call("read")
    must(agent.call("click", ref=ref(read, "About in a new tab")), "new tab")
    must(agent.call("read"), "About us")
    must(agent.call("click", ref=ref(agent.call("read"), "Buy")), "bought")
    ok("a tab its page opens is where it goes on")
    must(agent.call("open", url=f"{shop}/"), "Shop")
    read = agent.call("read")
    must(agent.call("click", ref=ref(read, "our apples")), "About")
    must(agent.call("back"), "Shop")
    must(agent.call("press", key="Tab"), "Shop")
    ok("links, back and keys")

    read = agent.call("read")
    said = agent.call("click", ref=ref(read, '"Pay"'))
    must(said, "another site", pay)
    mustnt(said, "abc", "Pay here")
    agent.start("return await tools.harlo_browser.read({})")
    h.wait_says(f"Let the agent use {pay} in the browser?", 15)
    agent.answer(ALLOW)
    said = agent.over()
    must(said, "Pay 5", "token=hidden")
    mustnt(said, "abc")
    ok("another site is asked about when the page goes there, and its address keeps its secrets")

    for address in ("file:///etc/passwd", "javascript:alert(1)", "chrome://version"):
        must(agent.call("open", url=address), "isn't a web address")
    ok("files and the browser's own pages can't be opened")

    second = Agent(h, open_project_session(h, "Another chat"))
    must(second.call("read"), "no page open")
    second.start(f"return await tools.harlo_browser.open({{ url: '{shop}/about' }})")
    h.wait_says(f"Let the agent use {shop} in the browser?", 15)
    ok("another chat's agent has no pages and no sites")
    # The first chat's agent goes on meanwhile, out of sight.
    must(agent.call("read"), "Pay 5")
    second.answer(ALLOW)
    must(second.over(), "About")
    must(second.call("read"), "About us")
    agent.start(f"await tools.harlo_browser.open({{ url: '{shop}/' }}); "
                "return await tools.harlo_browser.read({})")
    must(agent.over(), "Fresh fruit")
    h.settle(0.5)
    h.shot("agents-two")
    ok("two agents, one of them in a tab out of sight")

    h.click("Close Browser")
    h.settle(0.5)
    must(second.call("read"), "About us")
    must(second.call("picture"), "image/png")
    h.click("Browser")
    h.wait("Stop agent", "Button")
    ok("it goes on with the panel closed")

    second.start("return await tools.harlo_browser.wait({ text: 'never', seconds: 50 })")
    h.settle(2)
    began = time.time()
    h.click("Stop agent")
    must(second.over(), "The person stopped you")
    if time.time() - began > 10:
        raise SystemExit("FAIL: the stop took too long")
    h.wait_gone("Stop agent", "Button")
    second.start(f"return await tools.harlo_browser.open({{ url: '{shop}/' }})")
    h.wait_says(f"Let the agent use {shop} in the browser?", 15)
    second.answer(REFUSE)
    second.over()
    ok("Stop agent ends what it does, and it has to ask again")

    if claude:
        must(json.dumps(agent.claude.heard("told")[-1]), "harlo_browser")
        pictures = [part for result in agent.claude.heard("result") for part in result["content"]
                    if part["type"] == "image"]
        assert pictures, "no picture of a page reached Claude Code"
        ok("Claude Code is told of the browser, and gets the pictures it takes")
        pointed(h, agent, shop)

    settings(h, "Browser")
    h.click("Agents use the browser", role="Checkbox")
    h.settle(1)
    close_sheet(h)
    mustnt(agent.call("read"), "no page open", "The browser isn't turned on")
    ok("switched off, agents have no browser")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", default=f"{panel.REPO}/target/browser/shots")
    parser.add_argument("--scale", type=float, default=1)
    parser.add_argument("--claude", action="store_true")
    args = parser.parse_args()
    pay = site()
    shop = site(pay)
    panel.drive(args, lambda window: run(window, shop, pay, args.claude))


if __name__ == "__main__":
    main()
