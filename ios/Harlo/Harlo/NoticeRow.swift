import HarloKit
import SwiftUI

/// A notice or a decision, on one line with an icon; why, under it.
struct NoticeRow: View {
    @Environment(\.palette) private var p
    let symbol: String
    let tint: RGBA
    let text: String
    /// What it was about: a command, a file.
    var code = ""
    var why = ""

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            LineIcon(symbol: symbol, tint: tint)
            VStack(alignment: .leading, spacing: 3) {
                Text("\(Text(text).foregroundStyle(Color(p.muted)))\(Text(code.isEmpty ? "" : "  " + code).font(Style.mono(13)).foregroundStyle(Color(p.foreground)))")
                    .scaledFont(14.5)
                if !why.isEmpty {
                    Text(why)
                        .scaledFont(14)
                        .foregroundStyle(Color(p.muted))
                }
            }
            .textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
