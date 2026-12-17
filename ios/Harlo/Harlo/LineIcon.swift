import HarloKit
import SwiftUI

/// The icon at the start of a line, in a column that grows with the text
/// size, so the words after it line up.
struct LineIcon: View {
    @Environment(\.palette) private var p
    @ScaledMetric(relativeTo: .footnote) private var width = Transcript.mark
    let symbol: String
    /// Its colour (nil: muted).
    var tint: RGBA?

    var body: some View {
        Image(systemName: symbol)
            .scaledFont(13)
            .foregroundStyle(Color(tint ?? p.muted))
            .frame(width: width)
            .accessibilityHidden(true)
    }
}
