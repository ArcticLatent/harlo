import Foundation

/// What the agent does now, as the line at the conversation's end says it.
public struct Doing: Equatable, Sendable {
    /// "Editing", "Thinking", "Waiting for your approval".
    public var verb: String
    /// What it does it to ("sidebar.rs", "to run a command").
    public var object = ""
    /// The object is code: a command, a pattern.
    public var isCode = false
    /// It waits for you: an SF Symbol in place of the spinner ("" none).
    public var waits = ""
    /// Since when (unix ms; 0 unknown).
    public var since: Int64 = 0

    public init(verb: String, object: String = "", isCode: Bool = false, waits: String = "", since: Int64 = 0) {
        self.verb = verb
        self.object = object
        self.isCode = isCode
        self.waits = waits
        self.since = since
    }

    public var text: String { object.isEmpty ? verb : verb + " " + object }

    /// Waiting for your answer to `request`.
    init(_ request: UIRequest) {
        if request.approval {
            self.init(verb: "Waiting for your approval", object: request.wants.isEmpty ? "" : "to " + request.wants, waits: "exclamationmark.shield")
        } else {
            self.init(verb: "Waiting for your answer", waits: "questionmark.circle")
        }
    }

    /// What the rows of the turn going on say.
    init(turn: ArraySlice<Row>) {
        if let tool = turn.last(where: { $0.kind == "tool" && $0.state == "running" }) {
            let words = StepWords.of(tool.title)
            let object = switch words.object {
            case .path: ChangedFile.name(tool.subtitle)
            case .named: StepWords.named(tool.title, tool.subtitle)
            case .code, .words: tool.subtitle
            }
            self.init(verb: words.doing, object: object, isCode: words.object == .code, since: tool.time)
        } else if let last = turn.last, last.kind == "thinking" {
            self.init(verb: "Thinking", object: WorkStep.summarize(last.text), since: last.time)
        } else if let last = turn.last, last.isAnswer {
            self.init(verb: "Writing", since: last.time)
        } else {
            self.init(verb: "Working")
        }
    }
}
