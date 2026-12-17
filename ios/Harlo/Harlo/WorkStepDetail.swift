import HarloKit
import SwiftUI

/// What's under an opened step: a thought's words, why it failed, the
/// command or script it ran, and what a plugin drew for it.
struct WorkStepDetail: View {
    @Environment(\.palette) private var p
    let step: WorkStep

    var body: some View {
        let row = step.row
        VStack(alignment: .leading, spacing: 8) {
            if !step.thought.isEmpty {
                Text(step.thought)
                    .scaledFont(14.5)
                    .foregroundStyle(Color(p.muted))
                    .lineSpacing(2)
                    .textSelection(.enabled)
            }
            if !row.error.isEmpty {
                Text(row.error)
                    .scaledFont(14)
                    .foregroundStyle(Color(p.muted))
                    .textSelection(.enabled)
            }
            if row.kind == "tool", !step.longCommand.isEmpty || !row.text.isEmpty || row.code != nil {
                ToolOutput(row: row, command: step.longCommand)
                    .clipShape(.rect(cornerRadius: Corner.card))
            }
            ForEach(row.views) { CallViewBox(view: $0) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
