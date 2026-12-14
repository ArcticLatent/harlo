import Foundation

// What the phone can do beyond reading and answering: start sessions,
// switch their model and modes, send photos, see changed files, and the
// desktop's own colours.

/// A project in harlo (Settings → Projects).
public struct Project: Equatable, Sendable, Identifiable {
    public var id: Int64
    public var name: String
    /// Its folder (`~/…`).
    public var location: String
    /// The agent its new sessions use.
    public var agent: String
    public var icon: String
    /// A theme colour's key (`keyword`, `string`…), or "".
    public var color: String
    /// The shield's mode each agent starts in here ("" none).
    public var approvals: [String: String]
    /// The machine it's on: "" this computer, else a remote host's name.
    public var host: String
    /// The agents a session here can use (that machine's; empty: unknown).
    public var agents: [String]
    /// Its own model per agent (harlo's Settings → Projects): what "Default
    /// model" starts with here.
    public var ownModels: [String: String]

    public init(_ v: JSON) {
        id = v["id"].int ?? -1
        name = v["name"].text
        location = v["where"].text
        agent = v["agent"].text
        icon = v["icon"].text
        color = v["color"].text
        approvals = Self.modes(v["approvals"])
        host = v["host"].text
        agents = (v["agents"].array ?? []).compactMap(\.string)
        ownModels = Self.modes(v["ownModels"])
    }

    static func modes(_ v: JSON) -> [String: String] {
        guard case .object(let o) = v else { return [:] }
        return o.compactMapValues(\.string)
    }
}

/// One of harlo's other machines (its Remote machines), for a new session
/// there.
public struct RemoteMachine: Equatable, Sendable, Identifiable {
    public var host: String
    /// harlo is connected to it now (else it connects first).
    public var connected: Bool
    /// Its home folder there ("" until it's connected).
    public var home: String
    /// The agents found there (empty until it's connected).
    public var agents: [String]

    public var id: String { host }

    public init(host: String, connected: Bool, home: String = "", agents: [String] = []) {
        self.host = host
        self.connected = connected
        self.home = home
        self.agents = agents
    }

    public init(_ v: JSON) {
        host = v["host"].text
        connected = v["connected"].bool ?? false
        home = v["home"].text
        agents = (v["agents"].array ?? []).compactMap(\.string)
    }
}

/// Where a new session starts: a machine's home folder, or a project.
public enum SessionPlace: Hashable, Sendable {
    case home(String)
    case project(Int64)
}

/// An agent harlo can start sessions with.
public struct Agent: Equatable, Sendable, Identifiable {
    public var id: String
    public var label: String
}

/// What a new session can be: where, with which agent and model.
/// What a session ran and touched (harlo's `actions`): every command, every
/// file it read, changed or wrote, other tools too, in order.
public struct ActionLog: Equatable, Sendable {
    public struct Entry: Equatable, Sendable, Identifiable {
        public var id: Int
        /// Unix ms (nil: unknown).
        public var time: Int64?
        /// command, edit, write, read, search, web, agent, other.
        public var kind: String
        public var tool: String
        public var target: String
        /// How it went, in a word or two ("12 passed", "+2 −1").
        public var result: String
        public var failed: Bool
        /// No result yet: still running.
        public var running: Bool

        /// A file it read or changed (opens).
        public var isFile: Bool { ["edit", "write", "read"].contains(kind) && !target.isEmpty && !target.contains(", ") }
    }

    public var entries: [Entry]
    /// Every action (a long session's entries are its latest).
    public var total: Int
    public var commands: Int
    public var failed: Int
    public var changed: [String]
    public var read: [String]

    public init(_ v: JSON) {
        entries = (v["actions"].array ?? []).enumerated().map { i, a in
            Entry(id: i, time: a["ts"].int, kind: a["kind"].text, tool: a["tool"].text, target: a["target"].text, result: a["result"].text,
                  failed: a["error"].bool ?? false, running: a["pending"].bool ?? false)
        }
        total = Int(v["total"].int ?? Int64(entries.count))
        commands = Int(v["commands"].int ?? 0)
        failed = Int(v["failed"].int ?? 0)
        changed = (v["changed"].array ?? []).compactMap(\.string)
        read = (v["read"].array ?? []).compactMap(\.string)
    }
}

