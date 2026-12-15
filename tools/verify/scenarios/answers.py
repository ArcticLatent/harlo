"""Answers: Markdown blocks (paragraphs, a heading, code, a list, a table)
read as text; thoughts and tool calls are counted on one line under the
answer, which opens to a row each; a long answer streams in."""

import re

from _common import open_project_session, send


def counted(e):
    """Whether `e` is the line counting a turn's steps, such as "2 steps · 4 s"."""
    return re.match(r"\d+ steps?( ·|$)", e.label)


def run(h, s):
    open_project_session(h, title="Answers")

    s.step("tool calls are counted on one line")
    send(h, 'tool glob {"pattern":"*.txt"} ;; tool read {"path":"a.txt"} ;; say read them both')
    h.wait_says("read them both", timeout=30)
    h.wait(None, role="Button", timeout=10, where=counted)
    s.expect(not h.find("Searched"), "the steps are folded")
    h.shot("folded")
    h.click(None, where=counted)
    h.wait("Searched", timeout=10)
    h.wait("a.txt", timeout=10)
    h.shot("unfolded")

    s.step("a long answer streams in")
    send(h, "think planning the reply | pace 15 | long 3")
    h.wait("Stop", timeout=20)
    h.shot("streaming")
    h.wait_gone("Stop", timeout=60)
    texts = h.texts()
    s.expect(any("Harlo keeps the transcript readable" in t for t in texts), "the prose", texts[:8])
    h.shot("streamed")
