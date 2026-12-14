import HarloKit
import SwiftUI

/// Paired: your sessions, a new session, what waits on you (Approvals) and
/// Settings. An open session shows in the tab it was opened from (the
/// Sessions list's, or the new session's); one opened elsewhere (an
/// approval, a Live Activity) shows in Sessions.
struct MainTabs: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    @State private var tab: AppTab
    /// The tab whose stack shows the open session (nil: none open).
    @State private var sessionTab: AppTab?
    /// A project's + in Sessions: New Session starts there.
    @State private var newIn: ProjectPick?

    init(tab: AppTab = .sessions) {
        _tab = State(initialValue: tab)
    }

    var body: some View {
        TabView(selection: $tab) {
            Tab("Sessions", systemImage: "house", value: .sessions) {
                NavigationStack {
                    SessionsView(tab: $tab, newIn: $newIn)
                        .navigationDestination(isPresented: presenting(.sessions)) { SessionView() }
                }
            }

            Tab("New", systemImage: "plus.square", value: .newSession) {
                NavigationStack {
                    NewSessionView(tab: $tab, pick: $newIn)
                        .navigationDestination(isPresented: presenting(.newSession)) { SessionView() }
                }
            }

            Tab("Approvals", systemImage: "checkmark.shield", value: .approvals) {
                NavigationStack {
                    ApprovalsView()
                }
            }
            .badge(model.waiting.count)

            Tab("Settings", systemImage: "gearshape", value: .settings) {
                SettingsView(inTab: true)
            }
        }
        .toolbarBackground(Color(p.sidebar), for: .tabBar)
        .toolbarBackgroundVisibility(.visible, for: .tabBar)
        .onChange(of: model.session == nil, initial: true) { _, closed in
            if closed {
                sessionTab = nil
            } else if sessionTab == nil {
                let here: AppTab = tab == .newSession ? .newSession : .sessions
                sessionTab = here
                if tab != here { tab = here }
            }
        }
    }

    /// Whether `t`'s stack shows the open session; going back closes it.
    func presenting(_ t: AppTab) -> Binding<Bool> {
        Binding(get: { model.session != nil && sessionTab == t }, set: { if !$0 { model.close() } })
    }
}
