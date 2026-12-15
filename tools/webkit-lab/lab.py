#!/usr/bin/env python3
"""Probe the installed WebKitGTK with a local, ephemeral dashboard."""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import runpy
import threading

HERE = Path(__file__).resolve().parent
ACTIONS = (HERE / 'actions.js').read_text()
AUTH = '''
const pk = globalThis.PublicKeyCredential;
async function available(name) {
    if (typeof pk?.[name] !== 'function') return 'missing';
    try {
        return await Promise.race([pk[name](), new Promise(resolve =>
            setTimeout(() => resolve('timeout'), 2500))]);
    } catch (e) { return e.name; }
}
return JSON.stringify({secure: isSecureContext,
    publicKey: typeof pk === 'function',
    create: typeof navigator.credentials?.create === 'function',
    get: typeof navigator.credentials?.get === 'function',
    platform: await available('isUserVerifyingPlatformAuthenticatorAvailable'),
    conditional: await available('isConditionalMediationAvailable')});
'''


class Fixture(BaseHTTPRequestHandler):
    body = (HERE.parent / 'cdp-lab/src/page.html').read_bytes()

    def do_GET(self):
        if self.path != '/sales':
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header('Content-Type', 'text/html; charset=utf-8')
        self.send_header('Cache-Control', 'no-store')
        self.send_header('Content-Length', str(len(self.body)))
        self.end_headers()
        self.wfile.write(self.body)

    def log_message(self, *args):
        pass


def allowed(url, actual):
    return actual in (url, url + '#q2', url + '#q3')


def report_gpu(report):
    # Avoid printing the full environment, driver extensions or format lists.
    lines = report.splitlines()
    fields = {'WebKit version', 'GTK version', 'Type', 'Policy', 'Renderer', 'API',
              'WebGL enabled', '2D canvas', 'GL_RENDERER', 'GL_VENDOR', 'GL_VERSION',
              'GL renderer', 'GL vendor', 'GL version', 'DRM Render Node'}
    for key, value in zip(lines, lines[1:]):
        if key in fields:
            print(f'{key}: {value[:160]}')


def verify(action, data):
    if action == 'passkeys':
        return data['secure']  # API availability is measured, not assumed.
    if action == 'gpu':
        return data['webgl'] and data['green']
    if action == 'frames':
        return data['rafHz'] > 0
    if action != 'inspect' and data['marks'] != len(data['visible']):
        return False
    if action == 'q2' and data['scroll'] > 0:
        return not data['accepted'] and data['revenue'] == '$6.74M'
    if not data['accepted']:
        return False
    return {
        'inspect': data['revenue'] == '$5.46M' and 2 in data['visible'],
        'marks': data['marks'] == len(data['visible']) >= 4,
        'q3': data['revenue'] == '$6.74M',
        'fill': data['filled'],
        'down': data['scroll'] > 0 and 1 not in data['visible'] and 5 in data['visible'],
        'top': data['scroll'] == 0 and data['filled'],
        'q2': data['revenue'] == '$5.46M',
        'animate': data['running'],
    }[action]