/// A session template saved in harlo (its new-session page): an agent, a
/// model, what runs without asking, and a first message, under a name.
public struct SessionTemplate: Equatable, Sendable, Identifiable {
    public var id: String
    public var name: String
    /// "" = the project's agent.
    public var agent: String
    /// `provider/model`; "" = the agent's default.
    public var model: String
    /// The shield's mode ("" = the one it starts in).
    public var approval: String
    public var text: String

    public init(_ v: JSON) {
        id = v["id"].text
        name = v["name"].text
        agent = v["harness"].text
        model = v["model"].text
        approval = v["approval"].text
        text = v["text"].text
    }
}

public struct NewSessionChoices: Equatable, Sendable {
    /// Templates saved in harlo.
    public var templates: [SessionTemplate]
    public var projects: [Project]
    public var agents: [Agent]
    public var defaultAgent: String
    /// Models used before, most recent first: (agent, `provider/model`).
    public var models: [(agent: String, model: String)]
    /// The shield's mode each agent starts in, outside a project.
    public var approvals: [String: String]
    /// Every model each agent offers (as harlo's Settings → Agents reads
    /// them): `provider/model` and its name.
    public var agentModels: [String: [(id: String, name: String)]]
    /// Who made each of those models: `provider/model` to a logo's id
    /// (none from a harlo that doesn't say).
    public var makers: [String: String]
    /// harlo's other machines (empty from a harlo before 1.2).
    public var hosts: [RemoteMachine]

    public init(_ v: JSON) {
        hosts = (v["machines"].array ?? []).map(RemoteMachine.init).filter { !$0.host.isEmpty }
        projects = (v["projects"].array ?? []).map(Project.init)
        templates = (v["templates"].array ?? []).map(SessionTemplate.init).filter { !$0.id.isEmpty && !$0.name.isEmpty }
        agents = (v["agents"].array ?? []).map { Agent(id: $0["id"].text, label: $0["label"].text) }
        defaultAgent = v["defaultAgent"].text
        models = (v["models"].array ?? []).map { ($0["harness"].text, $0["model"].text) }
        approvals = Project.modes(v["approvals"])
        agentModels = (v["agentModels"].object ?? [:]).mapValues { list in (list.array ?? []).map { (id: $0["id"].text, name: $0["name"].text) } }
        var makers: [String: String] = [:]
        for list in (v["agentModels"].object ?? [:]).values {
            for model in list.array ?? [] where !model["maker"].text.isEmpty {
                makers[model["id"].text] = model["maker"].text
            }
        }
        self.makers = makers
    }

    /// The logo for model `id` (`provider/model`): as harlo names it, else
    /// its provider's own id ("" for no model).
    public func maker(of id: String) -> String {
        makers[id] ?? (id.contains("/") ? String(id.prefix { $0 != "/" }) : "")
    }

    /// The shield's mode `agent` starts in, in `project` ("" none).
    public func approval(for agent: String, in project: Project?) -> String {
        (project?.approvals ?? approvals)[agent] ?? ""
    }

    /// The agents a new session in `project` can use (its machine's).
    public func agents(for project: Project?) -> [Agent] {
        guard let p = project, !p.agents.isEmpty else { return agents }
        return agents.filter { p.agents.contains($0.id) }
    }

    /// The agent a new session in `project` starts with (nil: no project).
    public func agent(for project: Project?) -> String {
        let offered = agents(for: project)
        let wanted = project?.agent ?? defaultAgent
        return offered.contains { $0.id == wanted } ? wanted : (offered.first?.id ?? wanted)
    }

    /// The project a place is (nil: a home folder).
    public func project(_ place: SessionPlace) -> Project? {
        guard case .project(let id) = place else { return nil }
        return projects.first { $0.id == id }
    }

    /// The machine a place is on ("" harlo's computer).
    public func host(_ place: SessionPlace) -> String {
        switch place {
        case .home(let h): return h
        case .project: return project(place)?.host ?? ""
        }
    }

    /// One of harlo's other machines (nil: harlo's computer, or one it
    /// doesn't list).
    public func machine(_ host: String) -> RemoteMachine? {
        host.isEmpty ? nil : hosts.first { $0.host == host }
    }

    /// A place on another machine harlo has to connect to first.
    public func needsConnecting(_ place: SessionPlace) -> Bool {
        machine(host(place)).map { !$0.connected } ?? false
    }

    /// The agents a new session there can use (that machine's).
    public func agents(for place: SessionPlace) -> [Agent] {
        if case .home(let h) = place, let m = machine(h) {
            return agents.filter { m.agents.contains($0.id) }
        }
        return agents(for: project(place))
    }

