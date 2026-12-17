import HarloKit
import SwiftUI
import UIKit

struct RowView: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    let row: Row
    let session: OpenSession

    var body: some View {
        // (Your pictures are in your message, a tool's in its card, a reply's
        // in their place; the rest, files it names, under it.)
        let rest = row.kind == "user" || row.kind == "tool" || !model.showsPictures ? [] : under
        if !rest.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                content
                PictureStrip(paths: rest)
            }
        } else {
            content
        }
    }

    /// The row's pictures its reply doesn't show in their place (harlo
    /// sends a reply's pictures as a row of their own after its text, with
    /// the same message key: `m44:0:pics` after `m44:0:0`).
    var under: [String] {
        guard !row.images.isEmpty else { return [] }
        let message = row.key.split(separator: ":").dropLast().joined(separator: ":")
        let reply = row.kind == "images" && !message.isEmpty
            ? (model.session?.rows ?? []).filter { $0.key.hasPrefix(message + ":") }
            : [row]
        let placed = reply.flatMap { RichText.pictures(RichCache.blocks($0.html)) }.compactMap { PictureNames.match($0, in: row.images) }
        return row.images.filter { !placed.contains($0) }
    }

    @ViewBuilder var content: some View {
        switch row.kind {
        case "user":
            UserMessage(row: row)
        case "markdown":
            RichTextView(blocks: RichCache.blocks(row.html))
        // A long code block's later pieces: its first shows it.
        case "codePart":
            EmptyView()
        case "code":
            CodeBlock(spans: codeSpans, language: row.title, raw: row.text)
        case "tool" where row.isSubagent:
            SubagentRow(row: row)
        case "tool" where row.isYourCommand:
            CommandRow(row: row, session: session)
        // (Your own "no" isn't an error.)
        case "tool":
            NoticeRow(symbol: "nosign", tint: p.warning, text: "You declined", code: row.declinedCall, why: row.reasonGiven)
        case "notice" where row.fromHarlo:
            HarloMessage(row: row)
        case "images":
            // (Its pictures only: under it, the ones its reply doesn't show.)
            EmptyView()
        default:
            switch row.title {
            case "error": NoticeRow(symbol: "exclamationmark.circle", tint: p.error, text: row.text)
            case "warning": NoticeRow(symbol: row.isStop ? "stop.circle" : "exclamationmark.triangle", tint: p.warning, text: row.text)
            default: NoticeRow(symbol: "info.circle", tint: p.muted, text: row.text)
            }
        }
    }

    var codeSpans: [Span] {
        if case .code(let spans)? = RichCache.blocks(row.html).first { return spans }
        return [Span(row.text, code: true)]
    }
}
