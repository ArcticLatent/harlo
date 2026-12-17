import HarloKit
import SwiftUI

/// A shell command you ran in the session: the command, and what it
/// printed once opened.
struct CommandRow: View {
    @Environment(\.palette) private var p
    let row: Row
    let session: OpenSession

    var body: some View {
        let open = session.isOpen(row.key)
        VStack(alignment: .leading, spacing: 0) {
            FoldButton(key: row.key, session: session) {
                HStack(spacing: 8) {
                    LineIcon(symbol: "terminal")
                    Text("You ran")
                        .scaledFont(14.5)
                        .foregroundStyle(Color(p.muted))
                        .fixedSize()
                    Text(row.subtitle)
                        .scaledFont(13, code: 13, isCode: true)
                        .foregroundStyle(Color(p.foreground))
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    if row.state == "error" {
                        Text(row.result.isEmpty ? "Failed" : row.result)
                            .scaledFont(13.5)
                            .foregroundStyle(Color(p.error))
                            .lineLimit(1)
                    }
                    FoldMark(open: open)
                }
                .padding(.horizontal, Transcript.inset)
            }
            if open {
                WorkLine()
                ToolOutput(row: row, command: row.command.isEmpty ? row.subtitle : row.command)
            }
        }
        .clipShape(.rect(cornerRadius: Corner.large))
        .card(p, radius: Corner.large)
    }
}