    /// The agent a new session there starts with.
    public func agent(for place: SessionPlace) -> String {
        guard case .home(let h) = place, !h.isEmpty else { return agent(for: project(place)) }
        let offered = agents(for: place)
        return offered.contains { $0.id == defaultAgent } ? defaultAgent : (offered.first?.id ?? defaultAgent)
    }

    /// The machines, this computer first: their names ("" this computer),
    /// each with its projects (and the machines without any).
    public var machines: [(host: String, projects: [Project])] {
        var order: [String] = [""]
        for p in projects where !order.contains(p.host) { order.append(p.host) }
        for m in hosts where !order.contains(m.host) { order.append(m.host) }
        order.sort { a, b in a.isEmpty != b.isEmpty ? a.isEmpty : a < b }
        return order.map { h in (h, projects.filter { $0.host == h }) }
    }

    /// A machine connected now: what it says, into the choices.
    public mutating func connected(_ m: RemoteMachine) {
        if let i = hosts.firstIndex(where: { $0.host == m.host }) { hosts[i] = m } else { hosts.append(m) }
    }

    /// Models used before with `agent`.
    public func models(for agent: String) -> [String] {
        var seen = Set<String>()
        return models.filter { $0.agent == agent && !$0.model.isEmpty && seen.insert($0.model).inserted }.map(\.model)
    }

    /// What a new session with `agent` can start with: models used before
    /// first, then every other one it offers.
    public func modelChoices(for agent: String) -> [(id: String, name: String)] {
        let all = agentModels[agent] ?? []
        let recent = models(for: agent).map { m in (id: m, name: all.first { $0.id == m }?.name ?? m) }
        let used = Set(recent.map(\.id))
        return recent + all.filter { !used.contains($0.id) && !$0.id.isEmpty }
    }

    public static func == (a: Self, b: Self) -> Bool {
        a.projects == b.projects && a.templates == b.templates && a.agents == b.agents && a.defaultAgent == b.defaultAgent
            && a.models.map { "\($0.agent)\t\($0.model)" } == b.models.map { "\($0.agent)\t\($0.model)" }
            && a.agentModels.mapValues { $0.map(\.id) } == b.agentModels.mapValues { $0.map(\.id) }
            && a.makers == b.makers
    }
}

/// A model a running session can switch to.
public struct ModelChoice: Equatable, Sendable, Identifiable {
    public var provider: String
    public var modelId: String
    public var name: String
    /// It thinks (thinking levels apply).
    public var reasoning: Bool
    /// Its provider as the provider names itself ("Anthropic"); the id
    /// when it has no other.
    public var providerName: String

    public var id: String { provider + "/" + modelId }

    /// A model's id as people say it: the provider off the front, and a
    /// Claude id as its picker names it ("claude-opus-5-5" → "Opus 5.5").
    public static func said(_ id: String) -> String {
        let last = id.split(separator: "/").last.map(String.init) ?? id
        let parts = last.split(separator: "-").map(String.init)
        guard parts.count >= 3, parts[0] == "claude", let major = Int(parts[2]) else { return last }
        let family = parts[1].prefix(1).uppercased() + parts[1].dropFirst()
        let minor = parts.count > 3 ? Int(parts[3]) : nil
        return minor.map { "\(family) \(major).\($0)" } ?? "\(family) \(major)"
    }

    public init(_ v: JSON) {
        provider = v["provider"].text
        modelId = v["id"].text
        name = v["name"].string.flatMap { $0.isEmpty ? nil : $0 } ?? v["id"].text
        reasoning = v["reasoning"].bool ?? false
        providerName = v["providerName"].string.flatMap { $0.isEmpty ? nil : $0 } ?? v["provider"].text
    }
}

/// A session's approval mode.
public struct Modes: Equatable, Sendable {
    /// `always-ask`, `write`, `yolo`; "" when the agent has none.
    public var approval: String
    public var approvals: [String]

    public init(_ v: JSON) {
        approval = v["approval"].text
        approvals = (v["approvals"].array ?? []).compactMap(\.string)
    }

    public init(approval: String = "", approvals: [String] = []) {
        self.approval = approval
        self.approvals = approvals
    }

    /// An approval mode for people.
    public static func label(_ mode: String) -> String {
        ["always-ask": "Ask before tools", "write": "Allow edits", "yolo": "Allow everything"][mode] ?? mode
    }

