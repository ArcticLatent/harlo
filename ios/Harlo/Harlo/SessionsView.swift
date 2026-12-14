import HarloKit
import SwiftUI

/// Your sessions, as the desktop's sidebar has them: grouped by project
/// (each on its machine), a filter over them all, and each project's
/// settled ones on a shelf at its end. A project folds shut, and its +
/// starts a new session there. Swipe or long-press a session to rename,
/// pin, mark unread or archive it.
struct SessionsView: View {
    /// The plan limits card, from the header's gauge (off at first).
    @AppStorage(SessionsView.showLimitsKey) private var showLimits = false
    static let showLimitsKey = "dashboard.showLimits"
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    @Binding var tab: AppTab
    /// A new session in a project (its +): the New Session tab takes it.
    @Binding var newIn: ProjectPick?
    @State private var search = ""
    @State private var renaming: SessionSummary?
    @State private var newName = ""
    /// The projects folded shut.
    @State private var folded: Set<String> = []
    /// The projects whose Settled shelf is open.
    @State private var openShelves: Set<String> = []

    struct SessionGroup: Identifiable {
        let id: String
        var name: String
        var project: String
        var host: String
        var sessions: [SessionSummary]
        /// On its Settled shelf.
        var settled: [SessionSummary] = []
    }

    var searching: Bool { !search.trimmingCharacters(in: .whitespaces).isEmpty }

    var groups: [SessionGroup] {
        let working = ["busy", "starting", "input"]
        let q = search.trimmingCharacters(in: .whitespaces)
        let found = model.sessions.filter { s in
            q.isEmpty || "\(s.title) \(s.project) \(s.branch) \(s.location) \(s.host) \(s.modelName)".localizedStandardContains(q)
        }
        // Each project on its machine; settled ones on a shelf at the end
        // (unless they work again).
        var out: [SessionGroup] = []
        var at: [String: Int] = [:]
        for s in found {
            let id = s.host + "/" + s.project
            if at[id] == nil {
                let name = s.project.isEmpty ? "Other sessions" : s.project
                at[id] = out.count
                out.append(SessionGroup(id: id, name: s.host.isEmpty ? name : "\(name) · \(s.host)", project: s.project, host: s.host, sessions: []))
            }
            guard let i = at[id] else { continue }
            if s.settled.isEmpty || working.contains(s.status) { out[i].sessions.append(s) } else { out[i].settled.append(s) }
        }
        return out
    }

    func isOpen(_ g: SessionGroup) -> Bool { searching || !folded.contains(g.id) }

    func shelfOpen(_ g: SessionGroup) -> Bool { searching || openShelves.contains(g.id) }

    /// A project's line: fold it, and start a new session in it.
    func header(_ g: SessionGroup) -> some View {
        let open = isOpen(g)
        let count = g.sessions.count + g.settled.count
        return HStack(spacing: 0) {
            Button {
                withAnimation(.easeOut(duration: 0.2)) {
                    if folded.contains(g.id) { folded.remove(g.id) } else { folded.insert(g.id) }
                }
            } label: {
                HStack(spacing: 7) {
                    Image(systemName: "chevron.down")
                        .scaledFont(11, .bold)
                        .foregroundStyle(Color(p.muted))
                        .rotationEffect(.degrees(open ? 0 : -90))
                    Text(g.name)
                        .scaledFont(15.5, .semibold)
                        .foregroundStyle(Color(p.strong))
                        .lineLimit(1)
                    Text("\(count)")
                        .scaledFont(13.5)
                        .monospacedDigit()
                        .foregroundStyle(Color(p.muted))
                    Spacer(minLength: 0)
                }
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(count == 1 ? "\(g.name), 1 session" : "\(g.name), \(count) sessions")
            .accessibilityValue(open ? "Shown" : "Folded")
            if !g.project.isEmpty && model.state == .connected {
                Button {
                    newIn = ProjectPick(name: g.project, host: g.host)
                    tab = .newSession
                } label: {
                    Image(systemName: "plus")
                        .scaledFont(16, .medium)
                        .foregroundStyle(Color(p.muted))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                // (Its glyph at the margin, its target past it.)
                .padding(.trailing, -14)
                .accessibilityLabel("New session in \(g.name)")
            }
        }
        .plainRow(top: 8, bottom: 0)
    }

    /// A project's Settled shelf: its sessions when it's open.
    @ViewBuilder
    func shelf(_ g: SessionGroup) -> some View {
        let open = shelfOpen(g)
        FoldLine(icon: "checkmark.seal", title: "Settled · \(g.settled.count)", open: open,
                 accessibilityTitle: "Settled sessions, \(g.settled.count)") {
            if openShelves.contains(g.id) { openShelves.remove(g.id) } else { openShelves.insert(g.id) }
        }
        if open {
            ForEach(g.settled) { s in row(s) }
        }
    }

    func row(_ s: SessionSummary) -> SessionListRow {
        SessionListRow(session: s) { s in
            newName = s.title
            renaming = s
        }
    }

    /// The filter over all the sessions.
    var filter: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .scaledFont(15)
                .foregroundStyle(Color(p.muted))
                .accessibilityHidden(true)
            TextField("Filter sessions", text: $search)
                .scaledFont(16)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            if !search.isEmpty {
                Button {
                    search = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(Color(p.muted))
                        .frame(width: 32, height: 40)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear the filter")
            }
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 42)
        .card(p, radius: Corner.card, fill: p.sidebar)
    }

    var body: some View {
        List {
            VStack(alignment: .leading, spacing: 18) {
                AppHeader(bell: { tab = .approvals }, limits: $showLimits)
                BigTitle(text: "Sessions")
            }
            .plainRow(top: 8, bottom: 6)
            if model.demo {
                DemoBanner()
                    .plainRow()
            } else if model.state != .connected {
                ConnectionBanner()
                    .padding(14)
                    .card(p, radius: Corner.large)
                    .plainRow()
            }
            // Plan limits (the header's gauge shows them): before the sessions.
            if showLimits && !model.limits.isEmpty {
                Text("Plan limits")
                    .scaledFont(19, .semibold)
                    .plainRow(top: 12, bottom: 4)
                PlanLimitsCard(limits: model.limits)
                    .plainRow()
            }
            if !model.sessions.isEmpty {
                filter
                    .plainRow(top: 6, bottom: 6)
            }
            ForEach(groups) { g in
                header(g)
                if isOpen(g) {
                    ForEach(g.sessions) { s in row(s) }
                    if !g.settled.isEmpty { shelf(g) }
                }
            }
            if searching && groups.isEmpty {
                ContentUnavailableView.search(text: search)
                    .plainRow()
            }
        }
        .listStyle(.plain)
        .screen()
        .toolbarVisibility(.hidden, for: .navigationBar)
        .overlay {
            if model.state == .connected && model.sessions.isEmpty {
                ContentUnavailableView {
                    Label("No sessions yet", systemImage: "bubble.left.and.bubble.right")
                } description: {
                    Text("Start one here, or in Harlo on your computer.")
                } actions: {
                    Button("New session") { tab = .newSession }
                        .buttonStyle(.borderedProminent)
                        .foregroundStyle(Color(p.onPrimary))
                }
            }
        }
        .refreshable { await model.reconnect() }
        .alert("Rename session", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField("Name", text: $newName)
            Button("Cancel", role: .cancel) {}
            Button("Rename") {
                if let s = renaming { Task { await model.rename(s, to: newName) } }
            }
        }
    }
}
