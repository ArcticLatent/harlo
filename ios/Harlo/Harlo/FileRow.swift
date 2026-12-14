import HarloKit
import SwiftUI

/// A changed file: its status letter, name and folder.
struct FileRow: View {
    @Environment(\.palette) private var p
    let file: Changes.File

    var color: RGBA {
        switch file.status {
        case "A", "?": return p.token(9) ?? p.success
        case "D": return p.token(10) ?? p.error
        default: return p.token(11) ?? p.warning
        }
    }

    var body: some View {
        HStack(spacing: 12) {
            Text(file.status == "?" ? "U" : file.status)
                .font(Style.mono(12, .bold))
                .foregroundStyle(Color(color))
                .frame(width: 22, height: 22)
                .background { RoundedRectangle(cornerRadius: 5).fill(Color(p.soft(color))) }
            VStack(alignment: .leading, spacing: 2) {
                Text(file.name)
                    .font(Style.mono(14.5))
                    .foregroundStyle(Color(p.strong))
                    .lineLimit(1)
                if !file.folder.isEmpty {
                    Text(file.folder).font(Style.mono(12)).foregroundStyle(Color(p.muted)).lineLimit(1).truncationMode(.head)
                }
            }
        }
        .padding(.vertical, 3)
    }
}