    /// The same, in a word (the composer's chip).
    public static func short(_ mode: String) -> String {
        ["always-ask": "Ask", "write": "Edits", "yolo": "Auto"][mode] ?? mode
    }
}

/// What the session header shows: its name, model, thinking and usage.
public struct SessionInfo: Equatable, Sendable {
    public var title = ""
    public var model = ""
    /// `provider/id`.
    public var modelId = ""
    /// Who made the model: a logo's id ("" not known).
    public var maker = ""
    public var thinking = ""
    public var contextTokens: Int64 = 0
    public var contextWindow: Int64 = 0
    /// USD so far.
    public var cost: Double = 0
    /// The context size the agent compacts at on its own (0: it won't, or
    /// harlo doesn't know).
    public var compactAt: Int64 = 0
    /// Its last message was refused: its plan's limit is used up.
    public var limitRefused = false

    public init() {}

    public init(_ v: JSON) {
        title = v["title"].text
        model = v["model"].text
        modelId = v["modelId"].text
        maker = v["maker"].text
        thinking = v["thinking"].text
        contextTokens = v["contextTokens"].int ?? 0
        contextWindow = v["contextWindow"].int ?? 0
        cost = v["cost"].double ?? 0
        compactAt = v["compactAt"].int ?? 0
        limitRefused = v["limitRefused"].bool ?? false
    }

    /// How full the context is, 0…1 (0 when unknown).
    public var contextUsed: Double {
        contextWindow > 0 ? min(1, Double(contextTokens) / Double(contextWindow)) : 0
    }
}

/// A slash command the agent takes in a message.
public struct SlashCommand: Equatable, Sendable, Identifiable {
    public var name: String
    public var description: String
    /// What it takes, e.g. `<plan|scan>`.
    public var hint: String
    public var id: String { name }

    public init(name: String, description: String = "", hint: String = "") {
        self.name = name
        self.description = description
        self.hint = hint
    }

    /// Commands for what's typed: `/` and a start of the name (or a part of
    /// it), name starts first. Nothing once a space follows the name.
    public static func matching(_ commands: [SlashCommand], typed: String) -> [SlashCommand] {
        guard typed.hasPrefix("/"), !typed.contains(" "), !typed.contains("\n") else { return [] }
        let q = typed.dropFirst().lowercased()
        let starts = commands.filter { $0.name.lowercased().hasPrefix(q) }
        let inside = commands.filter { !$0.name.lowercased().hasPrefix(q) && $0.name.lowercased().contains(q) }
        return starts + inside
    }
}

/// The agent's todo list: phases of tasks.
public struct TodoPhase: Equatable, Sendable, Identifiable {
    public struct Task: Equatable, Sendable, Identifiable {
        public var content: String
        /// pending | in_progress | completed | blocked …
        public var status: String
        public var id: String { content }
    }

    public var name: String
    public var tasks: [Task]
    public var id: String { name }

    public static func list(_ v: JSON) -> [TodoPhase] {
        (v.array ?? []).map { p in
            TodoPhase(name: p["name"].text, tasks: (p["tasks"].array ?? []).map { Task(content: $0["content"].text, status: $0["status"].text) })
        }
    }

    public var done: Int { tasks.count(where: { $0.status == "completed" }) }
}

/// The session's repository: its branch and changed files.
public struct Changes: Equatable, Sendable {
    public struct File: Equatable, Sendable, Identifiable {
        public var path: String
        /// The old path of a rename.
        public var from: String
        /// `M`, `A`, `D`, `R`, `?` (new, untracked), …
        public var status: String
        public var staged: Bool
        public var untracked: Bool
        public var conflicted: Bool
        public var id: String { path }

        /// The file's name, and the folder it's in.
        public var name: String { path.split(separator: "/").last.map(String.init) ?? path }
        public var folder: String {
            guard let slash = path.lastIndex(of: "/") else { return "" }
            return String(path[..<slash])
        }
    }

    /// A repository in a folder of them (the session's folder isn't one).
    public struct Repo: Equatable, Sendable, Identifiable {
        /// Its place in the folder ("group/tools").
        public var name: String
        public var branch: String
        public var ahead: Int
        public var behind: Int
        public var changes: Int
        public var id: String { name }
    }

