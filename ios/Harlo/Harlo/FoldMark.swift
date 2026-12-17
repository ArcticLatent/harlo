import HarloKit
import SwiftUI

/// The arrow after something that opens: right, or down once it's open.
struct FoldMark: View {
    @Environment(\.palette) private var p
    let open: Bool

    var body: some View {
        Image(systemName: "chevron.right")
            .scaledFont(11, .semibold)
            .foregroundStyle(Color(p.muted))
            .rotationEffect(.degrees(open ? 90 : 0))
            .accessibilityHidden(true)
    }
}
