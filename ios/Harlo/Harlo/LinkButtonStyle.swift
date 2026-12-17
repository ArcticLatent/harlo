import HarloKit
import SwiftUI

/// Words that act, in the accent: a small line with a finger's height.
struct LinkButtonStyle: ButtonStyle {
    @Environment(\.palette) private var p

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaledFont(14, .medium)
            .foregroundStyle(Color(p.primary))
            .opacity(configuration.isPressed ? 0.6 : 1)
            .frame(minHeight: Transcript.touch)
            .contentShape(.rect)
    }
}
