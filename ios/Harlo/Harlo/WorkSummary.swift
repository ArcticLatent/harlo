import HarloKit
import SwiftUI

/// What work that changed no file did, in a few words.
struct WorkSummary: View {
    @Environment(\.palette) private var p
    let work: Work
    var lines: Int? = 1

    var body: some View {
        let summary = work.summary
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            LineIcon(symbol: summary.symbol)
            Text(summary.words)
                .scaledFont(15)
                .foregroundStyle(Color(p.foreground))
                .lineLimit(lines)
                .multilineTextAlignment(.leading)
        }
    }
}
