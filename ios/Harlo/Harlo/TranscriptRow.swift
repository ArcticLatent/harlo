import HarloKit
import SwiftUI

/// An item of the conversation, with what a long press on it offers.
struct TranscriptRow: View {
    let item: TranscriptItem
    let session: OpenSession
    var openSheet: (SessionSheet) -> Void

    var body: some View {
        ItemView(item: item, session: session, openSheet: openSheet)
            .contextMenu { ItemMenu(item: item, session: session, openSheet: openSheet) }
    }
}