    public var branch: String
    public var ahead: Int
    public var behind: Int
    public var files: [File]
    /// A folder of repositories: each (their files' paths start with its
    /// name); empty for one repository.
    public var repos: [Repo]

    /// A repository's files (a folder of them).
    public func files(in repo: Repo) -> [File] {
        files.filter { $0.path.hasPrefix(repo.name + "/") }
    }

    public init(_ v: JSON) {
        repos = (v["repos"].array ?? []).map {
            Repo(name: $0["name"].text, branch: $0["branch"].text, ahead: Int($0["ahead"].int ?? 0), behind: Int($0["behind"].int ?? 0), changes: Int($0["changes"].int ?? 0))
        }
        branch = v["branch"].text
        ahead = Int(v["ahead"].int ?? 0)
        behind = Int(v["behind"].int ?? 0)
        files = (v["files"].array ?? []).map {
            File(path: $0["path"].text, from: $0["from"].text, status: $0["status"].text,
                 staged: $0["staged"].bool ?? false, untracked: $0["untracked"].bool ?? false, conflicted: $0["conflicted"].bool ?? false)
        }
    }
}

/// One file's diff, read-only.
public struct FileDiff: Equatable, Sendable {
    public struct Line: Equatable, Sendable {
        public enum Kind: String, Sendable { case added = "+", removed = "-", context = " ", noNewline = "\\" }
        public var kind: Kind
        public var old: Int?
        public var new: Int?
        public var text: String
        /// Its HTML coloured as code (harlo's `.sN` spans), empty from an
        /// older harlo.
        public var html: String = ""

        /// As styled spans, coloured when harlo sent its HTML.
        public var spans: [Span] { html.isEmpty ? [Span(text, code: true)] : RichText.codeLine(html) }
    }

    public struct Hunk: Equatable, Sendable {
        public var header: String
        public var lines: [Line]
    }

    public var path: String
    public var binary: Bool
    public var added: Int
    public var removed: Int
    public var hunks: [Hunk]
    /// Too long: the rest wasn't sent.
    public var cut: Bool

    public init(_ v: JSON) {
        path = v["path"].text
        binary = v["binary"].bool ?? false
        added = Int(v["added"].int ?? 0)
        removed = Int(v["removed"].int ?? 0)
        cut = v["cut"].bool ?? false
        hunks = (v["hunks"].array ?? []).map { h in
            Hunk(header: h["header"].text, lines: (h["lines"].array ?? []).map { l in
                Line(kind: Line.Kind(rawValue: l["k"].text) ?? .context, old: l["o"].int.map(Int.init), new: l["n"].int.map(Int.init), text: l["t"].text, html: l["h"].text)
            })
        }
    }
}

/// A photo for a message (JPEG or PNG, already made small enough).
public struct Photo: Equatable, Sendable, Identifiable {
    public var id = UUID()
    public var data: Data
    public var mimeType: String

    public init(data: Data, mimeType: String = "image/jpeg") {
        self.data = data
        self.mimeType = mimeType
    }

    var json: JSON { ["data": .string(data.base64EncodedString()), "mimeType": .string(mimeType)] }
}

// ---- the desktop's colours -------------------------------------------------

/// A colour, 0…1 per channel.
public struct RGBA: Codable, Equatable, Sendable {
    public var r: Double
    public var g: Double
    public var b: Double
    public var a: Double

    public init(_ r: Double, _ g: Double, _ b: Double, _ a: Double = 1) {
        (self.r, self.g, self.b, self.a) = (r, g, b, a)
    }

    /// `#RRGGBB`, or `#AARRGGBB` (Qt's order, as harlo sends them).
    public init?(hex: String) {
        guard hex.hasPrefix("#"), let n = UInt64(hex.dropFirst(), radix: 16) else { return nil }
        let c = { (shift: UInt64) in Double((n >> shift) & 0xff) / 255 }
        switch hex.count {
        case 7: self.init(c(16), c(8), c(0))
        case 9: self.init(c(16), c(8), c(0), c(24))
        default: return nil
        }
    }

    /// This colour over `base` (opaque).
    public func over(_ base: RGBA) -> RGBA {
        RGBA(base.r + (r - base.r) * a, base.g + (g - base.g) * a, base.b + (b - base.b) * a)
    }

    /// Between `self` (0) and `other` (1).
    public func mix(_ other: RGBA, _ t: Double) -> RGBA {
        RGBA(r + (other.r - r) * t, g + (other.g - g) * t, b + (other.b - b) * t, 1)
    }

