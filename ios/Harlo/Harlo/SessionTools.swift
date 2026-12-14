import HarloKit
import SwiftUI

/// The session's tools, in a row under its header that scrolls sideways:
/// how full the context is, its todos, what it changed, what it ran, its
/// pictures, and the plugins' panels.
struct SessionTools: View {
    @Environment(\.palette) private var p
    let session: OpenSession
    /// Files the last turn changed.
    let changed: Int
    let panels: [PluginPanel]
    var open: (SessionSheet) -> Void
    /// Opens the picture viewer at its last picture.
    var pictures: (() -> Void)?

    /// A tool: its glyph, its name, and a count or amount after it.
    func tool(_ symbol: String, _ name: String, _ count: String = "", tint: RGBA? = nil) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol)
                .scaledFont(13.5, .medium)
                .foregroundStyle(Color(p.muted))
                .accessibilityHidden(true)
            Text(name)
                .scaledFont(14.5, .medium)
                .foregroundStyle(Color(p.foreground))
            if !count.isEmpty {
                Text(count)
                    .scaledFont(13.5, .medium)
                    .monospacedDigit()
                    .foregroundStyle(Color(tint ?? p.muted))
            }
        }
        .padding(.horizontal, 6)
        .frame(minHeight: 44)
        .contentShape(Rectangle())
        // (Capped: at the largest sizes the row stays one row, and the
        // conversation keeps its room.)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }

    var todo: (done: Int, total: Int)? {
        let tasks = session.todos.flatMap(\.tasks)
        guard !tasks.isEmpty else { return nil }
        return (tasks.count(where: { $0.status == "completed" }), tasks.count)
    }

    @ViewBuilder var context: some View {
        let info = session.info
        if info.contextWindow > 0 && info.contextTokens > 0 {
            let used = info.contextUsed, way = info.contextWay
            let tint = way > 0.85 ? p.error : way > 0.6 ? p.warning : nil
            Menu {
                Text("Context: \(Style.tokens(info.contextTokens)) of \(Style.tokens(info.contextWindow)) (\(Int(used * 100))%)")
                if info.compactAt > 0 { Text("Compacts at \(Style.tokens(info.compactAt))") }
                if info.cost > 0 { Text("$\(info.cost, format: .number.precision(.fractionLength(2))) so far") }
            } label: {
                tool("gauge.with.dots.needle.33percent", "Context", "\(Int(used * 100))%", tint: tint)
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("contextBar")
            .accessibilityLabel("Context \(Int(used * 100))%, \(Style.tokens(info.contextTokens)) of \(Style.tokens(info.contextWindow))"
                + (info.compactAt > 0 ? ", compacts at \(Style.tokens(info.compactAt))" : ""))
        }
    }

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 10) {
                context
                if let t = todo {
                    Button { open(.activity) } label: { tool("checklist", "Todos", "\(t.done)/\(t.total)") }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Todos, \(t.done) of \(t.total) done")
                }
                if session.git {
                    Button { open(.changes) } label: { tool("plusminus", "Changes", changed > 0 ? "\(changed)" : "") }
                        .buttonStyle(.plain)
                        .accessibilityLabel(changed > 0 ? "Changes, \(changed) in the last turn" : "Changes")
                }
                Button { open(.actions) } label: { tool("list.bullet.rectangle", "Action log") }
                    .buttonStyle(.plain)
                if let pictures {
                    Button(action: pictures) { tool("photo.on.rectangle", "Pictures") }
                        .buttonStyle(.plain)
                }
                // The plugins' panels, as the computer's right rail has them.
                ForEach(panels) { panel in
                    Button { open(.panel(panel)) } label: { tool(PanelIcons.symbol(panel.icon), panel.title) }
                        .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 10)
        }
        .scrollIndicators(.hidden)
        .background(Color(p.background))
        .overlay(alignment: .bottom) { Rectangle().fill(Color(p.hairline)).frame(height: 1) }
    }
}
