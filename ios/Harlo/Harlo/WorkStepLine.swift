import HarloKit
import SwiftUI

/// A step in words: "Ran  cargo test". At the largest text sizes the
/// object goes under its verb.
struct WorkStepLine: View {
    @Environment(\.palette) private var p
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .subheadline) private var verbWidth = 64.0
    let step: WorkStep
    /// Whether it's open (nil: it doesn't open).
    let open: Bool?

    var body: some View {
        let stacked = typeSize.isAccessibilitySize
        let layout = stacked ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
            : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 8))
        HStack(spacing: 8) {
            layout {
                Text(step.verb)
                    .scaledFont(14)
                    .foregroundStyle(Color(step.failed ? p.error : p.muted))
                    .frame(width: stacked ? nil : verbWidth, alignment: .leading)
                Text(step.object)
                    .scaledFont(14.5, code: 13, isCode: step.isCode)
                    .foregroundStyle(Color(p.foreground))
                    // (One that opens shows the rest there; the others here.)
                    .lineLimit(!stacked && step.opens && (step.isCode || step.row.kind == "thinking") ? 1 : 3)
                    .multilineTextAlignment(.leading)
            }
            Spacer(minLength: 4)
            if let open { FoldMark(open: open) }
        }
        .padding(.vertical, stacked ? 8 : 0)
    }
}
