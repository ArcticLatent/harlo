import SwiftUI

/// A spinner in a line icon's place, while what the line says goes on.
struct LineSpinner: View {
    @ScaledMetric(relativeTo: .footnote) private var width = Transcript.mark

    var body: some View {
        ProgressView()
            .controlSize(.small)
            .frame(width: width)
            .accessibilityLabel("Working")
    }
}
