import SwiftUI

/// A Settings section's note under it, at the page's margin.
struct SettingsFooter: View {
    let text: String

    var body: some View {
        Text(text)
            .listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0))
    }
}
