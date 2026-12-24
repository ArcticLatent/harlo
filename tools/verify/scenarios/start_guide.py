"""First start: the setup guide opens on its own and walks through its
steps (providers, git, theme); skipped, it doesn't come back after a
restart, nor when Harlo can't read what it saved."""

import os

PREFERENCES = {"setup_done": False}


def run(h, s):
    s.step("the guide opens on its own")
    h.wait("Set up Harlo", timeout=20)
    s.expect(h.find("Browse providers", role="Button"), "the Providers step first",
             h.texts()[:20])
    h.shot("providers")

    for step in ("Git", "Theme"):
        s.step(f"the {step} step")
        h.click("Next")
        h.settle(0.6)
        h.shot(step.lower())

    s.step("skipped, it stays closed")
    h.click("Skip setup")
    h.wait_gone("Set up Harlo")
    h.restart()
    h.settle(2)
    s.expect(not h.shows("Set up Harlo"), "no guide after a restart")

    s.step("settings that can't be read aren't a first start")
    h.kill()
    saved = os.path.join(h.info["gui_root"], "state", "harlo", "harlo.db")
    s.expect(os.path.exists(saved), "Harlo's database", saved)
    for beside in ("-wal", "-shm"):
        if os.path.exists(saved + beside):
            os.remove(saved + beside)
    with open(saved, "wb") as file:
        file.write(b"not a database")
    h.revive()
    h.wait_says("Harlo couldn't read its settings")
    s.expect(not h.shows("Set up Harlo"), "no guide over what went wrong")
    h.shot("unreadable")
