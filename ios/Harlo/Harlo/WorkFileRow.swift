import HarloKit
import SwiftUI

/// A file a turn changed: its name, folder and counts; pressed, what
/// changed in it.
struct WorkFileRow: View {
    @Environment(\.palette) private var p
    @Environment(\.dynamicTypeSize) private var typeSize
    let work: Work
    let file: ChangedFile
    let session: OpenSession
    var openChanges: (() -> Void)?

    var body: some View {
        let key = work.key(for: file)
        let open = session.isOpen(key)
        VStack(alignment: .leading, spacing: 0) {
            FoldButton(key: key, session: session) {
                HStack(spacing: 8) {
                    LineIcon(symbol: "doc.text")
                    Text(file.name)
                        .scaledFont(15)
                        .foregroundStyle(Color(p.foreground))
                        .lineLimit(typeSize.isAccessibilitySize ? 2 : 1)
                        .multilineTextAlignment(.leading)
                        .layoutPriority(1)
                    // (At the largest sizes the name needs its room.)
                    if !file.folder.isEmpty && !typeSize.isAccessibilitySize {
                        Text(file.folder)
                            .scaledFont(13)
                            .foregroundStyle(Color(p.muted))
                            .lineLimit(1)
                            .truncationMode(.head)
                    }
                    Spacer(minLength: 4)
                    ChangeCounts(added: file.added, removed: file.removed)
                    FoldMark(open: open)
                }
                .padding(.horizontal, Transcript.inset)
            }
            .accessibilityHint("Shows what changed")
            if open {
                FileChanges(file: file, openChanges: openChanges)
            }
        }
    }
}
