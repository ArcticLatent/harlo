#!/usr/bin/env python3
"""Tries passkeys in the browser helper, with a site of its own.

    tools/browser-lab/split/passkey.py          on the desktop, by hand
    tools/browser-lab/split/passkey.py --check  on a private screen

The site is this script's, at http://localhost, and its account is made up.
The browser's profile is a temporary one. By hand, the person presses the
page's buttons and answers the browser's and the key's prompts themselves;
this script only checks the signatures that come back, with openssl. The
check makes no passkey: it sees what the page is told without one, and that
giving up and closing work while the browser asks.
"""

import argparse
import base64
import hashlib
import http.server
import json
import os
import secrets
import signal
import subprocess
import sys
import tempfile
import threading
import time
import types

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lab  # noqa: E402

PAGE = """<!doctype html><meta charset="utf-8"><title>…</title>
<style>body{margin:0;background:#204060;color:#fff;font:16px/1.5 system-ui}
button{position:absolute;left:20px;width:320px;height:40px;font:inherit}
#log{position:absolute;left:20px;top:220px;right:20px;white-space:pre-wrap}</style>
<button id="make" style="top:20px">Create a passkey</button>
<button id="choose" style="top:80px">Sign in, and choose the passkey</button>
<button id="same" style="top:140px">Sign in with the passkey just made</button>
<div id="log"></div>
<script>
const at = id => document.getElementById(id), text = b => btoa(String.fromCharCode(...new Uint8Array(b)));
const bytes = t => Uint8Array.from(atob(t), c => c.charCodeAt(0));
let last = null, going = null;
const say = (title, more = '') => { document.title = title; at('log').textContent = title + '\\n' + more; };
const post = async (path, body) => (await fetch(path, {method: 'POST', body: JSON.stringify(body)})).json();
async function run(what, act) {
    going?.abort(); going = new AbortController();
    say('asking ' + what);
    // (While the browser asks, it lets no click through to the page.)
    const patience = new URLSearchParams(location.search).get('patience');
    if (patience) setTimeout(() => going.abort(), Number(patience));
    try { const answer = await act((await post('/challenge', {})).challenge, going.signal);
        say(`${what}: ${answer.ok ? 'verified' : 'REFUSED'}`, JSON.stringify(answer, null, 1));
    } catch (error) { say(`${what}: ${error.name}`, error.message); }
}
at('make').onclick = () => run('create', async (challenge, signal) => {
    const made = await navigator.credentials.create({signal, publicKey: {challenge: bytes(challenge),
        rp: {id: 'localhost', name: 'Harlo passkey test'}, user: {id: bytes('dGVzdC11c2Vy'), name: 'test', displayName: 'Test account'},
        pubKeyCredParams: [{type: 'public-key', alg: -7}], timeout: 120000,
        authenticatorSelection: {residentKey: 'required', userVerification: 'preferred'}}});
    last = made.rawId;
    return post('/made', {id: text(made.rawId), key: text(made.response.getPublicKey()), auth: text(made.response.getAuthenticatorData()),
        client: text(made.response.clientDataJSON), where: made.authenticatorAttachment, ways: made.response.getTransports()});
});
const sign = allowed => async (challenge, signal) => {
    const got = await navigator.credentials.get({signal, publicKey: {challenge: bytes(challenge), rpId: 'localhost',
        timeout: 120000, userVerification: 'preferred', allowCredentials: allowed()}});
    return post('/signed', {id: text(got.rawId), auth: text(got.response.authenticatorData), client: text(got.response.clientDataJSON),
        signature: text(got.response.signature), user: got.response.userHandle && text(got.response.userHandle)});
};
at('choose').onclick = () => run('choose', sign(() => []));
at('same').onclick = () => run('same', sign(() => last ? [{type: 'public-key', id: last}] : []));
(async () => {
    const can = await PublicKeyCredential.getClientCapabilities();
    say('ready ' + JSON.stringify({key: can.userVerifyingPlatformAuthenticator, phone: can.hybridTransport, secure: isSecureContext}));
})();
</script>"""


def raw(text):
    return base64.b64decode(text)


