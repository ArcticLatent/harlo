import HarloKit
import SwiftUI

/// One step: what was done in a narrow column, then to what; opened, what
/// it ran, thought, or why it failed. Pictures it looked at show small.
struct WorkStepRow: View {
    @Environment(\.palette) private var p
    let step: WorkStep
    let session: OpenSession

    var body: some View {
        let open = session.isOpen(step.id)
        VStack(alignment: .leading, spacing: 0) {
            if step.opens {
                FoldButton(key: step.id, session: session) {
                    WorkStepLine(step: step, open: open)
                }
            } else {
                WorkStepLine(step: step, open: nil)
                    .frame(minHeight: Transcript.line)
                    .accessibilityElement(children: .combine)
            }
            if !step.row.images.isEmpty {
                PictureStrip(paths: step.row.images, side: 72)
                    .padding(.bottom, 10)
            }
            if open {
                WorkStepDetail(step: step)
                    .padding(.bottom, 12)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
