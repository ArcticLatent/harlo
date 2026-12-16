#!/usr/bin/env python3
"""Takes a browser profile through its life: sign-ins, locks and clearing.

    tools/browser-lab/split/profile.py [--no-build]

The site is this script's own, on the loopback address, and its one account is
made up. The profile, the home and the key store are scratch ones on lab.py's
private screen and bus; the person's own are never reached.
"""

import argparse
import http.server
import json
import os
import shutil
import signal
import sqlite3
import stat
import subprocess
import sys
import tempfile
import threading
import time

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lab  # noqa: E402

KEYS = "/usr/libexec/oo7-daemon"
SECRET = "correct-horse-7"
DAY = 24 * 60 * 60

# The title says what the site knows of its visitor.
HOME = """<!doctype html><meta charset="utf-8"><title>…</title>
<style>body{margin:0;background:#204060}a,button{position:absolute;left:20px;width:200px;height:40px;background:#eee}</style>
<a href="/login" style="top:20px">Sign in</a><a href="/logout" style="top:80px">Sign out</a>
<button id="keep" style="top:140px">Keep</button><button id="pop" style="top:200px">Window</button>
<script>
const from = COOKIES;
const base = () => new Promise(done => {
    const open = indexedDB.open('site', 1);
    open.onupgradeneeded = () => open.result.createObjectStore('kept');
    open.onsuccess = () => done(open.result);
});
const kept = async () => { const get = (await base()).transaction('kept').objectStore('kept').get('note');
    return new Promise(done => { get.onsuccess = () => done(get.result ?? null); }); };
const show = async () => { document.title = JSON.stringify({user: from.user ?? null, visit: from.visit ?? null,
    local: localStorage.note ?? null, base: await kept(), ratio: Math.round(innerWidth)}); };
document.getElementById('keep').onclick = async () => {
    localStorage.note = 'here';
    const put = (await base()).transaction('kept', 'readwrite', {durability: 'strict'});
    put.objectStore('kept').put('here', 'note');
    put.oncomplete = show;
};
document.getElementById('pop').onclick = () => { open('/login'); };
show();
</script>"""
LOGIN = """<!doctype html><meta charset="utf-8"><title>login</title>
<style>body{margin:0}input,button{position:absolute;left:20px;width:200px;height:40px}</style>
<form method="post" action="/login"><input name="user" autocomplete="username" style="top:20px">
<input name="password" type="password" autocomplete="current-password" style="top:80px">
<button style="top:140px">Sign in</button></form>
<script>document.querySelector('[type=password]').oninput = e => { document.title = 'password ' + e.target.value.length; };</script>"""


