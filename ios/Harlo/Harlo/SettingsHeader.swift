import HarloKit
import SwiftUI

/// A Settings section's heading, in the accent, as the desktop's.
struct SettingsHeader: View {
    @Environment(\.palette) private var p
    let text: String

    var body: some View {
        Text(text)
            .scaledFont(14, .semibold)
            .foregroundStyle(Color(p.primary))
            .textCase(nil)
            // (At the page's margin, with its rows.)
            .listRowInsets(EdgeInsets(top: 22, leading: 0, bottom: 6, trailing: 0))
    }
}
