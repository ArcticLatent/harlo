import HarloKit
import SwiftUI
import UserNotifications

struct SettingsView: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    @State private var scanning = false
    @State private var forgetting = false
    /// Whether iOS lets the app notify (nil: not read yet).
    @State private var allowed: UNAuthorizationStatus?
    @State private var liveActivities = LiveActivities.enabled
    /// A tab (no Done button), or a sheet.
    var inTab = false
    /// Your name, for the New Session greeting.
    @AppStorage("yourName") private var name = ""
    @AppStorage("undoTurns") private var undoOn = true
    @AppStorage("reviewComments") private var commentsOn = true
    @AppStorage(CodeWrap.key) private var wrapCode = true
    @AppStorage("dictationLanguage") private var dictationLanguage = ""

    var stateText: String {
        switch model.state {
        case .connected: return "Connected"
        case .connecting: return "Connecting…"
        case .waiting(let why): return why.isEmpty ? "Not connected" : why
        case .unpaired: return "Not paired"
        }
    }

    /// Your computer: its name, and how it's reached (or why it isn't).
    func computer(_ host: PairedHarlo) -> some View {
        HStack(spacing: 12) {
            Image(systemName: "desktopcomputer")
                .scaledFont(16, .medium)
                .foregroundStyle(Color(p.foreground))
                .frame(width: 38, height: 38)
                .background { RoundedRectangle(cornerRadius: Corner.card).fill(Color(p.panel)) }
                .overlay { RoundedRectangle(cornerRadius: Corner.card).strokeBorder(Color(p.border), lineWidth: 1) }
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(host.name)
                    .scaledFont(17, .medium)
                    .foregroundStyle(Color(p.strong))
                Text(model.state == .connected ? [stateText, host.lastEndpoint.map(Style.endpointLabel) ?? ""].filter { !$0.isEmpty }.joined(separator: " · ") : stateText)
                    .scaledFont(13.5)
                    .foregroundStyle(Color(p.muted))
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }

    /// A switch with what it does under its name.
    func toggle(_ title: String, _ detail: String, isOn: Binding<Bool>) -> some View {
        Toggle(isOn: isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                Text(detail)
                    .scaledFont(13.5)
                    .foregroundStyle(Color(p.muted))
            }
        }
    }

    var body: some View {
        NavigationStack {
            Form {
                Group {
                // A tab: the app's header and a big title, as the other tabs.
                if inTab {
                    Section {
                        VStack(alignment: .leading, spacing: 18) {
                            AppHeader()
                            BigTitle(text: "Settings")
                        }
                        .listRowBackground(Color.clear)
                        .listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 0, trailing: 0))
                    }
                }
                Section {
                    TextField("Your name", text: $name)
                        .scaledFont(17, .medium)
                        .textContentType(.givenName)
                } header: {
                    SettingsHeader(text: "You")
                } footer: {
                    SettingsFooter(text: "Only on this phone, for the greeting on New Session.")
                }
                if model.demo {
                    Section {
                        Button("Leave the demo") { model.endDemo() }
                    } header: {
                        SettingsHeader(text: "Demo")
                    } footer: {
                        SettingsFooter(text: "Sample sessions; nothing is connected or saved. Leaving it goes back to pairing with Harlo on your computer.")
                    }
                } else if let host = model.host {
                    Section {
                        computer(host)
                        NavigationLink {
                            AddressesView(scanning: $scanning)
                        } label: {
                            LabeledContent("Addresses", value: "\(host.endpoints.count)")
                        }
                        LabeledContent("Harlo's key", value: fingerprint(host.key))
                            .font(Style.mono(13))
                        LabeledContent("Colours", value: (model.theme ?? .standard).family)
                    } header: {
                        SettingsHeader(text: "Computer")
                    }
                }
                if model.host != nil && !model.demo {
                    notifications
                }
                Section {
                    toggle("Undo a turn", "Long-press a reply to put its files back.", isOn: $undoOn)
                    toggle("Comments on changes", "Tap a line of a change to comment on it.", isOn: $commentsOn)
                    toggle("Wrap long lines of code", "Off, long lines stay whole and scroll across.", isOn: $wrapCode)
                } header: {
                    SettingsHeader(text: "Reviewing")
                } footer: {
                    SettingsFooter(text: "Harlo on your computer keeps the snapshots that undo uses; its Settings → Git turns them off.")
                }
                Section {
                    Picker("Language", selection: $dictationLanguage) {
                        ForEach(Dictation.languages, id: \.code) { l in
                            Text(l.name).tag(l.code)
                        }
                    }
                } header: {
                    SettingsHeader(text: "Dictation")
                } footer: {
                    SettingsFooter(text: "Tap the mic beside a message and speak. Recognized on the iPhone itself when it has the language (else by Apple's speech recognition); nothing is kept.")
                }
                Section {
                    LabeledContent("Version", value: Style.version)
                    LabeledContent("This phone's key", value: model.fingerprint)
                        .font(Style.mono(13))
                    Link("Help and support", destination: URL(string: "https://harlo.run/support")!)
                    Link("Privacy policy", destination: URL(string: "https://harlo.run/privacy")!)
                    if !model.demo {
                        Button("Forget \(model.host?.name ?? "Harlo")", role: .destructive) { forgetting = true }
                    }
                } header: {
                    SettingsHeader(text: "About")
                } footer: {
                    SettingsFooter(text: "Harlo lists this phone in Settings → Phone; removing it there unpairs it.")
                }
                }
                // (Rows on the page at its margin, with hairlines between
                // them, as the desktop's settings.)
                .listRowBackground(Color(p.background))
                .listRowSeparatorTint(Color(p.hairline))
                .listRowInsets(EdgeInsets(top: 10, leading: 0, bottom: 10, trailing: 0))
            }
            // (In the tab, its last rows clear the floating tab bar.)
            .contentMargins(.bottom, inTab ? 24 : 0, for: .scrollContent)
            // (In the tab, the other tabs' margins: its header sits where
            // theirs does, the cards 16 from the edges as theirs are.)
            .contentMargins(.horizontal, inTab ? 16 : nil, for: .scrollContent)
            .contentMargins(.top, inTab ? 0 : nil, for: .scrollContent)
            .screen()
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbarVisibility(inTab ? .hidden : .visible, for: .navigationBar)
            .toolbar {
                if !inTab {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { dismiss() }
                    }
                }
            }
            .confirmationDialog("Forget Harlo on this phone?", isPresented: $forgetting, titleVisibility: .visible) {
                Button("Forget", role: .destructive) {
                    model.forget()
                    if !inTab { dismiss() }
                }
            } message: {
                Text("You'll need to scan its QR code again. Harlo keeps this phone in its Devices until you remove it there.")
            }
            .sheet(isPresented: $scanning) {
                ScanSheet { code in
                    scanning = false
                    Task { await model.pair(code) }
                }
            }
        }
        .modifier(Themed())
        .task { allowed = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus }
    }

    /// What harlo tells this phone while the app is closed.
    @ViewBuilder var notifications: some View {
        Section {
            if model.cannotReachPhone {
                Label {
                    Text("Notifications and the Lock Screen need “Reach Harlo from anywhere”, in Settings → Phone on \(model.host?.name ?? "your computer"), or a newer Harlo there.")
                } icon: {
                    Image(systemName: "bell.slash").foregroundStyle(Color(p.warning))
                }
                .scaledFont(15)
            }
            if allowed == .denied {
                Button("Allow in iOS Settings…") {
                    if let url = URL(string: UIApplication.openNotificationSettingsURLString) { UIApplication.shared.open(url) }
                }
            } else if let push = model.push {
                Toggle("Questions and approvals", isOn: Binding(get: { push.asks }, set: { on in Task { await model.setPushWants(asks: on, done: push.done) } }))
                Toggle("Finished runs", isOn: Binding(get: { push.done }, set: { on in Task { await model.setPushWants(asks: push.asks, done: on) } }))
                // (An older harlo doesn't send them.)
                if model.features.contains("limits") {
                    Toggle("Plan limits used up and reset", isOn: Binding(get: { push.limits },
                                                                          set: { on in Task { await model.setPushWants(asks: push.asks, done: push.done, limits: on) } }))
                }
            } else if let problem = Notifications.problem {
                Text(problem).foregroundStyle(Color(p.warning))
            } else {
                Button("Turn on notifications") {
                    Task {
                        await Notifications.register()
                        allowed = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
                    }
                }
            }
            toggle("Live Activities", "A running session on the Lock Screen.", isOn: $liveActivities)
                .onChange(of: liveActivities) { _, on in
                    LiveActivities.enabled = on
                    if !on { LiveActivities.endAll() }
                }
        } header: {
            SettingsHeader(text: "Notifications")
        } footer: {
            SettingsFooter(text: allowed == .denied
                 ? "Notifications are off for Harlo in iOS Settings."
                 : "While the app is closed. Approvals have Allow and Deny on the notification. A session you send a message to shows on the lock screen and in the Dynamic Island while it works (Live Activities). They come from Harlo on your computer through its relay; what they say is encrypted for this phone.")
        }
    }
}