class Site(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def answer(self, body="", to=None, cookies=()):
        self.send_response(303 if to else 200)
        if to:
            self.send_header("Location", to)
        for cookie in cookies:
            self.send_header("Set-Cookie", cookie + "; Path=/; HttpOnly; SameSite=Lax")
        data = body.encode()
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/login":
            self.answer(LOGIN)
        elif self.path == "/logout":
            self.answer(to="/", cookies=("user=; Max-Age=0", "visit=; Max-Age=0"))
        else:
            pairs = (part.strip().partition("=") for part in self.headers.get("Cookie", "").split(";"))
            self.answer(HOME.replace("COOKIES", json.dumps({name: value for name, _, value in pairs if name})))

    def do_POST(self):
        form = self.rfile.read(int(self.headers["Content-Length"])).decode()
        if f"password={SECRET}" in form:
            self.answer(to="/", cookies=(f"user=ann; Max-Age={30 * DAY}", "visit=open"))
        else:
            self.answer(to="/login")


def serve():
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server.server_port


def state(h, timeout=15, **want):
    """Waits until the site says what `want` says."""
    last, deadline = None, time.time() + timeout
    while time.time() < deadline:
        for title in [title for title in h.titles if title.startswith("{")]:
            last = json.loads(title)
            if all(last.get(k) == v for k, v in want.items()):
                return last
        time.sleep(0.02)
    raise SystemExit(f"FAIL: the site says {last}, not {want}")


OUT = dict(user=None, visit=None, local=None, base=None)
IN = dict(user="ann", visit="open", local="here", base="here")


def sign_in(h):
    h.do("click 60 40")
    h.wait("title", title="login")
    time.sleep(0.3)
    h.do("click 60 40")
    h.do("type ann")
    h.do("click 60 100")
    h.do(f"type {SECRET}")
    h.wait("title", title=f"password {len(SECRET)}")
    h.do("click 60 160")
    state(h, user="ann", visit="open")
    h.do("click 60 160")
    state(h, **IN)


def rows(profile, name, query):
    """What `query` finds in a database of the profile, read from a copy."""
    for path, _, files in os.walk(profile):
        if name in files:
            with tempfile.TemporaryDirectory() as copy:
                for end in ("", "-journal", "-wal"):
                    if os.path.exists(os.path.join(path, name + end)):
                        shutil.copy(os.path.join(path, name + end), copy)
                with sqlite3.connect(os.path.join(copy, name)) as base:
                    return base.execute(query).fetchall()
    return None


def sealed(profile):
    """How each cookie is kept: v11 with the key store's key, v10 with one
    that is the same for everybody, or plain."""
    found = rows(profile, "Cookies", "select name, value, encrypted_value from cookies")
    return {name: "plain" if value else bytes(held[:3]).decode(errors="replace") for name, value, held in found or []}


def holds(folder, text):
    """The files under `folder` that hold `text` as it is."""
    found = []
    for path, _, files in os.walk(folder):
        for name in files:
            try:
                with open(os.path.join(path, name), "rb") as f:
                    data = f.read()
            except OSError:
                continue
            if text.encode() in data or text.encode("utf-16le") in data:
                found.append(os.path.relpath(os.path.join(path, name), folder))
    return found


def keys(screen):
    """A key store with nothing in it, on the private bus."""
    home = os.path.join(screen.root, "keys")
    run = os.path.join(home, "run")
    os.makedirs(run, 0o700)
    env = {"PATH": os.environ["PATH"], "HOME": home, "XDG_DATA_HOME": os.path.join(home, "data"),
           "XDG_RUNTIME_DIR": run, "DBUS_SESSION_BUS_ADDRESS": screen.address}
    store = subprocess.Popen([KEYS, "--login"], env=env, stdin=subprocess.PIPE, stdout=screen.log, stderr=screen.log)
    store.stdin.write(b"scratch")
    store.stdin.close()
    deadline = time.time() + 10
    while not screen.bus.name_has_owner("org.freedesktop.secrets"):
        if time.time() > deadline or store.poll() is not None:
            raise SystemExit("FAIL: the private key store didn't start")
        time.sleep(0.05)
    return store


def run(screen):
    page = f"http://localhost:{serve()}/"
    check = lab.check

    def host(name, **more):
        return lab.Host(screen, page, BROWSER_LAB_PROFILE=os.path.join(screen.root, name), **more)

    def leave(h):
        h.do("quit")
        h.process.wait(10)
        lab.gone()

    # A profile that stays, without a key store.
    profile = os.path.join(screen.root, "kept")
    h = host("kept")
    h.open()
    state(h, **OUT)
    sign_in(h)
    h.close()
    lab.gone()
    print("     cookies without a key store:", sealed(profile))
    print("     logins saved:", rows(profile, "Login Data", "select count(*) from logins"))
    check(not holds(profile, SECRET), "the typed password is nowhere in the profile")
    check(stat.S_IMODE(os.stat(profile).st_mode) == 0o700, "only its owner can open the profile")
    h.open()
    state(h, **IN)
    check(True, "a sign-in, local storage and a database are there after closing the browser")
    leave(h)
    h = host("kept")
    h.open()
    state(h, **IN)
    check(True, "and after closing the window")

    other = host("kept")
    other.do("open")
    other.wait("busy")
    h.do("go " + page)
    state(h, **IN)
    check(True, "a second window is told that the profile is in use, and the first goes on")
    leave_other = other.process
    other.do("quit")
    leave_other.wait(10)

    aside = lab.Host(screen, page)
    aside.open()
    state(aside, **OUT)
    sign_in(aside)
    aside.close()
    aside.open()
    state(aside, **OUT)
    check(True, "a temporary profile runs beside it, knows nobody, and forgets its own sign-in")
    aside.do("quit")
    aside.process.wait(10)

    os.kill(min(lab.browsers()), signal.SIGKILL)
    h.wait("helper gone")
    lab.gone()
    h.open()
    state(h, **IN)
    check(True, "a killed browser leaves the profile free and whole")

    h.do("click 60 100")
    state(h, user=None, visit=None, local="here")
    h.close()
    lab.gone()
    h.open()
    state(h, user=None, visit=None, local="here", base="here")
    check(True, "signing out on the site lasts")

    h.do("forget " + page.rstrip("/"))
    time.sleep(1)
    h.do("go " + page)
    state(h, **OUT)
    check(True, "forgetting a site takes its storage too")

    # Killed right after signing in, before the browser writes by itself.
    sign_in(h)
    time.sleep(0.5)
    os.kill(min(lab.browsers()), signal.SIGKILL)
    h.wait("helper gone")
    lab.gone()
    h.open()
    state(h, user="ann", visit="open")
    check(True, "a browser killed half a second after a sign-in still has it")

    h.do("size 500 400 2")
    h.do("go " + page.replace("localhost", "127.0.0.1"))
    state(h, ratio=500)
    h.do("go " + page)
    state(h, ratio=500)
    h.do("size 720 720 1")
    check(True, "another site is as large as the first on a 200 % display")
    h.do("click 60 220")
    h.wait("popup")
    check(True, "a page that opens a window is noticed, and gets none")

    other = host("kept")
    other.do("clear")
    check(other.wait("cleared")["done"] is False, "another window can't clear a profile in use")
    other.do("quit")
    other.process.wait(10)
    h.do("clear")
    check(h.wait("cleared")["done"] and not os.path.exists(profile), "clearing removes the whole profile")
    h.open()
    state(h, **OUT)
    check(True, "and the next browser starts as a new one")
    leave(h)

    # With a key store, and then without the one it was made with.
    store = keys(screen)
    more = {"DBUS_SESSION_BUS_ADDRESS": screen.address}
    profile = os.path.join(screen.root, "sealed")
    h = host("sealed", XDG_CURRENT_DESKTOP="GNOME", **more)
    h.open()
    state(h, **OUT)
    sign_in(h)
    h.close()
    lab.gone()
    print("     cookies with a key store:", sealed(profile))
    h.open()
    state(h, **IN)
    check(True, "a sign-in comes back with a key store")
    leave(h)
    store.terminate()
    store.wait(10)
    h = host("sealed", XDG_CURRENT_DESKTOP="GNOME")
    h.open()
    print("     the same profile without its key store:", state(h))
    h.close()
    lab.gone()
    print("     cookies afterwards:", sealed(profile))
    leave(h)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--no-build", action="store_true")
    if not parser.parse_args().no_build:
        lab.build()
    if lab.browsers():
        raise SystemExit("A browser helper runs already")
    screen = lab.compare.Compositor((1400, 900), 60)
    try:
        run(screen)
    except SystemExit:
        with open(os.path.join(screen.root, "host.log"), errors="replace") as f:
            print("".join(f.readlines()[-15:]))
        raise
    finally:
        for pid in lab.browsers():
            os.kill(pid, signal.SIGKILL)
        print("logs:", screen.root)
        # (The key store isn't among the screen's own.)
        subprocess.run(["pkill", "-f", "-P", str(os.getpid()), KEYS], check=False)
        screen.stop()


if __name__ == "__main__":
    main()