class Lab:
    def __init__(self, args, url):
        self.args = args
        self.url = url
        self.failed = False
        self.busy = False
        self.loop = GLib.MainLoop()
        self.window = Gtk.Window(title='Harlo · WebKit lab')
        self.window.set_default_size(1160, 840)
        self.window.connect('destroy' if args.gtk == 3 else 'close-request', self.quit)
        root = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=24, margin_start=24,
                       margin_end=24, margin_top=24, margin_bottom=24)
        self.rail = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=9,
                            hexpand=True, valign=Gtk.Align.CENTER)
        self.add(root, self.rail)
        self.add(self.rail, Gtk.Label(label='HARLO   /   WEBKIT LAB'))
        self.add(self.rail, Gtk.Label(label=f'GTK {args.gtk}   ·   Local sample   ·   No agent connected'))
        self.status = Gtk.Label(label='Waiting for dashboard…', xalign=0)
        if args.gtk == 3:
            self.status.set_line_wrap(True)
        else:
            self.status.set_wrap(True)
        self.status.set_max_width_chars(38)
        self.panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        self.add(self.rail, self.panel)
        for label, action in [('Show / hide targets', 'marks'), ('Click #1 · Q2', 'q2'),
                              ('Click #2 · Q3', 'q3'), ('Fill sample note', 'fill'),
                              ('Scroll down', 'down'), ('Back to top', 'top'),
                              ('Start / stop chart', 'animate'), ('Measure animation callbacks', 'frames'),
                              ('Check WebAuthn', 'passkeys'), ('Check WebGL', 'gpu')]:
            button = Gtk.Button(label=label)
            button.connect('clicked', lambda _, name=action: self.execute(name))
            self.add(self.panel, button)
        self.panel.set_sensitive(False)
        self.add(self.rail, self.status)
        self.status.set_size_request(230, 80)
        if args.gpu_info:
            self.window.set_title('Harlo · WebKit GPU diagnostics')
        if args.shell_only:
            surface = Gtk.Box()
            self.status.set_text('Shell only')
        else:
            self.view = surface = self.create_view()
        surface.set_size_request(720, 720)
        surface.set_valign(Gtk.Align.CENTER)
        surface.set_halign(Gtk.Align.END)
        self.add(root, surface)
        if args.gtk == 3:
            self.window.add(root)
            self.window.show_all()
        else:
            self.window.set_child(root)
            self.window.present()
        print(f'pid={os.getpid()} gtk={args.gtk} display={type(self.window.get_display()).__name__}')
        if not args.shell_only:
            self.view.load_uri(url)
        if args.check or args.gpu_info:
            GLib.timeout_add_seconds(22, self.fail, 'Check timed out')

    def add(self, box, child):
        if self.args.gtk == 3:
            box.add(child)
        else:
            box.append(child)

    def create_view(self):
        if self.args.gtk == 3:
            context = WebKit.WebContext.new_ephemeral()
            context.set_sandbox_enabled(True)
            view = WebKit.WebView.new_with_context(context)
            if not context.get_sandbox_enabled() or not view.is_ephemeral():
                raise RuntimeError('Sandboxed ephemeral WebView required')
        else:
            view = WebKit.WebView(network_session=WebKit.NetworkSession.new_ephemeral())
            if not view.get_network_session().is_ephemeral():
                raise RuntimeError('Ephemeral network session required')
        view.set_is_muted(True)
        view.connect('decide-policy', self.policy)
        view.connect('permission-request', self.deny)
        view.connect('load-changed', self.loaded)
        view.connect('web-process-terminated', lambda _, reason: self.fail(str(reason)))
        return view

    def policy(self, _, decision, kind):
        if kind == WebKit.PolicyDecisionType.RESPONSE:
            return False
        uri = decision.get_navigation_action().get_request().get_uri()
        if kind == WebKit.PolicyDecisionType.NAVIGATION_ACTION and allowed(self.url, uri):
            return False
        decision.ignore()
        return True

    @staticmethod
    def deny(_, request):
        request.deny()
        return True

    def quit(self, *_):
        self.loop.quit()
        return False

    def fail(self, reason):
        self.failed = True
        print(f'FAILED: {reason}')
        self.status.set_text(str(reason))
        if self.args.check or self.args.gpu_info:
            self.quit()
        return False

    def loaded(self, view, event):
        if event != WebKit.LoadEvent.FINISHED:
            return
        if self.args.gpu_info:
            GLib.timeout_add(800, self.gpu_info)
        elif self.args.check:
            self.steps = iter(['passkeys', 'inspect', 'marks', 'q3', 'fill', 'down', 'q2',
                               'top', 'q2', 'animate', 'frames', 'gpu'])
            self.advance()
        else:
            self.panel.set_sensitive(True)
            self.execute('passkeys')

    def gpu_info(self):
        def finished(view, result):
            try:
                text = view.evaluate_javascript_finish(result).to_string()
                if 'Hardware Acceleration' not in text:
                    return self.fail('No GPU report')
                report_gpu(text)
                self.quit()
            except GLib.Error as error:
                self.fail(error)
        self.view.evaluate_javascript('document.body.innerText', -1, None, None, None, finished)
        return False

    def advance(self):
        step = next(self.steps, None)
        if step:
            self.execute(step)
        else:
            print('PASS: local control sequence completed')
            self.quit()
        return False

    def execute(self, action):
        if self.busy or not allowed(self.url, self.view.get_uri()):
            return self.fail('Not ready for fixture actions')
        self.busy = True
        self.panel.set_sensitive(False)
        # Probe the API in the page world. Run the fixed control script in a
        # separate world with DOM access, not the page's JavaScript variables.
        world = None if action == 'passkeys' else 'harlo-lab'
        body = AUTH if world is None else f'const action = {json.dumps(action)};\n{ACTIONS}'
        guard = f'if (location.origin + location.pathname !== {json.dumps(self.url)}) throw Error("Wrong page");\n'
        self.view.call_async_javascript_function(guard + body, -1, None, world, None,
                                                 None, self.done, action)

    def done(self, view, result, action):
        self.busy = False
        self.panel.set_sensitive(not self.args.check)
        try:
            value = view.call_async_javascript_function_finish(result)
            data = json.loads(value.to_string())
            print(action, json.dumps(data))
            if self.args.check:
                if not verify(action, data):
                    return self.fail(f'Unexpected {action} result')
                GLib.idle_add(self.advance)
            elif action == 'passkeys':
                api = data['publicKey'] and data['get'] and data['create']
                self.status.set_text('WebAuthn API exposed · Sign-in untested' if api else
                                     'WebAuthn API unavailable in this view')
            elif action == 'gpu':
                self.status.set_text('WebGL render check passed' if data['green'] else 'WebGL unavailable')
            elif action == 'frames':
                self.status.set_text(f"Animation callbacks: {data['rafHz']} Hz")
            else:
                self.status.set_text(f"Revenue: {data['revenue']}  ·  {data['marks']} targets marked"
                                     if data['accepted'] else 'Target not visible · Scroll first')
        except (GLib.Error, ValueError, KeyError) as error:
            self.fail(error)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--gtk', type=int, choices=(3, 4), default=4)
    parser.add_argument('--compact', action='store_true')
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument('--check', action='store_true')
    modes.add_argument('--gpu-info', action='store_true')
    modes.add_argument('--shell-only', action='store_true')
    args = parser.parse_args()
    if args.compact:
        runpy.run_path(str(HERE.parent / 'transcript-lab/memory.py'))['compact']()
    if os.environ.get('WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS'):
        parser.error('Refusing to run with WebKit sandboxing disabled')
    # The two GTK ABIs cannot be loaded into one process.
    global Gtk, WebKit, GLib
    import gi
    gi.require_version('Gtk', f'{args.gtk}.0')
    from gi.repository import Gtk, GLib
    if not args.shell_only:
        if args.gtk == 3:
            gi.require_version('WebKit2', '4.1')
            from gi.repository import WebKit2 as WebKit
        else:
            gi.require_version('WebKit', '6.0')
            from gi.repository import WebKit
    server = None
    url = 'webkit://gpu'
    if not args.shell_only and not args.gpu_info:
        server = ThreadingHTTPServer(('127.0.0.1', 0), Fixture)
        url = f'http://127.0.0.1:{server.server_port}/sales'
        threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        lab = Lab(args, url)
        lab.loop.run()
        lab.window.destroy()
        return int(lab.failed)
    finally:
        if server:
            server.shutdown()
            server.server_close()


if __name__ == '__main__':
    raise SystemExit(main())
