import HarloKit
import SwiftUI

/// A session in the Sessions list, with its swipe and long-press actions.
struct SessionListRow: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    let session: SessionSummary
    /// Its project shows (in a list not grouped by project).
    var showProject = false
    var rename: (SessionSummary) -> Void

    var body: some View {
        let s = session
        let unread = model.isUnread(s)
        Button {
            model.open(s)
        } label: {
            SessionRow(session: s, unread: unread, showProject: showProject)
        }
        .buttonStyle(.plain)
        .plainRow(top: 0, bottom: 0)
        .swipeActions(edge: .trailing) {
            Button {
                Task { await model.archive(s) }
            } label: {
                Label("Archive", systemImage: "archivebox")
            }
            .tint(Color(p.muted))
        }
        .swipeActions(edge: .leading) {
            Button {
                Task { await model.pin(s, !s.pinned) }
            } label: {
                Label(s.pinned ? "Unpin" : "Pin", systemImage: s.pinned ? "pin.slash" : "pin")
            }
            .tint(Color(p.primary))
            Button {
                model.markUnread(s, !unread)
            } label: {
                Label(unread ? "Read" : "Unread", systemImage: unread ? "envelope.open" : "envelope.badge")
            }
            .tint(Color(p.info))
        }
        .contextMenu {
            Button {
                rename(s)
            } label: {
                Label("Rename", systemImage: "pencil")
            }
            Button {
                Task { await model.pin(s, !s.pinned) }
            } label: {
                Label(s.pinned ? "Unpin" : "Pin", systemImage: s.pinned ? "pin.slash" : "pin")
            }
            Button {
                model.markUnread(s, !unread)
            } label: {
                Label(unread ? "Mark as read" : "Mark as unread", systemImage: unread ? "envelope.open" : "envelope.badge")
            }
            Button {
                Task { await model.archive(s) }
            } label: {
                Label("Archive", systemImage: "archivebox")
            }
        }
    }
}
