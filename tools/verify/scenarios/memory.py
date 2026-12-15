"""Direct agent saves, manual project and global notes, filters, delete and undo."""

from _common import bars, close_sheet, open_project_session, send, settings


def run(h, s):
    session = open_project_session(h, title="Cache choice")
    project = h.api("GET", f"/api/session/{session}")["data"]["projectID"]

    def notes():
        return h.api("GET", f"/harlo/notes?projectID={project}")["data"]

    s.step("turn on memory for this server")
    settings(h, "Memory")
    h.wait_says("Memory is off on this server.")
    h.shot("disabled")
    h.click("Allow memory on this server", role="Checkbox")
    h.until("memory enabled", lambda: h.api("GET", "/harlo/memory")["enabled"])
    close_sheet(h)
    s.step("the open Memory panel picks up the agent’s project decision")
    h.click("Memory", where=bars(h))
    h.wait("Add memory", role="Button")
    send(h, 'tool memory_save {"content":"Cache in SQLite.","scope":"project","section":"Storage"} ;; say Kept.')
    h.wait_says("Kept.", timeout=30)
    h.until("saved note", lambda: len(notes()) == 1)
    s.expect(notes()[0]["source"]["session"] == session, "source session retained")
    h.wait("Edit: Cache in SQLite.", role="Button")
    h.shot("memory-panel")
    h.click("Manage memory")
    h.wait("Edit Markdown", role="Button")
    h.wait_says("Storage")
    h.click("Edit: Cache in SQLite.")
    h.fill("Note", "Cache in SQLite, one file per project.")
    h.click("A standing convention", role="Checkbox")
    h.click("Save note")
    h.wait_says("Standing convention")
    s.expect(notes()[0]["standing"], "marked as a convention")
    s.step("manual entry, search by section and filter by scope")
    h.click("Add note")
    h.click("Global")
    h.fill("Section", "Preferences")
    h.fill("Note", "Use metric units.")
    h.click("Save note")
    h.wait_says("Use metric units.")
    h.shot("managed")
    h.click("Project (1)")
    h.wait_gone("Edit: Use metric units.", role="Button")
    h.click("All (2)")
    h.fill("Search memory", "preferences")
    h.wait_says("Use metric units.")
    h.wait_gone("Edit: Cache in SQLite, one file per project.", role="Button")
    h.fill("Search memory", "")
    h.click("Select all")
    h.wait_says("2 selected")
    h.shot("selected")
    s.step("bulk delete then undo restores the file and its scopes")
    h.click("Delete selected")
    h.wait_says("No notes in this file.")
    s.expect(not notes(), "deleted both")
    row = h.wait("Edit Markdown", role="Button")
    h.click("Undo", where=lambda e: abs(e.y - row.y) < 5)
    h.wait_says("Use metric units.")
    s.expect({n["scope"] for n in notes()} == {"project", "user"}, "restored both scopes")

    s.step("a stale edit cannot overwrite another client's Markdown")
    h.click("Edit: Use metric units.")
    h.fill("Note", "Use whole meters.")
    path = "/harlo/memory/workspace"
    file = h.api("GET", path)
    edited = file["raw"] + "\n- Keep the conversion table.\n"
    h.api("PUT", path, {
        "agent": file["agent"], "path": file["path"], "expected": file["raw"],
        "change": {"action": "write", "content": edited},
    })
    h.click("Save note")
    h.wait_says("This memory file changed.")
    s.expect(h.api("GET", path)["raw"] == edited, "other client's edit kept")
    h.click("Cancel")
    h.click("Refresh")
    h.element("Keep the conversion table.", "Text", 0)
    h.wait_says("Keep the conversion table.")
