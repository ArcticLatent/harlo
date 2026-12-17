/// A kind of step, as a summary counts it: "ran 2 commands", "searched the
/// project".
struct WorkKind: Equatable {
    var symbol: String
    var verb: String
    var object: String
    /// Said with how many.
    var counted = false

    init(_ tool: String) {
        switch tool.lowercased() {
        case "bash", "shell": self.init("terminal", "ran", "command", counted: true)
        case "execute": self.init("terminal", "ran", "script", counted: true)
        case "read": self.init("doc.text", "read", "file", counted: true)
        case "webfetch": self.init("globe", "read", "page", counted: true)
        case "glob", "grep": self.init("magnifyingglass", "searched", "the project")
        case "websearch": self.init("globe", "searched", "the web")
        case "search_sessions": self.init("magnifyingglass", "searched", "past sessions")
        case "todowrite", "todoread", "todo": self.init("checklist", "updated", "the todos")
        case "skill": self.init("book", "loaded", "skill", counted: true)
        case "write", "edit", "multiedit", "notebookedit", "apply_patch", "patch": self.init("doc.text", "edited", "file", counted: true)
        default: self.init("wrench.and.screwdriver", "used", StepWords.named(tool, ""))
        }
    }

    private init(_ symbol: String, _ verb: String, _ object: String, counted: Bool = false) {
        self.symbol = symbol
        self.verb = verb
        self.object = object
        self.counted = counted
    }

    func said(_ count: Int) -> String {
        counted ? "\(verb) \(count) \(object)\(count == 1 ? "" : "s")" : "\(verb) \(object)"
    }
}
