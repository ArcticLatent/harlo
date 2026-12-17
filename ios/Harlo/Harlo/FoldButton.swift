import HarloKit
import SwiftUI

/// Opens and folds something in the conversation: all of `label` is the
/// button, and VoiceOver says whether it's open.
struct FoldButton<Label: View>: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let key: String
    let session: OpenSession
    @ViewBuilder let label: Label

    var body: some View {
        Button(action: toggle) {
            label
                .frame(minHeight: Transcript.touch)
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityValue(session.isOpen(key) ? "Open" : "Folded")
    }

    private func toggle() {
        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.18)) { session.toggle(key) }
    }
}
