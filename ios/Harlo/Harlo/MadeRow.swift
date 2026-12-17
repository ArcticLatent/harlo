import HarloKit
import SwiftUI

/// What plugins drew for a call that belongs in the conversation: pictures,
/// a video, buttons.
struct MadeRow: View {
    let row: Row

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(row.views) { CallViewBox(view: $0) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
