import HarloKit
import SwiftUI

/// The first line of a turn's box: what came of it, and how many steps it
/// took, which opens them. Too long for one line, the steps go under it.
struct WorkHead: View {
    @ScaledMetric(relativeTo: .footnote) private var mark = Transcript.mark
    let work: Work
    let files: [ChangedFile]
    let steps: [WorkStep]
    let session: OpenSession

    var body: some View {
        if files.isEmpty {
            // Nothing to open but the steps: all of it opens them.
            FoldButton(key: work.id, session: session) {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) {
                        WorkSummary(work: work)
                        Spacer(minLength: 8)
                        StepsCount(work: work, steps: steps, open: session.isOpen(work.id))
                    }
                    VStack(alignment: .leading, spacing: 3) {
                        WorkSummary(work: work, lines: nil)
                        StepsCount(work: work, steps: steps, open: session.isOpen(work.id))
                            .padding(.leading, mark + 8)
                    }
                    .padding(.vertical, 11)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.horizontal, Transcript.inset)
            }
        } else {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 0) {
                    WorkResult(work: work, files: files, session: session)
                    Spacer(minLength: 8)
                    stepsButton
                }
                VStack(alignment: .leading, spacing: 0) {
                    WorkResult(work: work, files: files, session: session, wraps: true)
                    stepsButton
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, Transcript.inset)
        }
    }

    private var stepsButton: some View {
        FoldButton(key: work.id, session: session) {
            StepsCount(work: work, steps: steps, open: session.isOpen(work.id))
        }
    }
}
