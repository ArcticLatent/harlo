import HarloKit
import SwiftUI
import UIKit

/// The agent at the top of its reply, on one line: its name, the model
/// that wrote it, and when.
struct AgentHead: View {
    @Environment(\.palette) private var p
    let session: OpenSession
    /// When the reply started (unix ms; 0: unknown).
    var time: Int64 = 0
    /// The model that wrote it ("" unknown).
    var replyModel: String = ""

    /// The model that wrote it, as people say it: the reply's own (written
    /// before a switch, or by a fallback), else the session's.
    var modelWords: String {
        let id = replyModel.isEmpty ? session.model : replyModel
        guard !id.isEmpty else { return "" }
        return ModelChoice.said(id.split(separator: "/").last.map(String.init) ?? id)
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 7) {
            Image(systemName: "sparkle")
                .scaledFont(12, .semibold)
                .foregroundStyle(Color(p.muted))
                .accessibilityHidden(true)
            Text(Style.harnessLabel(session.harness))
                .scaledFont(15, .semibold)
                .foregroundStyle(Color(p.strong))
            if !modelWords.isEmpty {
                Text("· " + modelWords)
                    .scaledFont(13.5)
                    .foregroundStyle(Color(p.muted))
                    .lineLimit(1)
            }
            Spacer(minLength: 0)
            if time > 0 {
                Text(Style.clock(time))
                    .scaledFont(13)
                    .foregroundStyle(Color(p.muted))
            }
        }
        .padding(.top, 4)
        .accessibilityElement(children: .combine)
    }
}
