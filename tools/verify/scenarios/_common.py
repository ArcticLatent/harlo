"""What several scenarios do: open a session in the sandbox's project, send
a script to the scripted model, open a Settings section.

The scripted model (tools/fake-model.py) runs what a prompt says: steps
separated by ";;", parts by " | ", such as `say hi`, `think …`,
`tool edit {…}`, `long 3` or `pace 40`.
"""

from driver import Failed
COMPOSER_NEW = "Ask, or describe what to build · Tab switches agents"
COMPOSER = "Send a message to continue this session…"


def sidebar(e):
    """Whether an element is in the sidebar (left of the sessions' column)."""
    return e.x < 340


def open_project_session(h, title=None):
    """Makes a session in the sandbox's project through the server and opens
    it from the sidebar; returns its ID."""
    created = h.api("POST", "/api/session", {"location": {"directory": h.project}})["data"]
    if title:
        h.api("PATCH", f"/api/session/{created['id']}", {"title": title})
    name = title or "Untitled session"
    # The row can still be changing as the new session arrives, which can
    # swallow a click; a second one opens it.
    h.wait(name, role=None, where=sidebar, timeout=15)
    h.settle(0.5)
    for attempt in range(2):
        h.click(name, role=None, where=sidebar)
        try:
            h.wait(None, role="TextInput", where=composer, timeout=8 if attempt == 0 else 15)
            break
        except Failed:
            if attempt == 1:
                raise
    return created["id"]


def composer(e):
    """Whether an element is a session's composer, idle or busy."""
    return e.role == "TextInput" and (e.label.startswith("Send a message") or
                                      e.label.startswith("Queue") or "Ctrl+Enter" in e.label
                                      # (As a Mac writes it.)
                                      or "⌘Enter" in e.label
                                      or e.label == COMPOSER_NEW)


def send(h, script, composer_label=None):
    """Types `script` into the composer (the session's, or the start
    screen's) and sends it with Enter."""
    if composer_label:
        h.fill(composer_label, script)
    else:
        h.fill(None, script, where=composer)
    h.key("Return")


# Settings' groups, and the sections each one lists.
SETTINGS_GROUPS = {
    "Desktop": ("General", "Appearance", "Notifications", "Shortcuts", "Voice", "Browser", "About"),
    "Projects & Git": ("Projects", "Git", "Schedules"),
    "Models & providers": ("Providers", "Models", "Local models"),
    "Agent behavior": ("Agents", "Tools for agents", "Memory", "Experimental"),
    "Extensions": ("MCP", "Skills", "Plugins"),
    "Connections": ("Server", "Phone"),
}


def bars(h):
    """Matches what is on the row of panel tabs over the chat or on the bar
    along the bottom: not in the sidebar, a session's tab or the content."""
    return lambda e: (40 < e.y < 85 and e.x > 60) or e.y > h.size[1] - 45


def settings(h, section):
    """Opens Settings at `section`, opening its group first when it's folded."""
    if not h.find("Search settings", role="TextInput"):
        h.click("Settings", where=lambda e: e.y > h.size[1] - 45)
        h.wait("Search settings", role="TextInput")
    listed = lambda e: e.x > 20 and e.w > 100 and e.h <= 32
    if not h.find(section, role="Button", where=listed):
        group = next(g for g, sections in SETTINGS_GROUPS.items() if section in sections)
        h.click(group, role="Button")
        h.wait(section, role="Button", where=listed)
    h.click(section, role="Button", where=listed)


def close_sheet(h):
    h.key("Escape")
    h.wait_gone("Search settings", role="TextInput")
