import Foundation

/// How a tool's steps are said, as on the desktop: the verb while it runs
/// and once it did, and what it acts on.
struct StepWords: Equatable {
    enum Object: Equatable {
        /// A file, by its path.
        case path
        /// A command or a pattern.
        case code
        /// Words.
        case words
        /// Nothing says it better than the tool's own name.
        case named
    }

    var doing: String
    var did: String
    var object: Object

    static func of(_ tool: String) -> StepWords {
        switch tool.lowercased() {
        case "bash", "shell": StepWords(doing: "Running", did: "Ran", object: .code)
        case "execute": StepWords(doing: "Running", did: "Ran", object: .words)
        case "read": StepWords(doing: "Reading", did: "Read", object: .path)
        case "webfetch": StepWords(doing: "Reading", did: "Read", object: .words)
        case "write": StepWords(doing: "Writing", did: "Wrote", object: .path)
        case "edit", "multiedit", "notebookedit", "apply_patch", "patch": StepWords(doing: "Editing", did: "Edited", object: .path)
        case "glob", "grep": StepWords(doing: "Searching for", did: "Searched", object: .code)
        case "websearch", "search_sessions": StepWords(doing: "Searching for", did: "Searched", object: .words)
        case "todowrite", "todoread", "todo": StepWords(doing: "Planning", did: "Planned", object: .words)
        case "skill": StepWords(doing: "Loading", did: "Loaded", object: .words)
        case "question", "askuserquestion": StepWords(doing: "Asking", did: "Asked", object: .words)
        default: StepWords(doing: "Using", did: "Used", object: .named)
        }
    }

    /// A tool's name as people say it, with what it was given.
    static func named(_ tool: String, _ detail: String) -> String {
        let name = if let mcp = ToolName.mcp(tool) { mcp.server + " " + mcp.tool } else { tool }
        let said = name.replacing("_", with: " ")
        return detail.isEmpty ? said : said + " " + detail
    }

    /// Paths as a sentence names files: "cookie.ts and redirect.ts", each
    /// once with how often, and whole where two share a name.
    static func listed(_ paths: [String]) -> String {
        var files: [(path: String, times: Int)] = []
        for path in paths {
            if let at = files.firstIndex(where: { $0.path == path }) {
                files[at].times += 1
            } else {
                files.append((path, 1))
            }
        }
        let whole = Set(files.map { ChangedFile.name($0.path) }).count < files.count
        let comma = files.count == 1 ? "," : ""
        var said = files.map { file in
            let name = whole ? file.path : ChangedFile.name(file.path)
            return switch file.times {
            case 1: name
            case 2: "\(name)\(comma) twice"
            default: "\(name)\(comma) \(file.times) times"
            }
        }
        guard let last = said.popLast() else { return "" }
        return said.isEmpty ? last : said.joined(separator: ", ") + " and " + last
    }

    /// How long something took, in whole seconds ("" under one).
    static func spent(_ ms: Int64) -> String {
        let s = (ms + 500) / 1000
        return switch s {
        case ..<1: ""
        case ..<60: "\(s) s"
        case ..<3600: "\(s / 60) min \(s % 60) s"
        default: "\(s / 3600) h \(s % 3600 / 60) min"
        }
    }
}
