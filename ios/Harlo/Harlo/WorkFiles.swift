import HarloKit
import SwiftUI

/// The files a turn changed, when there are several: the first few, and
/// the rest once asked for.
struct WorkFiles: View {
    @Environment(\.palette) private var p
    let work: Work
    let files: [ChangedFile]
    let session: OpenSession
    var openChanges: (() -> Void)?

    var body: some View {
        let all = session.isOpen(work.restKey)
        let named = Work.named(of: files.count)
        VStack(alignment: .leading, spacing: 0) {
            ForEach(all ? files : Array(files.prefix(named))) { file in
                WorkFileRow(work: work, file: file, session: session, openChanges: openChanges)
            }
            if named < files.count {
                FoldButton(key: work.restKey, session: session) {
                    Text(all ? "Show fewer files" : "\(files.count - named) more files")
                        .scaledFont(14)
                        .foregroundStyle(Color(p.muted))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.horizontal, Transcript.inset)
            }
        }
        .padding(.vertical, 2)
    }
}
