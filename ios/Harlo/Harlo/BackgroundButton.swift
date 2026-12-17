import HarloKit
import SwiftUI

/// Sends the command the agent waits for to the background: it keeps
/// running, and the agent goes on.
struct BackgroundButton: View {
    @Environment(HarloModel.self) private var model
    /// On its way to harlo.
    @State private var moving = false

    var body: some View {
        Button("Background", action: move)
            .buttonStyle(LinkButtonStyle())
            .fixedSize()
            .disabled(moving)
            .opacity(moving ? 0.55 : 1)
            .accessibilityLabel("Send to the background")
            .accessibilityHint("The command keeps running and the agent goes on")
    }

    private func move() {
        moving = true
        Task {
            await model.sendToBackground()
            moving = false
        }
    }
}
