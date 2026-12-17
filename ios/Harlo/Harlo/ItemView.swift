import HarloKit
import SwiftUI

/// Something the conversation shows: what was said or decided, what a call
/// drew for it, or a turn's work.
struct ItemView: View {
    let item: TranscriptItem
    let session: OpenSession
    var openSheet: (SessionSheet) -> Void

    var body: some View {
        switch item {
        case .row(let row):
            RowView(row: row, session: session)
        case .made(let row):
            MadeRow(row: row)
        case .work(let work):
            WorkBox(work: work, session: session, openChanges: openChanges)
        case .live(let doing, let work):
            LiveLine(doing: doing, work: work, session: session)
        }
    }

    private func openChanges() { openSheet(.changes) }
}
