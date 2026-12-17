import HarloKit
import SwiftUI

/// What a turn changed in a file, right in its box: each edit's lines with
/// their numbers, a long one's first until asked for, and the way to all
/// the changes.
struct FileChanges: View {
    @Environment(\.palette) private var p
    let file: ChangedFile
    var openChanges: (() -> Void)?
    @State private var whole = false
    @AppStorage(CodeWrap.key) private var wrap = true

    /// Longer than this folds, to its first `shown` lines.
    static let long = 40
    static let shown = 24

    var body: some View {
        let lines = Array(file.edits.joined(separator: [ChangedLine(.gap)]))
        let folded = !whole && lines.count > Self.long
        VStack(alignment: .leading, spacing: 0) {
            CodeScroll(wrap: wrap) {
                VStack(alignment: .leading, spacing: 0) {
                    let digits = lines.compactMap(\.number).max().map { String($0).count } ?? 0
                    ForEach(Array((folded ? Array(lines.prefix(Self.shown)) : lines).enumerated()), id: \.offset) { _, line in
                        FileChangeLine(line: line, digits: digits, wrap: wrap)
                    }
                }
                .padding(.vertical, 6)
            }
            .background(Color(p.codeBackground))
            if file.cut {
                Text("The rest is in Harlo on your computer")
                    .scaledFont(13)
                    .foregroundStyle(Color(p.muted))
                    .padding(.horizontal, Transcript.inset)
                    .padding(.vertical, 8)
            }
            if lines.count > Self.long || openChanges != nil {
                HStack {
                    if lines.count > Self.long {
                        Button(whole ? "Show less" : "Show all \(lines.count) lines", action: toggle)
                    }
                    Spacer(minLength: 8)
                    if let openChanges {
                        Button("Open in Changes", action: openChanges)
                    }
                }
                .buttonStyle(LinkButtonStyle())
                .padding(.horizontal, Transcript.inset)
            }
        }
        .overlay(alignment: .top) { WorkLine() }
    }

    private func toggle() { whole.toggle() }
}
