import HarloKit
import SwiftUI

/// What a turn that's over did, in one box: the files it changed, or what
/// it did when it changed none, and its steps once opened.
struct WorkBox: View {
    @Environment(\.palette) private var p
    let work: Work
    let session: OpenSession
    var openChanges: () -> Void

    var body: some View {
        let files = work.files
        let steps = work.steps
        VStack(alignment: .leading, spacing: 0) {
            WorkHead(work: work, files: files, steps: steps, session: session)
            if let file = files.first, files.count == 1 {
                if session.isOpen(work.key(for: file)) {
                    FileChanges(file: file, openChanges: session.git ? openChanges : nil)
                }
            } else if files.count > 1 {
                WorkLine()
                WorkFiles(work: work, files: files, session: session, openChanges: session.git ? openChanges : nil)
            }
            if session.isOpen(work.id) {
                WorkLine()
                WorkSteps(steps: steps, session: session)
                    .padding(.horizontal, Transcript.inset)
                    .padding(.vertical, 2)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipShape(.rect(cornerRadius: Corner.large))
        .card(p, radius: Corner.large)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("work")
    }
}
