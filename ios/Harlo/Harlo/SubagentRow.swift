import HarloKit
import SwiftUI

/// A subagent the agent started: who, its task and how it's going; it
/// opens the session it works in.
struct SubagentRow: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    let row: Row

    /// "Subagent: explore" is "Explore".
    private var name: String {
        let name = row.title.split(separator: ":", maxSplits: 1).last.map { $0.trimmingCharacters(in: .whitespaces) } ?? row.title
        return name.prefix(1).uppercased() + name.dropFirst()
    }

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                if row.state == "running" {
                    LineSpinner()
                } else {
                    LineIcon(symbol: row.state == "error" ? "exclamationmark.circle" : "person.2", tint: row.state == "error" ? p.error : p.muted)
                }
                Text(name)
                    .scaledFont(15, .medium)
                    .foregroundStyle(Color(p.strong))
                    .layoutPriority(1)
                Text(row.subtitle)
                    .scaledFont(14.5)
                    .foregroundStyle(Color(p.muted))
                    .lineLimit(1)
                Spacer(minLength: 4)
                if !row.child.isEmpty { FoldMark(open: false) }
            }
            .padding(.horizontal, Transcript.inset)
            .frame(minHeight: Transcript.touch)
            .card(p, radius: Corner.large)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(row.child.isEmpty)
        .accessibilityValue(row.state == "running" ? "" : row.state == "error" ? "Failed" : "Done")
        .accessibilityHint(row.child.isEmpty ? "" : "Opens the subagent's session")
    }

    private func open() { model.openChild(row.child, title: row.subtitle) }
}
