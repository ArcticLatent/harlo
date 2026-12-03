import HarloKit
import SwiftUI
import UIKit

// A plugin's view, drawn from the parts Harlo on the computer sends: the
// panels a plugin offers, and what it drew for a tool's call. Pressing a
// part does its action: a plugin's goes to Harlo on the computer, Harlo's
// own (copy, open, put in the message) are done here.
extension EnvironmentValues {
    /// Does a part's action (the view at the top sets it).
    @Entry var viewAct: (@MainActor (ViewAction) -> Void)? = nil
    /// The plugin whose view it is (its pictures and videos are its own).
    @Entry var viewPlugin: String = ""
}

/// A plugin's view, with what its parts do. `answered` gets the view an
/// action answers with (nil: it answered with none).
struct PluginView: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.openURL) private var openURL
    let plugin: String
    let parts: [ViewPart]
    var answered: (@MainActor ([ViewPart]?) -> Void)? = nil
    /// A file or video the view opened.
    @State private var opened: Opened?
    /// An action on its way to the computer: the view waits for it.
    @State private var acting = false

    enum Opened: Identifiable {
        case file(String)
        case video(String)

        var id: String {
            switch self {
            case .file(let path): return "file:" + path
            case .video(let path): return "video:" + path
            }
        }
    }

    var body: some View {
        PartsStack(parts: parts)
            .environment(\.viewPlugin, plugin)
            .environment(\.viewAct, { act($0) })
            .disabled(acting)
            .opacity(acting ? 0.6 : 1)
            .sheet(item: $opened) { which in
                Group {
                    switch which {
                    case .file(let path): FileView(path: path, line: 0)
                    case .video(let path): VideoSheet(source: .file(path), title: (path as NSString).lastPathComponent)
                    }
                }
                .modifier(Themed())
            }
    }

    /// Does `action`: Harlo's own here, a plugin's on the computer.
    func act(_ action: ViewAction) {
        switch action.name {
        case "harlo.copy":
            UIPasteboard.general.string = action.subject
        case "harlo.insert":
            if let s = model.session {
                let words = action.subject
                s.draft = s.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? words : s.draft + " " + words
            }
        case "harlo.open":
            open(action.subject)
        default:
            // (Harlo's own that this app doesn't know: nothing to do.)
            guard !action.isBuiltIn else { return }
            acting = true
            Task {
                defer { acting = false }
                do {
                    let view = try await model.act(action, plugin: plugin)
                    answered?(view)
                } catch {
                    model.alert = HarloModel.describe(error)
                }
            }
        }
    }

    /// Opens an address in the browser, a video in the player, and any other
    /// file of the session's folder to read.
    func open(_ target: String) {
        if let url = URL(string: target), ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
            openURL(url)
        } else if VideoFiles.isVideo(target) {
            opened = .video(target)
        } else if !target.isEmpty {
            opened = .file(target)
        }
    }
}

/// Video files, told by their extension (as the computer tells them).
enum VideoFiles {
    static let extensions: Set<String> = ["mp4", "m4v", "mov", "webm", "mkv", "avi", "ogv", "mpg"]

    static func isVideo(_ path: String) -> Bool {
        extensions.contains((path as NSString).pathExtension.lowercased())
    }
}

