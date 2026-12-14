import HarloKit
import SwiftUI

/// The New Session tab: a greeting, where it starts (a project, or a
/// machine's home folder; another machine is connected first), and a
/// composer with its agent, model and permissions and its first message
/// (with photos). The session then opens in this tab.
struct NewSessionView: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    @Binding var tab: AppTab
    /// A project picked in Sessions (its +): taken once the choices are in.
    @Binding var pick: ProjectPick?
    @State private var choices: NewSessionChoices?
    @State private var loading = true
    /// A project, or a machine's home folder.
    @State private var place: SessionPlace = .home("")
    /// The machine being connected to.
    @State private var connecting: String?
    @State private var agent = ""
    /// `provider/model`; "": the agent's default.
    @State private var modelId = ""
    /// The shield's mode; "": the one it starts in.
    @State private var approval = ""
    @State private var text = ""
    @State private var photos: [Photo] = []
    @State private var starting = false
    /// A template just changed the agent: keep its model and permissions.
    @State private var keepPicks = false
    @FocusState private var focused: Bool

    var project: Project? { choices?.project(place) }
    /// The machine it starts on ("" harlo's computer).
    var host: String { choices?.host(place) ?? "" }

    var canStart: Bool {
        !starting && !agent.isEmpty && model.state == .connected && connecting == nil && choices?.needsConnecting(place) != true
            && (!text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !photos.isEmpty)
    }

    /// The agent's name, for the message box ("What should Harlo do?").
    var agentName: String {
        choices?.agents.first { $0.id == agent }?.label ?? "the agent"
    }

    /// Takes a project picked in Sessions, once the choices have it.
    func takePick() {
        guard let want = pick, let c = choices else { return }
        pick = nil
        if let pr = c.projects.first(where: { $0.name == want.name && $0.host == want.host }) { place = .project(pr.id) }
    }

    /// Connects to the machine picked, then its agents are the choices
    /// (back to this computer if it doesn't connect: harlo says why).
    func connect(_ host: String) {
        connecting = host
        Task {
            let m = await model.connect(host)
            if m != nil, var c = await model.newSessionChoices() {
                // (A harlo that hasn't looked yet: what the connect said.)
                if let m, c.machine(host)?.connected != true { c.connected(m) }
                choices = c
                agent = c.agent(for: place)
            } else if m == nil {
                place = .home("")
            }
            connecting = nil
        }
    }

    /// "Default model", or the project's own for this agent (what harlo
    /// starts it with when none is picked).
    func defaultModel(_ c: NewSessionChoices) -> String {
        guard let own = project?.ownModels[agent], !own.isEmpty else { return "Default model" }
        return c.modelChoices(for: agent).first { $0.id == own }?.name ?? own
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                AppHeader { tab = .approvals }
                    .padding(.top, 8)
                VStack(alignment: .leading, spacing: 2) {
                    Greeting()
                    BigTitle(text: "New session")
                }
                .padding(.top, 18)
                if let c = choices {
                    PlaceList(choices: c, place: $place, connecting: connecting)
                        .padding(.top, 20)
                } else if !loading {
                    Label("Connect to Harlo to start a session.", systemImage: "wifi.exclamationmark")
                        .scaledFont(15)
                        .foregroundStyle(Color(p.warning))
                        .padding(.top, 24)
                }
            }
            .padding(.bottom, 12)
            // (The other tabs' margin, so the header lines up with theirs.)
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let c = choices { composer(c) }
        }
        .screen()
        .toolbarVisibility(.hidden, for: .navigationBar)
        // The choices: when it connects (again).
        .task(id: model.state == .connected) {
            guard model.state == .connected || choices == nil else { return }
            let c = await model.newSessionChoices()
            loading = false
            guard let c else { return }
            choices = c
            if c.project(place) == nil, case .project = place { place = .home("") }
            if agent.isEmpty || !c.agents(for: place).contains(where: { $0.id == agent }) { agent = c.agent(for: place) }
            takePick()
        }
        .onChange(of: pick) { _, _ in takePick() }
    }

    func composer(_ c: NewSessionChoices) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            if !c.templates.isEmpty { TemplateStrip(templates: c.templates) { apply($0, c) } }
            // As the session's composer: the message, then one row of square
            // buttons: photos, what runs without asking, the agent, its
            // model, dictation and start.
            VStack(alignment: .leading, spacing: 10) {
                if !photos.isEmpty { PhotoStrip(photos: $photos) }
                TextField("What should \(agentName) do?", text: $text, axis: .vertical)
                    .lineLimit(1...8)
                    .scaledFont(16.5)
                    .focused($focused)
                    .padding(.horizontal, 4)
                    .padding(.top, 2)
                HStack(spacing: 6) {
                    PhotoButton(photos: $photos, size: 34)
                    let starts = c.approval(for: agent, in: project)
                    PermissionsMenu(modes: starts.isEmpty ? [] : ["always-ask", "write", "yolo"],
                                    mode: Binding(get: { approval.isEmpty ? starts : approval }, set: { approval = $0 }))
                    agentModel(c)
                    Spacer(minLength: 0)
                    MicButton(text: $text, size: 34)
                    Button(action: start) {
                        Group {
                            if starting {
                                ProgressView().tint(Color(p.onPrimary))
                            } else {
                                Image(systemName: "arrow.up").font(.system(size: 16, weight: .bold))
                            }
                        }
                        .frame(width: 34, height: 34)
                        .background { RoundedRectangle(cornerRadius: Corner.tool).fill(Color(canStart || starting ? p.primary : p.border)) }
                        .foregroundStyle(Color(canStart ? p.onPrimary : p.muted))
                    }
                    .buttonStyle(.plain)
                    .disabled(!canStart)
                    .accessibilityLabel("Start the session")
                }
            }
            .padding(.horizontal, 10)
            .padding(.top, 12)
            .padding(.bottom, 10)
            .card(p, radius: Corner.large, fill: p.card)
        }
        .padding(.horizontal, 12)
        .padding(.top, 8)
        .padding(.bottom, 8)
        .background(Color(p.background).ignoresSafeArea(edges: .bottom))
        .onChange(of: place) { _, now in
            agent = c.agent(for: now)
            modelId = ""
            approval = ""
            if c.needsConnecting(now) && model.canConnect { connect(c.host(now)) }
        }
        .onChange(of: agent) { _, _ in
            if keepPicks { keepPicks = false; return }
            modelId = ""
            approval = ""
        }
    }

    func agentModel(_ c: NewSessionChoices) -> AgentModelMenu {
        AgentModelMenu(choices: c, place: place, agent: $agent, modelId: $modelId, defaultModel: defaultModel(c))
    }

    func apply(_ t: SessionTemplate, _ c: NewSessionChoices) {
        let wanted = c.agents(for: place).contains { $0.id == t.agent } ? t.agent : c.agent(for: place)
        if wanted != agent { keepPicks = true }
        agent = wanted
        // (Another machine's agent picks its own model.)
        modelId = !host.isEmpty ? "" : t.model
        approval = c.approval(for: wanted, in: project).isEmpty ? "" : t.approval
        text = t.text
        focused = true
    }

    func start() {
        starting = true
        focused = false
        Task {
            let starts = choices?.approval(for: agent, in: project) ?? ""
            let ok = await model.startSession(project: project, host: host, agent: agent, model: modelId, approval: starts.isEmpty ? "" : approval,
                                              text: text, photos: photos)
            starting = false
            if ok {
                text = ""
                photos = []
                if let s = model.session { LiveActivities.start(for: s, model: model) }
            }
        }
    }
}
