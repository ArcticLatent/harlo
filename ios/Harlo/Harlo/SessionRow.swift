import HarloKit
import SwiftUI

/// A session in the list, as the desktop's sidebar has it: its state as a
/// dot, its name, its model and branch under it, and its state in words
/// (what it waits for under the name, the rest at the end).
struct SessionRow: View {
    @Environment(\.palette) private var p
    @Environment(\.dynamicTypeSize) private var typeSize
    let session: SessionSummary
    /// Finished since you looked, or marked unread.
    var unread = false
    /// Its project shows (in a list not grouped by project).
    var showProject = false
    @State private var now = Date.now

    /// At the largest text sizes the name gets the row, and its state goes
    /// under it.
    var stacked: Bool { typeSize.isAccessibilitySize }

    var working: Bool { ["busy", "starting"].contains(session.status) }

    /// What it waits for, under its name: an approval, or an answer.
    var needs: String? {
        guard session.status == "input" else { return nil }
        if session.requests.contains(where: \.approval) { return "Needs your approval" }
        return session.requests.isEmpty ? "Needs you" : "Needs your answer"
    }

    /// Its state at the row's end: running, or done (stopped) and when.
    var state: (words: String, color: RGBA) {
        if working { return ("Running", p.info) }
        let ago = Style.ago(session.modified, now: now)
        let done = session.status == "exited" ? "Stopped" : "Done"
        return (ago.isEmpty ? done : "\(done) · \(ago)", unread ? p.primary : p.muted)
    }

    var dot: RGBA {
        if working { return p.info }
        if session.status == "input" { return p.warning }
        if unread { return p.primary }
        return session.status == "exited" ? p.error : p.muted.mix(p.background, 0.25)
    }

    /// Its model as people say it, its branch, and how it ended.
    var facts: String {
        var out: [String] = []
        if showProject, !session.project.isEmpty { out.append(session.project) }
        if !session.modelName.isEmpty { out.append(ModelChoice.said(session.modelName)) }
        if !session.branch.isEmpty { out.append(session.branch) }
        if !session.settled.isEmpty { out.append(session.settled) }
        return out.joined(separator: " · ")
    }

    @ViewBuilder var stateWords: some View {
        if needs == nil {
            Text(state.words)
                .scaledFont(13.5, working ? .medium : .regular)
                .foregroundStyle(Color(state.color))
                .lineLimit(1)
        }
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            PulsingDot(color: dot, pulsing: working)
                // (On the name's first line.)
                .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 1 }
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 5) {
                    if session.pinned {
                        Image(systemName: "pin.fill")
                            .scaledFont(10)
                            .foregroundStyle(Color(p.muted))
                            .accessibilityLabel("Pinned")
                    }
                    Text(session.title.isEmpty ? "New session" : session.title)
                        .scaledFont(16.5, unread ? .semibold : .medium)
                        .foregroundStyle(Color(p.strong))
                        .lineLimit(stacked ? 4 : 2)
                        .multilineTextAlignment(.leading)
                }
                if let needs {
                    Text(needs)
                        .scaledFont(13.5, .medium)
                        .foregroundStyle(Color(p.warning))
                } else if !facts.isEmpty {
                    Text(facts)
                        .scaledFont(13.5)
                        .foregroundStyle(Color(p.muted))
                        .lineLimit(1)
                }
                if stacked { stateWords }
            }
            Spacer(minLength: 8)
            if !stacked { stateWords }
        }
        .padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}
