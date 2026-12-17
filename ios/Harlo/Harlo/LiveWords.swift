import HarloKit
import SwiftUI

/// The words of the live line: a spinner, or what it waits for; what it
/// does and to what; and for how long.
struct LiveWords: View {
    @Environment(\.palette) private var p
    @Environment(\.dynamicTypeSize) private var typeSize
    let doing: Doing
    /// Whether the steps are open (nil: there are none).
    let open: Bool?

    var body: some View {
        // (At the largest sizes its words need the line for themselves.)
        let words = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
            : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 6))
        HStack(spacing: 8) {
            if doing.waits.isEmpty {
                LineSpinner()
            } else {
                LineIcon(symbol: doing.waits, tint: p.warning)
            }
            words {
                Text(doing.verb)
                    .scaledFont(15, .medium)
                    .foregroundStyle(Color(doing.waits.isEmpty ? p.strong : p.warning))
                    .lineLimit(1)
                    .layoutPriority(1)
                if !doing.object.isEmpty {
                    Text(doing.object)
                        .scaledFont(14.5, code: 13, isCode: doing.isCode)
                        .foregroundStyle(Color(p.muted))
                        .lineLimit(1)
                }
                if doing.since > 0 {
                    TimelineView(.periodic(from: .now, by: 1)) { context in
                        Text(Style.spent(since: doing.since, now: context.date))
                            .scaledFont(13.5)
                            .monospacedDigit()
                            .foregroundStyle(Color(p.muted))
                            .fixedSize()
                    }
                }
            }
            if let open { FoldMark(open: open) }
        }
    }
}