/// Parts one under another.
struct PartsStack: View {
    let parts: [ViewPart]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(parts.enumerated()), id: \.offset) { _, part in
                PartView(part: part)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// One part of a plugin's view.
struct PartView: View {
    @Environment(\.palette) private var p
    @Environment(\.viewAct) private var act
    let part: ViewPart

    var body: some View {
        switch part {
        case .stack(let children):
            PartsStack(parts: children)
        case .row(let children):
            Flow(spacing: 8) {
                ForEach(Array(children.enumerated()), id: \.offset) { _, child in
                    PartView(part: child)
                }
            }
        case .section(let title, let children):
            VStack(alignment: .leading, spacing: 8) {
                if !title.isEmpty {
                    Text(title)
                        .scaledFont(13, .semibold)
                        .foregroundStyle(Color(p.muted))
                        .accessibilityAddTraits(.isHeader)
                }
                PartsStack(parts: children)
                    .padding(12)
                    .card(p, radius: Corner.card)
            }
        case .heading(let words):
            Text(words)
                .scaledFont(17, .semibold)
                .accessibilityAddTraits(.isHeader)
        case .text(let words, let tone, let mono):
            Text(words)
                .font(mono ? Style.mono(14) : .system(size: 15))
                .foregroundStyle(color(tone))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        case .markdown(let words):
            Text(Self.markdown(words))
                .scaledFont(15)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        case .badge(let words, let tone):
            Text(words)
                .scaledFont(12.5, .semibold)
                .foregroundStyle(color(tone == .plain ? .accent : tone))
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background { Capsule().fill(color(tone == .plain ? .accent : tone).opacity(0.15)) }
        case .progress(let value, let label, let button):
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    if let value {
                        ProgressView(value: value)
                    } else {
                        ProgressView().frame(maxWidth: .infinity, alignment: .leading)
                    }
                    if !label.isEmpty {
                        Text(label)
                            .scaledFont(13)
                            .foregroundStyle(Color(p.muted))
                    }
                }
                // Quiet, beside the bar it belongs to; it names what it stops.
                if let button {
                    Button(button.label) { act?(button.action) }
                        .buttonStyle(.bordered)
                        .tint(Color(p.muted))
                        .accessibilityHint(label)
                }
            }
        case .image(let picture):
            ViewPictureTile(picture: picture, side: nil)
        case .gallery(let pictures):
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 96), spacing: 8)], spacing: 8) {
                ForEach(Array(pictures.enumerated()), id: \.offset) { _, picture in
                    ViewPictureTile(picture: picture, side: 96)
                }
            }
        case .video(let video):
            ViewVideoPlayer(video: video)
        case .keyValue(let pairs):
            Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 6) {
                ForEach(Array(pairs.enumerated()), id: \.offset) { _, pair in
                    GridRow {
                        Text(pair.key)
                            .scaledFont(15)
                            .foregroundStyle(Color(p.muted))
                        Text(pair.value)
                            .scaledFont(15)
                            .foregroundStyle(color(pair.tone))
                            .textSelection(.enabled)
                    }
                }
            }
        case .table(let columns, let rows):
            ScrollView(.horizontal) {
                Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 6) {
                    if !columns.isEmpty {
                        GridRow {
                            ForEach(Array(columns.enumerated()), id: \.offset) { _, name in
                                Text(name).scaledFont(13, .semibold).foregroundStyle(Color(p.muted))
                            }
                        }
                    }
                    ForEach(Array(rows.enumerated()), id: \.offset) { _, cells in
                        GridRow {
                            ForEach(Array(cells.enumerated()), id: \.offset) { _, cell in
                                Text(cell).scaledFont(14)
                            }
                        }
                    }
                }
            }
        case .list(let items):
            VStack(spacing: 0) {
                ForEach(Array(items.enumerated()), id: \.offset) { i, item in
                    if i > 0 { Rectangle().fill(Color(p.hairline)).frame(height: 1) }
                    ListItemRow(item: item)
                }
            }
            .card(p, radius: Corner.card)
        case .button(let label, let action, let tone):
            Button(label.isEmpty ? "Go" : label) { act?(action) }
                .buttonStyle(.bordered)
                .tint(color(tone == .plain ? .accent : tone))
        case .form(let action, let submit, let fields):
            ViewForm(action: action, submit: submit, fields: fields)
        case .divider:
            Rectangle().fill(Color(p.hairline)).frame(height: 1)
        case .empty(let words):
            Text(words)
                .scaledFont(14)
                .foregroundStyle(Color(p.muted))
                .frame(maxWidth: .infinity)
                .padding(.vertical, 12)
        case .log(let lines):
            ScrollView(.horizontal) {
                // (The newest lines: a long log is cut from the top.)
                Text(lines.suffix(200).joined(separator: "\n"))
                    .font(Style.mono(12))
                    .textSelection(.enabled)
                    .padding(10)
            }
            .background(Color(p.codeBackground), in: RoundedRectangle(cornerRadius: Corner.small))
        }
    }

    func color(_ tone: ViewTone) -> Color { Self.color(tone, p) }

    /// A tone in the palette's colours.
    static func color(_ tone: ViewTone, _ p: Palette) -> Color {
        switch tone {
        case .plain: return Color(p.foreground)
        case .muted: return Color(p.muted)
        case .good: return Color(p.success)
        case .bad: return Color(p.error)
        case .warning: return Color(p.warning)
        case .accent: return Color(p.primary)
        }
    }

    /// Markdown's inline marks (bold, code, links), the text as written.
    static func markdown(_ words: String) -> AttributedString {
        (try? AttributedString(markdown: words, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
            ?? AttributedString(words)
    }
}

/// An item of a list part: its words, detail and badge; a tap does its
/// action.
struct ListItemRow: View {
    @Environment(\.palette) private var p
    @Environment(\.viewAct) private var act
    let item: ViewItem

    var body: some View {
        let line = HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(item.text)
                    .scaledFont(15)
                    .foregroundStyle(PartView.color(item.tone, p))
                if !item.detail.isEmpty {
                    Text(item.detail)
                        .scaledFont(13)
                        .foregroundStyle(Color(p.muted))
                }
            }
            Spacer(minLength: 4)
            if !item.badge.isEmpty {
                Text(item.badge)
                    .scaledFont(12, .semibold)
                    .foregroundStyle(Color(p.muted))
            }
            if item.action != nil {
                Image(systemName: "chevron.right")
                    .scaledFont(12, .semibold)
                    .foregroundStyle(Color(p.muted))
                    .accessibilityHidden(true)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .contentShape(Rectangle())
        if let action = item.action {
            Button { act?(action) } label: { line }
                .buttonStyle(.plain)
        } else {
            line
        }
    }
}

/// A form part: its fields, and a button that sends their values to its
/// action.
struct ViewForm: View {
    @Environment(\.viewAct) private var act
    let action: String
    let submit: String
    let fields: [ViewField]
    @State private var values: [String: JSON] = [:]

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ForEach(fields, id: \.key) { field in
                ViewFieldRow(field: field, value: binding(field))
            }
            Button(submit) {
                var args: JSON = [:]
                for field in fields { args[field.key] = values[field.key] ?? field.start }
                act?(ViewAction(name: action, args: args))
            }
            .buttonStyle(.borderedProminent)
        }
    }

    func binding(_ field: ViewField) -> Binding<JSON> {
        Binding(get: { values[field.key] ?? field.start }, set: { values[field.key] = $0 })
    }
}

