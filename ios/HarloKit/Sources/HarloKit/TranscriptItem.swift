/// What the transcript shows, in order: what was said and decided, and
/// each turn's work in one place after it (as on the desktop).
public enum TranscriptItem: Identifiable, Equatable, Sendable {
    /// A message, an answer, a decision, a notice, a subagent.
    case row(Row)
    /// What a call drew for the conversation (pictures, a video, buttons),
    /// after the answer it's for.
    case made(Row)
    /// What a turn that's over did.
    case work(Work)
    /// What the agent does now, and its steps so far.
    case live(Doing, Work)

    public var id: String {
        switch self {
        case .row(let row): row.key
        case .made(let row): "made/" + row.key
        case .work(let work): work.id
        case .live: "live"
        }
    }

    /// Gathers each turn's calls and thoughts after its answers; `doing`:
    /// what the agent does now, while the last turn goes on.
    public static func build(_ rows: [Row], doing: Doing? = nil) -> [TranscriptItem] {
        var out: [TranscriptItem] = []
        var start = 0
        for at in rows.indices.dropFirst() where rows[at].startsPart(after: rows[at - 1]) {
            out += part(rows[start..<at], doing: nil)
            start = at
        }
        return out + part(rows[start...], doing: doing)
    }

    /// The items of one prompt and all that answers it. The work comes
    /// after the last answer or step: what happened since, such as a stop,
    /// stays below it.
    private static func part(_ rows: ArraySlice<Row>, doing: Doing?) -> [TranscriptItem] {
        var items: [TranscriptItem] = []
        var steps: [Row] = []
        var made: [TranscriptItem] = []
        var after = 0
        for row in rows {
            if row.isStep {
                steps.append(row)
                if row.drawsForTheChat { made.append(.made(row)) }
            } else {
                items.append(.row(row))
                guard row.isAnswer || row.kind == "tool" else { continue }
                if row.isAnswer {
                    // (The words introduce what was made.)
                    items += made
                    made = []
                }
            }
            after = items.count
        }
        if let doing {
            return items + made + [.live(doing, Work(rows: steps, running: true))]
        }
        items.insert(contentsOf: made + (steps.isEmpty ? [] : [.work(Work(rows: steps))]), at: after)
        return items
    }
}

extension Row {
    /// The agent's own words.
    var isAnswer: Bool { ["markdown", "code", "codePart", "images"].contains(kind) }

    /// A step of the turn's work: a call or a thought, but for a subagent
    /// (a session of its own), a call you declined and a command you ran,
    /// which stay where they happened.
    var isStep: Bool {
        kind == "thinking" || (kind == "tool" && !isSubagent && !isDeclined && !isYourCommand)
    }

    public var isSubagent: Bool { !child.isEmpty || title.hasPrefix("Subagent") }

    public var isDeclined: Bool { state == "error" && result == "Declined" }

    /// A shell command you ran in the session (an agent's has its call's key).
    public var isYourCommand: Bool {
        kind == "tool" && title == "shell" && callId.isEmpty && !key.contains("/tool/")
    }

    /// The call you declined, as its line names it.
    public var declinedCall: String { subtitle.isEmpty ? title : subtitle }

    /// What you said as you declined it ("" nothing): the rest of its
    /// error is for the model.
    public var reasonGiven: String {
        guard let said = error.firstRange(of: " said: ") else { return "" }
        let words = error[said.upperBound...].trimmingCharacters(in: .whitespacesAndNewlines)
        return words.isEmpty ? "" : "You said: " + words
    }

    /// The run ended early here.
    public var isStop: Bool {
        kind == "notice" && title == "warning" && (text == "Stopped." || text.hasPrefix("The run failed"))
    }

    /// What plugins drew under it belongs in the conversation: pictures and
    /// videos, what you can press, and anything while the call runs. Words
    /// alone stay with its step.
    var drawsForTheChat: Bool {
        views.contains { ViewPart.standsInChat($0.parts) } || (state == "running" && !views.isEmpty)
    }

    /// Whether a new part starts here: a message, or a run that went on by
    /// itself, after a stop or when something in the background reported.
    func startsPart(after before: Row) -> Bool {
        if isSent { return true }
        let reports = kind == "notice" && text.hasPrefix("Background command")
            || kind == "markdown" && text.hasPrefix("**") && text.contains("** reported: ")
        return reports ? before.isAnswer : before.isStop
    }
}
