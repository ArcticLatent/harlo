import HarloKit
import SwiftUI

/// What the agent does now, at the conversation's end: one line that
/// changes in place, with how long that has gone on. Pressed, the steps so
/// far. A command it waits for can go to the background from here.
struct LiveLine: View {
    @ScaledMetric(relativeTo: .footnote) private var mark = Transcript.mark
    let doing: Doing
    let work: Work
    let session: OpenSession

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                if work.rows.isEmpty {
                    LiveWords(doing: doing, open: nil)
                        .frame(minHeight: Transcript.touch)
                } else {
                    FoldButton(key: work.id, session: session) {
                        LiveWords(doing: doing, open: session.isOpen(work.id))
                    }
                    .accessibilityHint("Shows the steps so far")
                }
                Spacer(minLength: 0)
                if !session.backgroundCall.isEmpty { BackgroundButton() }
            }
            if session.isOpen(work.id), !work.rows.isEmpty {
                WorkSteps(steps: work.steps, session: session)
                    .padding(.leading, mark + 8)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("live")
    }
}
