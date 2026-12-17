import HarloKit
import SwiftUI

/// A turn's steps, a quiet line each.
struct WorkSteps: View {
    let steps: [WorkStep]
    let session: OpenSession

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(steps) { step in
                WorkStepRow(step: step, session: session)
            }
        }
    }
}
