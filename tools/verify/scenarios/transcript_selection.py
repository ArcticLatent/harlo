"""The transcript: a drag selects across answers, held
at the timeline's edge it scrolls on by itself after the block it began in is
gone, and what Ctrl+C puts on the clipboard is the answers' words exactly."""

import json
import os
import time

from _common import composer, open_project_session

TURNS = 12


def answer(n):
    """A turn's answer as Markdown, and as it should be copied."""
    blocks = [
        (f"## {n}. Part *{n}*", f"{n}. Part {n}"),
        (f"Some **bold** words, `code_{n}` and café {n}.", f"Some bold words, code_{n} and café {n}."),
        (f"See [the notes](https://example.org/{n}) for {n}.", f"See the notes for {n}."),
        (f"- first {n}\n- second {n}", f"• first {n}\n• second {n}"),
        (f"| Key | Value |\n|---|---|\n| a{n} | - {n} |", f"Key\tValue\na{n}\t- {n}"),
        (f"```python\ndef part_{n}():\n    return {n}\n```", f"def part_{n}():\n    return {n}"),
        (f"Last words of {n}.", f"Last words of {n}."),
    ]
    return "\n\n".join(b[0] for b in blocks), "\n\n".join(b[1] for b in blocks)


def run(h, s):
    texts = [answer(n) for n in range(1, TURNS + 1)]
    with open(os.path.join(h.info["sandbox"], "scripts.json"), "w") as f:
        json.dump({f"Write part {n}": [[["say", text[0]]]] for n, text in enumerate(texts, 1)}, f)
    open_project_session(h, title="Selection")
    for n in range(1, TURNS + 1):
        h.fill(None, f"Write part {n}", where=composer)
        h.key("Return")
        h.wait(f"Last words of {n}.", role=None, timeout=30)
    h.wait_gone("Stop", timeout=30)
    h.settle(0.8)
    whole = "\n\n".join(text[1] for text in texts)

    def stopped():
        """Waits until the picture holds still: the scrolling stopped."""
        last = None
        for _ in range(60):
            with open(h.shot("held"), "rb") as f:
                now = f.read()
            if now == last:
                return
            last = now
            time.sleep(0.4)
        raise AssertionError("a drag held at the edge never stopped scrolling")

    timeline = h.wait("Conversation", role=None)
    top, bottom = int(timeline.y), int(timeline.y + timeline.h)

    s.step("a drag held at the top scrolls to the first answer")
    end = h.wait(f"Last words of {TURNS}.", role=None)
    x, right = int(end.x) + 1, int(end.x + end.w) - 4
    middle = int(end.center[1])
    h.gui("down", str(right), str(middle))
    h.gui("up", str(x), str(top + 4), "--keep")
    stopped()
    h.shot("top")
    # Let go outside the timeline, over the sidebar.
    h.gui("up", "60", str(top + 4))
    h.settle()
    h.key("ctrl+c")
    h.settle()
    s.expect(h.clipboard() == whole, "every answer, and nothing else, copied", h.clipboard()[:300])

    s.step("Escape clears it, and the pointer selects no more")
    h.key("Escape")
    h.gui("move", str(x + 40), str(bottom - 200))
    h.settle()
    h.gui("clip-text", "untouched")
    h.key("ctrl+c")
    h.settle()
    s.expect(h.clipboard() == "untouched", "nothing to copy", h.clipboard()[:100])

    s.step("a drag held at the bottom scrolls to the last answer")
    first = h.wait("1. Part 1", role=None)
    h.gui("down", str(int(first.x) + 1), str(int(first.center[1])))
    h.gui("up", str(right), str(bottom - 4), "--keep")
    stopped()
    h.gui("up", str(right), str(bottom - 4))
    h.settle()
    h.shot("bottom")
    h.key("ctrl+c")
    h.settle()
    s.expect(h.clipboard() == whole, "the same words the other way", h.clipboard()[-300:])

    s.step("turning back shrinks it again")
    h.key("Escape")
    end = h.wait(f"Last words of {TURNS}.", role=None)
    middle = int(end.center[1])
    h.gui("down", str(x), str(middle))
    h.gui("up", str(x), str(top + 4), "--keep")
    time.sleep(0.6)
    h.gui("up", str(x), str(bottom - 4), "--keep")
    stopped()
    h.gui("up", str(right + 60), str(middle))
    h.settle()
    h.key("ctrl+c")
    h.settle()
    s.expect(h.clipboard() == f"Last words of {TURNS}.", "only the last line", h.clipboard()[:200])
    h.key("Escape")
