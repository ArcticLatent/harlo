import HarloKit
import SwiftUI

/// How many steps a turn took and how long, what failed first in red, and
/// the arrow that says they open ("1 failed · 4 steps · 23 s ›").
struct StepsCount: View {
    @Environment(\.palette) private var p
    let work: Work
    let steps: [WorkStep]
    let open: Bool

    var body: some View {
        let line = Work.line(steps, took: work.took)
        HStack(spacing: 6) {
            if !line.failed.isEmpty {
                Text(line.failed).foregroundStyle(Color(p.error))
            }
            Text(line.words).foregroundStyle(Color(p.muted))
            FoldMark(open: open)
        }
        .scaledFont(13.5)
        .monospacedDigit()
        .accessibilityElement(children: .combine)
    }
}
