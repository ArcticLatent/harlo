#!/usr/bin/env python3
"""Drives an agent in the browser's panel, in the real window.

    tools/browser-agents.py [--out DIR] [--scale 1.5]

A scripted model calls the browser's tools through the sandbox's server, the
window asks about each site, and Chromium does what's asked on pages of this
script's own. It runs like tools/browser-panel.py, which says what it needs,
and touches nothing of the user's.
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
from _common import close_sheet, open_project_session, settings  # noqa: E402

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
        path = self.path.split("?")[0]
        page = {
            "/": SHOP.replace("OTHER", self.other),
            "/about": "<!doctype html><title>About</title><h1>About us</h1><button onclick=\"document.title='bought'\">Buy</button>",
            "/pay": "<!doctype html><title>Pay here</title><h1>Pay 5</h1>",
            "/framed": "<!doctype html><title>x</title><p>words of the frame</p>",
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


class Agent:
    """The scripted agent of a session."""

    def __init__(self, h, session):
        self.h, self.session = h, session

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


def run(h, shop, pay):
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
    args = parser.parse_args()
    pay = site()
    shop = site(pay)
    panel.drive(args, lambda window: run(window, shop, pay))


if __name__ == "__main__":
    main()
