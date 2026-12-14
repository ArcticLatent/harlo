import HarloKit
import SwiftUI

/// The thinking level, and while it works whether a message steers the
/// run or waits for it, in one menu.
struct ComposerOptions: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    let session: OpenSession
    /// The thinking levels its model has.
    let levels: [String]

    var body: some View {
        if session.busy || !levels.isEmpty {
            Menu {
                if session.busy {
                    Picker(selection: Bindable(session).steer) {
                        Text("Steer the current run").tag(true)
                        Text("Queue for after it").tag(false)
                    } label: {
                        Label("Messages: \(session.steer ? "Steer" : "Queue")", systemImage: session.steer ? "arrow.turn.down.right" : "text.line.last.and.arrowtriangle.forward")
                    }
                    .pickerStyle(.menu)
                }
                if !levels.isEmpty {
                    Picker(selection: Binding(get: { session.info.thinking }, set: { l in Task { await model.setThinking(l) } })) {
                        ForEach(levels, id: \.self) { Text($0.capitalized).tag($0) }
                    } label: {
                        Label("Thinking: \(session.info.thinking.capitalized)", systemImage: "brain")
                    }
                    .pickerStyle(.menu)
                }
            } label: {
                Image(systemName: "slider.horizontal.3")
                    .toolButton(p)
            }
            .accessibilityLabel("Options: \(session.busy ? (session.steer ? "messages steer the run, " : "messages wait for the run, ") : "")thinking \(session.info.thinking)")
        }
    }
}
