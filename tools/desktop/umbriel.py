"""A headless Umbriel, a wlroots compositor, for tests of the real window on
a Wayland desktop that isn't GNOME's.

Nothing reaches the person's own session: it has a runtime folder, a config
and a socket of its own, and no input devices. Its socket is named by its
whole path, so Harlo finds it whatever its own runtime folder is.
"""

import glob
import os
import shutil
import subprocess
import tempfile
import time

# (The list of shortcuts it opens with would swallow the first click.)
CONFIG = """
[general]
xwayland = false
show_cheatsheet = false

[output.HEADLESS-1]
mode = "{width}x{height}@60"
"""


class Umbriel:
    def __init__(self, width=3200, height=980):
        # A socket's path must be short.
        self.runtime = tempfile.mkdtemp(prefix="hu.", dir="/tmp")
        os.chmod(self.runtime, 0o700)
        config = f"{self.runtime}/umbriel.toml"
        with open(config, "w") as f:
            f.write(CONFIG.format(width=width, height=height))
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(("XDG_", "WAYLAND", "DBUS", "AT_SPI", "UMBRIEL", "DISPLAY", "XAUTH"))}
        env.update(HOME=self.runtime, XDG_RUNTIME_DIR=self.runtime, WLR_BACKENDS="headless",
                   WLR_HEADLESS_OUTPUTS="1", XDG_SESSION_TYPE="wayland",
                   DBUS_SESSION_BUS_ADDRESS=f"unix:path={self.runtime}/no-bus")
        self.log = f"{self.runtime}/umbriel.log"
        with open(self.log, "w") as log:
            self.process = subprocess.Popen(["umbriel", "-c", config], env=env, stdout=log, stderr=log)
        self.socket = None
        for _ in range(50):
            found = [s for s in glob.glob(f"{self.runtime}/wayland-*") if not s.endswith(".lock")]
            if found:
                self.socket = found[0]
                break
            time.sleep(0.2)
        if not self.socket:
            words = open(self.log).read()[-2000:]
            self.stop()
            raise SystemExit(f"umbriel didn't start:\n{words}")
        time.sleep(0.5)

    def ask(self, *args):
        """What `umbriel ARGS` says of this compositor, never the person's."""
        env = dict(os.environ, XDG_RUNTIME_DIR=self.runtime, WAYLAND_DISPLAY=self.socket,
                   UMBRIEL_SOCKET=f"{self.runtime}/umbriel-{os.path.basename(self.socket)}.sock")
        return subprocess.run(["umbriel", *args], env=env, capture_output=True, text=True).stdout

    def stop(self):
        self.process.terminate()
        try:
            self.process.wait(5)
        except subprocess.TimeoutExpired:
            self.process.kill()
        shutil.rmtree(self.runtime, ignore_errors=True)
