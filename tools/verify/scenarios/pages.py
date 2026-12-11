"""The Keyboard shortcuts and Stats pages open from the bar along the bottom and close
with Escape."""

from _common import bars


def run(h, s):
    s.step("keyboard shortcuts")
    h.click("Keyboard shortcuts", where=bars(h))
    h.wait("Start a new session", timeout=10)
    h.shot("shortcuts")
    # The editor's keys are on a page under it.
    h.click("Session, editor and terminal", role="Button")
    h.element("Save the file", "Text", 0)
    h.shot("shortcuts-end")
    h.key("Escape")
    h.wait_gone("Start a new session")

    s.step("stats")
    h.click("Stats", where=bars(h))
    h.wait("All time", timeout=10)
    h.settle(1.5)
    h.shot("stats")
    h.key("Escape")
    h.wait_gone("All time")
