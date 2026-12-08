#!/usr/bin/env python3
"""Presses and releases the pointer at any point of a Slint window.

    tools/mac/pointer.py APP_PORT COMMAND_PORT

A Slint window built with `--features slint/system-testing` and started with
SLINT_TEST_SERVER=127.0.0.1:APP_PORT connects here and takes window events
from it, with no permission of the system's and without moving the real
pointer. Each connection to COMMAND_PORT sends one line of JSON,

    {"event": "press" | "release" | "move", "x": 10, "y": 20, "button": 0}

(logical pixels in the window; buttons: 0 left, 1 right, 2 middle), and gets
one line back: {"ok": true} or {"error": "…"}. tools/gui-drive.py starts
this and talks to it on macOS, where there is no private display to send
real input to.

The messages are Slint's system-testing protocol (protobuf, each prefixed
by its length as four bytes, big-endian); only the few this needs are
written out here.
"""

import json
import socket
import struct
import sys
import threading

EVENTS = {"press": 1, "release": 2, "move": 3}


def varint(n):
    out = bytearray()
    while True:
        byte, n = n & 0x7F, n >> 7
        out.append(byte | (0x80 if n else 0))
        if not n:
            return bytes(out)


def field(number, payload):
    """A length-delimited field."""
    return varint(number << 3 | 2) + varint(len(payload)) + payload


def number(field_number, value):
    return varint(field_number << 3) + varint(value)


def fields(data):
    """The fields of a message, as (number, value): an int or bytes."""
    at = 0
    while at < len(data):
        key, shift = 0, 0
        while True:
            byte = data[at]
            at += 1
            key |= (byte & 0x7F) << shift
            shift += 7
            if not byte & 0x80:
                break
        kind = key & 7
        if kind == 0:
            value, shift = 0, 0
            while True:
                byte = data[at]
                at += 1
                value |= (byte & 0x7F) << shift
                shift += 7
                if not byte & 0x80:
                    break
        elif kind == 2:
            size, shift = 0, 0
            while True:
                byte = data[at]
                at += 1
                size |= (byte & 0x7F) << shift
                shift += 7
                if not byte & 0x80:
                    break
            value = data[at:at + size]
            at += size
        elif kind == 5:
            value = data[at:at + 4]
            at += 4
        elif kind == 1:
            value = data[at:at + 8]
            at += 8
        else:
            raise ValueError(f"wire type {kind}")
        yield key >> 3, value


def exactly(stream, size):
    data = b""
    while len(data) < size:
        more = stream.recv(size - len(data))
        if not more:
            raise ConnectionError("the window went away")
        data += more
    return data


class Window:
    """The connected window; one request at a time."""

    def __init__(self):
        self.stream = None
        self.lock = threading.Lock()

    def ask(self, request):
        """Sends a RequestToAUT and returns the answer's (field, payload)."""
        if self.stream is None:
            raise ConnectionError("no window is connected")
        self.stream.sendall(struct.pack(">I", len(request)) + request)
        size = struct.unpack(">I", exactly(self.stream, 4))[0]
        answer = list(fields(exactly(self.stream, size)))
        if not answer:
            raise ValueError("an empty answer")
        what, payload = answer[0]
        if what == 1:  # ErrorResponse { message = 1 }
            raise ValueError(dict(fields(payload)).get(1, b"").decode(errors="replace"))
        return what, payload

    def handle(self):
        """The first window's handle, as an encoded Handle."""
        _, payload = self.ask(field(1, b""))  # RequestWindowListMessage
        handles = [value for number_, value in fields(payload) if number_ == 1]
        if not handles:
            raise ValueError("the program has no window")
        return handles[0]

    def event(self, kind, x, y, button):
        # LogicalPosition { float x = 1; float y = 2; }
        position = field(1, varint(1 << 3 | 5) + struct.pack("<f", x)
                         + varint(2 << 3 | 5) + struct.pack("<f", y))
        body = position if kind == "move" else position + number(2, button)
        window_event = field(EVENTS[kind], body)
        with self.lock:
            # RequestDispatchWindowEvent { window_handle = 1, event = 2 }
            self.ask(field(9, field(1, self.handle()) + field(2, window_event)))


def commands(listener, window):
    while True:
        peer, _ = listener.accept()
        with peer:
            try:
                line = peer.makefile().readline()
                asked = json.loads(line)
                window.event(asked["event"], float(asked["x"]), float(asked["y"]),
                             int(asked.get("button", 0)))
                answer = {"ok": True}
            except (OSError, ValueError, KeyError) as e:
                answer = {"error": str(e) or type(e).__name__}
            try:
                peer.sendall((json.dumps(answer) + "\n").encode())
            except OSError:
                pass


def main(app_port, command_port):
    window = Window()
    listeners = []
    for port in (app_port, command_port):
        listener = socket.socket()
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        listener.bind(("127.0.0.1", port))
        listener.listen()
        listeners.append(listener)
    threading.Thread(target=commands, args=(listeners[1], window), daemon=True).start()
    while True:
        # The newest window is the one driven: a restarted Harlo connects anew.
        stream, _ = listeners[0].accept()
        stream.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        with window.lock:
            if window.stream is not None:
                window.stream.close()
            window.stream = stream


if __name__ == "__main__":
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    main(int(sys.argv[1]), int(sys.argv[2]))
