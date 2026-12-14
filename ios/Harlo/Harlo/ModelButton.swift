import HarloKit
import SwiftUI

/// The session's model as a square button; tap to pick another. (Its name
/// is in the picker and read out.)
struct ModelButton: View {
    @Environment(\.palette) private var p
    let session: OpenSession
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            Image(systemName: "cpu")
                .toolButton(p)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Model: \(session.model.isEmpty ? "default" : session.model)")
    }
}
