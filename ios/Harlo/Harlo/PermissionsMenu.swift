import HarloKit
import SwiftUI

/// What runs without asking (agents that ask): a shield, lit when nothing
/// asks first. For a session, or for a new one.
struct PermissionsMenu: View {
    @Environment(\.palette) private var p
    /// The modes it can be in (none: the agent doesn't ask).
    let modes: [String]
    @Binding var mode: String

    var body: some View {
        if !modes.isEmpty {
            let yolo = mode == "yolo"
            Menu {
                Picker("Permissions", selection: $mode) {
                    ForEach(modes, id: \.self) { m in
                        Text(Modes.label(m)).tag(m)
                    }
                }
            } label: {
                Image(systemName: yolo ? "bolt.shield" : "shield")
                    .toolButton(p, lit: yolo)
            }
            .accessibilityLabel("Permissions: \(Modes.label(mode))")
        }
    }
}
