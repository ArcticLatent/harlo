import Foundation

/// What a turn did, in one place: its calls and thoughts, the files they
/// changed, and how long they took.
public struct Work: Equatable, Sendable, Identifiable {
    /// Kinds of step the summary tells apart before it says "and more".
    static let kinds = 3
    /// Files named before the rest are counted.
    static let namedFiles = 3

    /// The calls and thoughts, in order.
    public var rows: [Row]
    /// The turn goes on.
    public var running: Bool

    public init(rows: [Row], running: Bool = false) {
        self.rows = rows
        self.running = running
    }

    /// Named by its last step, which earlier rows coming in can't change.
    /// (Steps opened as they run fold once it's done.)
    public var id: String { running ? "work/running" : "work/" + (rows.last?.key ?? "") }

    /// What says whether a file's changes are open (`OpenSession.isOpen`).
    public func key(for file: ChangedFile) -> String { id + "/file/" + file.path }

    /// What says whether the files past the first few show.
    public var restKey: String { id + "/rest" }

    public var steps: [WorkStep] { WorkStep.all(rows) }

    /// The files it changed, each once, in order.
    public var files: [ChangedFile] { ChangedFile.merged(rows.flatMap(\.files)) }

    /// How many files a box names: one more is named rather than counted.
    public static func named(of files: Int) -> Int {
        files <= namedFiles + 1 ? files : namedFiles
    }

    /// "4 steps · 23 s", and how many failed ("" none).
    public static func line(_ steps: [WorkStep], took: Int64) -> (words: String, failed: String) {
        let spent = StepWords.spent(took)
        let failed = steps.count { $0.failed }
        return ((steps.count == 1 ? "1 step" : "\(steps.count) steps") + (spent.isEmpty ? "" : " · " + spent),
                failed == 0 ? "" : "\(failed) failed")
    }

    /// How long its calls took (ms; 0 unknown).
    public var took: Int64 {
        // A finished run's first row holds the whole run's time.
        let summed = Set(rows.filter { $0.key == $0.group && !$0.summary.isEmpty && !$0.groupOpen && $0.runMs > 0 }.map(\.key))
        return rows.reduce(0) { $0 + (summed.contains($1.group) && $1.key != $1.group ? 0 : $1.runMs) }
    }

    /// How long something took, in whole seconds ("8 s", "1 min 20 s"; ""
    /// under one).
    public static func spent(_ ms: Int64) -> String { StepWords.spent(ms) }

    /// What work that changed no file did, in a few words ("Ran 2 commands,
    /// read 1 file"), and an SF Symbol for what it did first.
    public var summary: (symbol: String, words: String) {
        // Each kind once, with how many; files read again count once.
        var kinds: [(kind: WorkKind, on: [String])] = []
        for row in rows where row.kind == "tool" && row.state == "done" {
            let kind = WorkKind(row.title)
            let at = kinds.firstIndex { $0.kind == kind } ?? kinds.endIndex
            if at == kinds.endIndex { kinds.append((kind, [])) }
            if kind.object != "file" || !kinds[at].on.contains(row.subtitle) { kinds[at].on.append(row.subtitle) }
        }
        guard let first = kinds.first else {
            return rows.allSatisfy { $0.kind == "thinking" } ? ("lightbulb", "Thought it over") : ("wrench.and.screwdriver", "Nothing went through")
        }
        let said = kinds.prefix(Self.kinds).map { $0.kind.said($0.on.count) }.joined(separator: ", ")
            + (kinds.count > Self.kinds ? " and more" : "")
        return (first.kind.symbol, said.prefix(1).uppercased() + said.dropFirst())
    }
}
