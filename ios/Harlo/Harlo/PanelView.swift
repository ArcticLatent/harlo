import HarloKit
import SwiftUI

/// A plugin's panel, drawn for the session's folder: again when asked, after
/// each of its actions, and every few seconds when the plugin says so. What
/// an action answers with shows above it.
struct PanelView: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    let panel: PluginPanel
    @State private var parts: [ViewPart]?
    @State private var why = ""
    /// What the last action answered with.
    @State private var reply: [ViewPart]?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if let reply, !reply.isEmpty {
                        PluginView(plugin: panel.plugin, parts: reply, answered: answered)
                            .padding(12)
                            .card(p, radius: Corner.card)
                    }
                    if let parts {
                        PluginView(plugin: panel.plugin, parts: parts, answered: answered)
                    } else if !why.isEmpty {
                        ContentUnavailableView(panel.title, systemImage: PanelIcons.symbol(panel.icon), description: Text(why))
                    } else {
                        ProgressView().frame(maxWidth: .infinity).padding(.top, 40)
                    }
                }
                .padding(16)
            }
            .screen()
            .refreshable { await draw() }
            .navigationTitle(panel.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                ToolbarItem(placement: .topBarLeading) {
                    Button("Draw again", systemImage: "arrow.clockwise") { Task { await draw() } }
                }
            }
            .task {
                await draw()
                // (Drawn again every few seconds, while it's open, when the
                // plugin asks for that.)
                guard panel.refresh > 0 else { return }
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(max(panel.refresh, 1)))
                    if Task.isCancelled { break }
                    await draw()
                }
            }
        }
    }

    /// Draws the panel again; a failure keeps what was drawn, and says why
    /// when there's nothing.
    func draw() async {
        do {
            parts = try await model.draw(panel)
            why = ""
        } catch {
            if parts == nil { why = HarloModel.describe(error) } else { model.alert = HarloModel.describe(error) }
        }
    }

    /// An action's answer shows above the panel, which is drawn again.
    func answered(_ view: [ViewPart]?) {
        reply = view
        Task { await draw() }
    }
}

/// A view a plugin drew for a tool's call, under its card: an action's
/// answer takes its place.
struct CallViewBox: View {
    let view: CallView
    @State private var shown: [ViewPart]?

    var body: some View {
        PluginView(plugin: view.plugin, parts: shown ?? view.parts) { answer in
            if let answer { shown = answer }
        }
    }
}

/// Plugins name their panels' icons as Lucide does; the phone shows the
/// nearest of its own symbols, or a puzzle piece.
enum PanelIcons {
    static let symbols: [String: String] = [
        "images": "photo.on.rectangle", "image": "photo", "camera": "camera",
        "film": "film", "video": "video", "clapperboard": "film", "play": "play",
        "music": "music.note", "audio-lines": "waveform", "mic": "mic",
        "settings": "gearshape", "sliders": "slider.horizontal.3", "list": "list.bullet",
        "list-checks": "checklist", "activity": "waveform.path.ecg", "cpu": "cpu",
        "server": "server.rack", "database": "cylinder", "terminal": "terminal",
        "sparkles": "sparkles", "wand": "wand.and.stars", "wand-sparkles": "wand.and.stars",
        "palette": "paintpalette", "brush": "paintbrush", "package": "shippingbox", "box": "shippingbox",
        "chart-bar": "chart.bar", "bar-chart": "chart.bar", "gauge": "gauge.medium",
        "layers": "square.stack.3d.up", "folder": "folder", "file": "doc", "file-text": "doc.text",
        "globe": "globe", "zap": "bolt", "clock": "clock", "bell": "bell", "cloud": "cloud",
        "bot": "cpu", "brain": "brain", "book": "book", "rocket": "paperplane", "flask-conical": "flask",
        "git-branch": "arrow.triangle.branch", "bug": "ladybug", "shield": "shield", "key": "key",
    ]

    static func symbol(_ lucide: String) -> String {
        symbols[lucide] ?? "puzzlepiece.extension"
    }
}