    public var luminance: Double { 0.2126 * r + 0.7152 * g + 0.0722 * b }

    /// Relative luminance, as contrast is measured (WCAG).
    public var relativeLuminance: Double {
        let lin = { (v: Double) in v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
        return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    /// The contrast ratio with `other` (1 to 21).
    public func contrast(with other: RGBA) -> Double {
        let (x, y) = (relativeLuminance, other.relativeLuminance)
        return (max(x, y) + 0.05) / (min(x, y) + 0.05)
    }

    /// This colour, moved toward `ink` just enough to read as small text on
    /// `background` (4.5:1, or `ratio`): a theme's bright orange on white, say.
    public func legible(on background: RGBA, toward ink: RGBA, ratio: Double = 4.5) -> RGBA {
        var t = 0.0, c = self
        while c.contrast(with: background) < ratio && t < 1 {
            t += 0.05
            c = mix(ink, t)
        }
        return c
    }

    /// `#rrggbb` (opaque).
    public var hex: String {
        let c = { (v: Double) in String(format: "%02x", Int((max(0, min(1, v)) * 255).rounded())) }
        return "#" + c(r) + c(g) + c(b)
    }
}

/// One variant (dark or light) of a theme, as the desktop's Theme.qml
/// reads it.
public struct Palette: Codable, Equatable, Sendable {
    public var background: RGBA
    /// The sidebar's (lists, the composer).
    public var sidebar: RGBA
    public var foreground: RGBA
    public var muted: RGBA
    public var elevated: RGBA
    public var subtle: RGBA
    public var border: RGBA
    public var userBubble: RGBA
    public var primary: RGBA
    public var codeBackground: RGBA
    public var error: RGBA
    public var warning: RGBA
    public var success: RGBA
    public var info: RGBA
    public var link: RGBA
    public var inlineCode: RGBA
    /// Highlighted code's token colours (`.s1` … `.s11`), by number.
    public var tokens: [String: RGBA]
    public var isLight: Bool

    /// From a theme's `colors` (nil when its basics are missing).
    public init?(_ c: JSON, light: Bool) {
        let col = { (v: JSON) in v.string.flatMap { RGBA(hex: $0) } }
        guard let bg = col(c["surface"]["background"]), let fg = col(c["surface"]["foreground"]), let primary = col(c["primary"]["base"]) else { return nil }
        background = bg
        foreground = fg
        self.primary = primary
        isLight = light
        sidebar = col(c["surface"]["muted"]) ?? bg
        muted = col(c["surface"]["mutedForeground"]) ?? fg.mix(bg, 0.4)
        elevated = col(c["surface"]["elevated"]) ?? bg
        subtle = col(c["surface"]["subtle"]) ?? elevated
        border = (col(c["chat"]["divider"]) ?? fg.mix(bg, 0.85)).over(bg)
        userBubble = (col(c["chat"]["userMessageBackground"]) ?? elevated).over(bg)
        codeBackground = (col(c["syntax"]["base"]["background"]) ?? col(c["markdown"]["inlineCodeBackground"]) ?? elevated).over(bg)
        // (Status colours are text too: each made to read on the page.)
        error = (col(c["status"]["error"]) ?? RGBA(0.85, 0.25, 0.25)).legible(on: bg, toward: fg)
        warning = (col(c["status"]["warning"]) ?? RGBA(0.9, 0.6, 0.2)).legible(on: bg, toward: fg)
        success = (col(c["status"]["success"]) ?? RGBA(0.3, 0.7, 0.4)).legible(on: bg, toward: fg)
        info = col(c["status"]["info"]) ?? primary
        link = col(c["markdown"]["link"]) ?? primary
        inlineCode = col(c["markdown"]["inlineCode"]) ?? primary
        let s = c["syntax"]["base"], h = c["syntax"]["highlights"]
        let named: [(Int, JSON)] = [(1, s["comment"]), (2, s["keyword"]), (3, s["string"]), (4, s["number"]), (5, s["function"]),
                                    (6, s["variable"]), (7, s["type"]), (8, s["operator"]), (9, h["diffAdded"]), (10, h["diffRemoved"]), (11, h["diffModified"])]
        tokens = [:]
        for (n, v) in named { if let c = col(v) { tokens[String(n)] = c } }
    }

    public func token(_ n: Int) -> RGBA? { tokens[String(n)] }

    // ---- roles, as the desktop's Theme.qml: what screens are built from ----

    /// Cards on the background: a run, code, the composer.
    public var raised: RGBA { background.mix(foreground, 0.035) }
    /// Lines between messages and sections: barely there.
    public var hairline: RGBA { background.mix(foreground, isLight ? 0.08 : 0.075) }

    /// A list's rows: the open one, and a field on the sidebar.
    public var rowSelected: RGBA { sidebar.mix(foreground, isLight ? 0.075 : 0.085) }
    public var well: RGBA { sidebar.mix(foreground, isLight ? 0.05 : 0.045) }
    /// Text: times and hints; section labels (small, uppercase).
    public var faint: RGBA { muted.mix(background, 0.32) }
    public var label: RGBA { muted.mix(background, 0.12) }
    /// The accent as a quiet fill (badges, soft highlights).
    public var accentSoft: RGBA { RGBA(primary.r, primary.g, primary.b, isLight ? 0.12 : 0.17) }

    // ---- the desktop's workspace roles (Harlo Dark and Light) ----

    /// Titles and names: a step stronger than body text.
    public var strong: RGBA { foreground.mix(isLight ? RGBA(0, 0, 0) : RGBA(1, 1, 1), isLight ? 0.35 : 0.65) }
    /// Cards on the page: an approval's command, the composer, a field.
    public var card: RGBA { elevated }
    /// A quieter surface than a card: a question, a list of choices.
    public var panel: RGBA { isLight ? background.mix(sidebar, 0.5) : background.mix(elevated, 0.3) }
    /// The chosen row (a project, a tab, a filter), in the accent's tint.
    public var active: RGBA { accentSoft.over(background) }
    /// Your message's block: the accent's faintest tint on a light page
    /// (a white card would hardly show there), a card on a dark one.
    public var message: RGBA { isLight ? RGBA(primary.r, primary.g, primary.b, 0.075).over(background) : userBubble }

    /// A status colour as a soft fill behind its own text: an approval
    /// waiting (amber), lines added (green) or taken out (red).
    public func soft(_ c: RGBA) -> RGBA {
        if !isLight { return RGBA(c.r, c.g, c.b, 0.13).over(background) }
        // (Light: the colour at full strength, paled, so it stays warm or
        // green rather than going grey.)
        let top = max(c.r, c.g, c.b, 0.001)
        let pale = RGBA(c.r / top, c.g / top, c.b / top).mix(RGBA(1, 1, 1), 0.86)
        let k = background.luminance
        return RGBA(pale.r * k, pale.g * k, pale.b * k)
    }

    /// An approval's card and a waiting session: amber.
    public var warningSoft: RGBA { soft(warning) }

    /// Text on an amber fill (Allow once).
    public var onWarning: RGBA {
        warning.luminance > 0.55 ? background.mix(RGBA(0, 0, 0), 0.4) : RGBA(1, 1, 1)
    }

    /// A model provider's tile (by its logo's id): the brand's colour behind
    /// the logo and the logo's colour on it, as Lobe Icons draws its
    /// avatars; no colour for a logo that brings its own. A quiet grey for
    /// a provider with no brand colour here, and for one not known.
    public func makerTile(_ id: String) -> (fill: RGBA, ink: RGBA?) {
        let black = RGBA(0, 0, 0)
        let white = RGBA(1, 1, 1)
        switch id {
        case "anthropic": return (Self.rgb(0xF1F0E8), Self.rgb(0x141413))
        case "claude-code": return (Self.rgb(0x09090B), Self.rgb(0xD97757))
        case "openai", "zai-coding-plan", "opencode", "github-copilot", "cursor", "command-code", "wafer.ai":
            return (black, white)
        case "openrouter": return (black, Self.rgb(0xC8FF00))
        case "kimi-for-coding": return (black, nil)
        case "google", "together", "bailian-coding-plan", "vllm", "llmapi", "llmapi-detailed": return (white, nil)
        case "xai", "ollama": return (white, black)
        case "zhipuai-coding-plan": return (Self.rgb(0x3859FF), white)
        case "deepseek": return (Self.rgb(0x4D6BFE), white)
        case "minimax-coding-plan", "minimax-cn-coding-plan": return (Self.rgb(0xF23F5D), white)
        case "mistral": return (Self.rgb(0xFA520F), white)
        case "groq": return (Self.rgb(0xF55036), white)
        case "cerebras": return (Self.rgb(0xF15A29), white)
        case "fireworks": return (Self.rgb(0x5019C5), white)
        case "cline": return (Self.rgb(0x323B43), white)
        case "lmstudio": return (Self.rgb(0x4338CA), white)
        default:
            let grey = RGBA(0.733, 0.745, 0.776)
            return (isLight ? grey.mix(white, 0.2) : grey, RGBA(0.09, 0.075, 0.11))
        }
    }

    /// A colour from its `0xRRGGBB` number.
    private static func rgb(_ hex: UInt32) -> RGBA {
        RGBA(Double((hex >> 16) & 0xFF) / 255, Double((hex >> 8) & 0xFF) / 255, Double(hex & 0xFF) / 255)
    }

    /// Text on a primary-coloured fill.
    public var onPrimary: RGBA {
        primary.luminance > 0.55 ? RGBA(0.1, 0.1, 0.1) : (isLight ? RGBA(1, 1, 1) : RGBA(0.1, 0.075, 0.063))
    }

    /// A status dot's colour (as the desktop's sidebar).
    public func status(_ status: String) -> RGBA {
        switch status {
        case "busy", "starting": return info
        case "input": return warning
        case "unread": return primary
        case "live", "idle": return success
        case "exited": return error
        default: return muted
        }
    }

    /// A project colour by key (Settings → Projects), nil for none.
    public func projectColor(_ key: String) -> RGBA? {
        switch key {
        case "keyword": return token(2)
        case "string": return token(3)
        case "number": return token(4)
        case "type": return token(7)
        case "function": return token(5)
        case "comment": return token(1)
        case "error": return error
        case "primary": return primary
        case "success": return success
        default: return nil
        }
    }
}

/// The desktop's theme: its family and both variants, and its mode
/// (`system`, `dark`, `light`).
public struct Theme: Codable, Equatable, Sendable {
    public var family: String
    public var mode: String
    public var dark: Palette
    public var light: Palette

    public init?(_ v: JSON) {
        guard let dark = Palette(v["dark"], light: false), let light = Palette(v["light"], light: true) else { return nil }
        family = v["family"].text
        mode = v["mode"].text
        self.dark = dark
        self.light = light
    }

    public func palette(dark isDark: Bool) -> Palette { isDark ? dark : light }
}

/// Undoing a turn (harlo's `undoPlan` / `undo`): files that come back as
/// they were before the message, files that go (new since), whether commits
/// were made since (they stay), how many of your messages follow it.
public struct UndoPlan: Equatable, Sendable {
    public var restore: [String]
    public var remove: [String]
    public var headMoved: Bool
    public var later: Int
    /// Done (`undo`), or only looked at (`undoPlan`).
    public var done: Bool

    public init(_ v: JSON) {
        restore = (v["restore"].array ?? []).compactMap(\.string)
        remove = (v["remove"].array ?? []).compactMap(\.string)
        headMoved = v["headMoved"].bool ?? false
        later = Int(v["later"].int ?? 0)
        done = v["done"].bool ?? false
    }

    public var changes: Int { restore.count + remove.count }
}

/// A review comment on a line of a diff, for the agent (the phone's diff
/// view; the desktop's makes the same message).
public struct ReviewComment: Equatable, Sendable, Identifiable {
    public var path: String
    /// "new" (the file as it is), or "old" (a line that was removed).
    public var side: String
    public var line: Int
    public var code: String
    public var text: String
    public var id: String { "\(path):\(side):\(line)" }

    public init(path: String, side: String, line: Int, code: String, text: String) {
        self.path = path
        self.side = side
        self.line = line
        self.code = code
        self.text = text
    }

    /// The comments as one message to the agent: each one's file and line,
    /// its code, and what to do.
    public static func message(_ comments: [ReviewComment]) -> String {
        var lines = ["Review comments on your changes. Please address each one:", ""]
        for c in comments.sorted(by: { ($0.path, $0.line) < ($1.path, $1.line) }) {
            let code = c.code.trimmingCharacters(in: .whitespaces).replacing("`", with: "'")
            lines.append("- `\(c.path):\(c.line)`" + (c.side == "old" ? " (a line you removed)" : "") + (code.isEmpty ? "" : ": `\(code)`"))
            for t in c.text.split(separator: "\n", omittingEmptySubsequences: false) { lines.append("  " + t) }
        }
        return lines.joined(separator: "\n")
    }
}
