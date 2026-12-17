import HarloKit
import SwiftUI

/// One line of a change: its number, + or −, and the code, tinted as the
/// desktop's diffs.
struct FileChangeLine: View {
    @Environment(\.palette) private var p
    let line: ChangedLine
    let digits: Int
    let wrap: Bool

    var body: some View {
        if line.kind == .gap {
            Text("⋯")
                .font(Style.mono(12))
                .foregroundStyle(Color(p.muted))
                .padding(.horizontal, Transcript.inset)
                .padding(.vertical, 2)
                .accessibilityLabel("Lines left out")
        } else {
            HStack(alignment: .firstTextBaseline, spacing: 0) {
                if digits > 0 {
                    Text(number)
                        .foregroundStyle(Color(p.muted))
                        .fixedSize()
                        .accessibilityHidden(true)
                }
                Text(sign)
                    .foregroundStyle(tint.map { Color($0) } ?? Color(p.muted))
                    .fixedSize()
                    .accessibilityLabel(line.kind == .added ? "Added" : line.kind == .removed ? "Removed" : "")
                if wrap {
                    let (indent, rest) = CodeLines.indent(Substring(line.text))
                    WrappedLine(indent: indent, font: Style.mono(12)) {
                        Text(rest.isEmpty ? " " : RichText.breakable(String(rest)))
                            .accessibilityLabel(rest.isEmpty ? "Blank line" : String(rest))
                    }
                } else {
                    Text(line.text.isEmpty ? " " : line.text).fixedSize()
                        .accessibilityLabel(line.text.isEmpty ? "Blank line" : line.text)
                }
            }
            .font(Style.mono(12))
            .foregroundStyle(Color(p.foreground))
            .padding(.horizontal, Transcript.inset)
            .padding(.vertical, 1.5)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(tint.map { Color($0).opacity(0.14) } ?? .clear)
            .accessibilityElement(children: .combine)
        }
    }

    private var tint: RGBA? {
        switch line.kind {
        case .added: p.token(9) ?? p.success
        case .removed: p.token(10) ?? p.error
        case .kept, .gap: nil
        }
    }

    private var sign: String {
        switch line.kind {
        case .added: "+ "
        case .removed: "− "
        case .kept, .gap: "  "
        }
    }

    /// Right-aligned in a column as wide as the longest.
    private var number: String {
        let number = line.number.map(String.init) ?? ""
        return String(repeating: " ", count: max(0, digits - number.count)) + number + " "
    }
}
