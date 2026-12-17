import Foundation

/// One line of a turn's steps: what was done, and to what. Calls in a row
/// that did the same to files share one.
public struct WorkStep: Equatable, Sendable, Identifiable {
    /// The call or the thought it's about (the first, of several).
    public var row: Row
    /// "Read", "Ran", "Thought", "Failed".
    public var verb: String
    /// What it was done to (paths, until they're said as a list).
    var objects: [String]
    /// The objects are paths, which steps in a row share a line for.
    var paths = false
    /// What it acts on is code: a command, a pattern.
    public var isCode = false
    public var failed = false

    public var id: String { row.key }

    /// The words after its verb.
    public var object: String {
        paths ? StepWords.listed(objects) : objects.joined(separator: " ")
    }

    /// Longer thoughts are cut on a step's line (about a small phone's).
    static let shortThought = 30

    /// The words under an opened thought: plain, without the line its step
    /// already shows whole ("" when the step says it all).
    public var thought: String {
        guard row.kind == "thinking" else { return "" }
        let plain = row.text.replacing("**", with: "").replacing("`", with: "").trimmingCharacters(in: .whitespacesAndNewlines)
        let about = Self.summarize(row.text)
        guard let newline = plain.firstIndex(of: "\n") else { return plain == about && plain.count <= Self.shortThought ? "" : plain }
        let first = plain[..<newline].drop { $0 == "#" }.trimmingCharacters(in: .whitespaces)
        return first == about && first.count <= Self.shortThought ? plain[newline...].trimmingCharacters(in: .whitespacesAndNewlines) : plain
    }

    /// Longer commands are cut on a step's line (about a small phone's).
    static let shortCommand = 24

    /// The command it ran, when its line can't show all of it.
    public var longCommand: String {
        row.command.count > Self.shortCommand || row.command.contains("\n") ? row.command : ""
    }

    /// Something is under it, once opened.
    public var opens: Bool {
        if row.kind == "thinking" { return !thought.isEmpty }
        return !longCommand.isEmpty || row.code != nil || !row.text.isEmpty || !row.views.isEmpty || !row.error.isEmpty
    }

    init(_ row: Row) {
        self.row = row
        guard row.kind == "tool" else {
            verb = "Thought"
            objects = [Self.summarize(row.text)]
            return
        }
        let words = StepWords.of(row.title)
        failed = row.state == "error"
        let detail = row.subtitle
        var named = words.object == .named
        switch row.state {
        case "error":
            verb = "Failed"
            // What didn't happen names what it would have been.
            named = words.object != .code
        case "running": verb = words.doing
        default: verb = words.did == "Read" && !row.images.isEmpty ? "Looked at" : words.did
        }
        isCode = words.object == .code
        if words.object == .path, detail.isEmpty, !row.files.isEmpty {
            // A patch names no file of its own: what it changed does.
            objects = row.files.map(\.path)
        } else if named {
            objects = [StepWords.named(row.title, detail)]
        } else if words.object == .path, !row.images.isEmpty {
            objects = [ChangedFile.name(detail)]
        } else {
            objects = [detail]
        }
        // (One with something under it keeps a line of its own.)
        paths = words.object == .path && !named && row.images.isEmpty
    }

    /// The steps of `rows`, those in a row that did the same to files in one.
    static func all(_ rows: [Row]) -> [WorkStep] {
        var steps: [WorkStep] = []
        for row in rows {
            let step = WorkStep(row)
            if step.paths, let last = steps.last, last.paths, last.verb == step.verb {
                steps[steps.count - 1].objects += step.objects
            } else {
                steps.append(step)
            }
        }
        return steps
    }

    /// The first line of some reasoning, without Markdown's marks.
    static func summarize(_ text: String) -> String {
        let line = text.split(separator: "\n").lazy.map { $0.trimmingCharacters(in: .whitespaces) }.first { !$0.isEmpty } ?? ""
        let plain = line.drop { $0 == "#" }.filter { $0 != "*" && $0 != "`" }.replacing("__", with: "")
            .trimmingCharacters(in: .whitespaces)
        return plain.count > 100 ? plain.prefix(100).trimmingCharacters(in: .whitespaces) + "…" : plain
    }
}