class Checks:
    """The site's side: challenges it gave, and passkeys it knows."""

    def __init__(self):
        self.challenges, self.known, self.origin = set(), {}, None

    def client(self, got, kind):
        said = json.loads(raw(got["client"]))
        challenge = said["challenge"]
        fresh = challenge in self.challenges
        self.challenges.discard(challenge)
        auth = raw(got["auth"])
        return {"fresh": fresh, "kind": said["type"] == kind, "origin": said["origin"] == self.origin,
                "site": auth[:32] == hashlib.sha256(b"localhost").digest(), "present": bool(auth[32] & 1)}, auth

    def answer(self, path, got):
        if path == "/challenge":
            value = secrets.token_bytes(32)
            self.challenges.add(base64.urlsafe_b64encode(value).decode().rstrip("="))
            return {"challenge": base64.b64encode(value).decode()}
        if path == "/made":
            checks, auth = self.client(got, "webauthn.create")
            self.known[got["id"]] = raw(got["key"])
            return {"ok": all(checks.values()), **checks, "person checked": bool(auth[32] & 4),
                    "where": got["where"], "ways": got["ways"]}
        checks, auth = self.client(got, "webauthn.get")
        checks["signature"] = got["id"] in self.known and signed(
            self.known[got["id"]], auth + hashlib.sha256(raw(got["client"])).digest(), raw(got["signature"]))
        return {"ok": all(checks.values()), **checks, "person checked": bool(auth[32] & 4), "named account": bool(got["user"])}


def signed(key, data, signature):
    with tempfile.TemporaryDirectory() as folder:
        paths = [os.path.join(folder, name) for name in ("key", "data", "signature")]
        for path, content in zip(paths, (key, data, signature)):
            with open(path, "wb") as f:
                f.write(content)
        return subprocess.run(["openssl", "dgst", "-sha256", "-verify", paths[0], "-keyform", "DER", "-signature", paths[2],
                               paths[1]], capture_output=True).returncode == 0


def serve():
    checks = Checks()

    class Site(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def send(self, kind, body):
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            self.send("text/html; charset=utf-8", PAGE.encode())

        def do_POST(self):
            got = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            self.send("application/json", json.dumps(checks.answer(self.path, got)).encode())

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    checks.origin = f"http://localhost:{server.server_port}"
    return checks.origin + "/"


def title(h, start, timeout=15):
    """Waits for a title that begins with `start`."""
    deadline = time.time() + timeout
    while time.time() < deadline:
        for found in list(h.titles):
            if found.startswith(start):
                return found
        time.sleep(0.02)
    raise SystemExit(f"FAIL: no title {start!r}, only {h.titles}")


def check():
    screen = lab.compare.Compositor((1400, 900), 60)
    try:
        h = lab.Host(screen, serve() + "?patience=5000")
        h.open()
        print("     the browser says:", title(h, "ready"))
        for name, y in (("create", 40), ("choose", 100)):
            h.do(f"click 100 {y}")
            title(h, "asking " + name)
            time.sleep(2)
            lab.check(not any(t.startswith(name) for t in h.titles), f"{name}: the browser waits for a person")
            got = title(h, name + ":")
            lab.check("AbortError" in got, f"{name}: giving up tells the page ({got})")
        h.do("click 100 40")
        title(h, "asking create")
        time.sleep(1)
        ms = h.close()["ms"]
        lab.gone()
        lab.check(lab.emptied(h) == [], f"closing while it asks ends everything, in {ms} ms")
        h.open()
        title(h, "ready")
        h.do("click 100 40")
        title(h, "asking create")
        time.sleep(1)
        os.kill(min(lab.browsers()), signal.SIGKILL)
        h.wait("helper gone")
        lab.gone()
        lab.check(True, "and so does a browser killed while it asks")
        h.do("quit")
        h.process.wait(10)
    except SystemExit:
        with open(os.path.join(screen.root, "host.log"), errors="replace") as f:
            print("".join(f.readlines()[-15:]))
        raise
    finally:
        for pid in lab.browsers():
            os.kill(pid, signal.SIGKILL)
        screen.stop()


def by_hand():
    with tempfile.TemporaryDirectory(prefix="harlo-passkey.") as root:
        desktop = types.SimpleNamespace(root=root, name=os.environ["WAYLAND_DISPLAY"])
        h = lab.Host(desktop, serve())
        h.open()
        print("Press the buttons in the window; close the window when you're done.")
        seen = []
        while h.process.poll() is None:
            for found in h.titles[len(seen):]:
                seen.append(found)
                print("page:", found, flush=True)
            time.sleep(0.1)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--no-build", action="store_true")
    options = parser.parse_args()
    if not options.no_build:
        lab.build()
    if lab.browsers():
        raise SystemExit("A browser helper runs already")
    check() if options.check else by_hand()


if __name__ == "__main__":
    main()
