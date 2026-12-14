import HarloKit
import SwiftUI

/// A new session's agent and model, as two square buttons, each a menu.
/// (Used before first, then every model the agent offers; another
/// machine's agent picks its own.)
struct AgentModelMenu: View {
    @Environment(\.palette) private var p
    let choices: NewSessionChoices
    let place: SessionPlace
    @Binding var agent: String
    @Binding var modelId: String
    /// "Default model", or the project's own for this agent.
    let defaultModel: String

    var body: some View {
        let c = choices
        let remote = !c.host(place).isEmpty
        let agentName = c.agents.first { $0.id == agent }?.label ?? "Agent"
        let modelName = c.modelChoices(for: agent).first { $0.id == modelId }?.name ?? defaultModel
        Menu {
            Picker("Agent", selection: $agent) {
                ForEach(c.agents(for: place)) { a in
                    Text(a.label).tag(a.id)
                }
            }
        } label: {
            Image(systemName: "person.crop.square")
                .toolButton(p)
        }
        .accessibilityLabel("Agent: \(agentName)")
        Menu {
            Picker("Model", selection: $modelId) {
                Text(defaultModel).tag("")
                ForEach(remote ? [] : c.modelChoices(for: agent), id: \.id) { m in
                    Text(m.name).tag(m.id)
                }
            }
        } label: {
            Image(systemName: "cpu")
                .toolButton(p)
        }
        .accessibilityLabel("Model: \(modelName)")
    }
}