/// A field of a form part, as its kind is edited.
struct ViewFieldRow: View {
    @Environment(\.palette) private var p
    let field: ViewField
    @Binding var value: JSON

    var body: some View {
        switch field.kind {
        case .toggle:
            Toggle(field.label, isOn: Binding(get: { value.bool ?? false }, set: { value = .bool($0) }))
                .scaledFont(15)
        case .select:
            LabeledContent(field.label) {
                Picker(field.label, selection: Binding(get: { value.words }, set: { value = .string($0) })) {
                    ForEach(field.options, id: \.value) { option in
                        Text(option.label).tag(option.value)
                    }
                }
                .pickerStyle(.menu)
                .labelsHidden()
            }
            .scaledFont(15)
        case .slider:
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text(field.label)
                    Spacer()
                    Text(value.words).foregroundStyle(Color(p.muted)).monospacedDigit()
                }
                .scaledFont(15)
                Slider(value: Binding(get: { value.double ?? field.min }, set: { value = Self.stepped($0, field) }),
                       in: field.min...max(field.max, field.min), step: field.step > 0 ? field.step : 1)
                    .accessibilityLabel(field.label)
            }
        case .number:
            LabeledContent(field.label) {
                TextField(field.placeholder, value: Binding(get: { value.double ?? 0 }, set: { value = .double($0) }), format: .number)
                    .keyboardType(.decimalPad)
                    .multilineTextAlignment(.trailing)
            }
            .scaledFont(15)
        case .text:
            VStack(alignment: .leading, spacing: 4) {
                Text(field.label)
                    .scaledFont(13, .medium)
                    .foregroundStyle(Color(p.muted))
                TextField(field.placeholder, text: Binding(get: { value.words }, set: { value = .string($0) }), axis: .vertical)
                    .textFieldStyle(.roundedBorder)
                    .accessibilityLabel(field.label)
            }
        }
    }

    /// A slider's value on its steps: whole steps as integers.
    static func stepped(_ v: Double, _ field: ViewField) -> JSON {
        let step = field.step > 0 ? field.step : 1
        let on = (v / step).rounded() * step
        return step.rounded() == step ? .int(Int64(on)) : .double(on)
    }
}
