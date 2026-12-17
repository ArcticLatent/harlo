import HarloKit
import SwiftUI

/// The files a turn changed, at the start of its box: the one file, which
/// opens what changed in it, or how many.
struct WorkResult: View {
    @Environment(\.palette) private var p
    let work: Work
    let files: [ChangedFile]
    let session: OpenSession
    /// On a line of its own: a long name may take two.
    var wraps = false

    var body: some View {
        if files.count == 1, let file = files.first {
            FoldButton(key: work.key(for: file), session: session) {
                HStack(spacing: 8) {
                    LineIcon(symbol: "doc.text")
                    Text(file.name)
                        .scaledFont(15, .medium)
                        .foregroundStyle(Color(p.strong))
                        .lineLimit(wraps ? 2 : 1)
                        .multilineTextAlignment(.leading)
                    ChangeCounts(added: file.added, removed: file.removed)
                }
            }
            .accessibilityHint("Shows what changed")
        } else {
            HStack(spacing: 8) {
                Text("\(files.count) files changed")
                    .scaledFont(15, .medium)
                    .foregroundStyle(Color(p.strong))
                ChangeCounts(added: files.reduce(0) { $0 + $1.added }, removed: files.reduce(0) { $0 + $1.removed })
            }
            .frame(minHeight: wraps ? Transcript.line : Transcript.touch)
            .accessibilityElement(children: .combine)
        }
    }
}
