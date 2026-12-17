import Foundation

/// A file some work changed, and what each edit changed in it.
public struct ChangedFile: Equatable, Sendable, Identifiable {
    public var path: String
    public var added = 0
    public var removed = 0
    /// Each edit's lines, in the order they were made.
    public var edits: [[ChangedLine]] = []
    /// Too long to send whole: the rest is in Harlo on the computer.
    public var cut = false

    public var id: String { path }
    public var name: String { Self.name(path) }

    /// The folder it's in ("" the project's own).
    public var folder: String {
        path.split(separator: "/").dropLast().joined(separator: "/")
    }

    public init(path: String) {
        self.path = path
    }

    /// The last part of a path.
    public static func name(_ path: String) -> String {
        path.split { $0 == "/" || $0 == "\\" }.last.map(String.init) ?? path
    }

    /// The files in a tool row's diff: unified patches one after another, or
    /// bare `+`, `-` and ` ` lines of `path`.
    static func read(_ diff: String, path: String) -> [ChangedFile] {
        guard !diff.isEmpty else { return [] }
        var reader = PatchReader(path: path)
        for line in diff.split(separator: "\n", omittingEmptySubsequences: false) { reader.take(line) }
        return reader.files
    }

    /// Each file once, with every edit made to it.
    static func merged(_ files: [ChangedFile]) -> [ChangedFile] {
        var out: [ChangedFile] = []
        for file in files {
            guard let at = out.firstIndex(where: { $0.path == file.path }) else {
                out.append(file)
                continue
            }
            out[at].added += file.added
            out[at].removed += file.removed
            out[at].edits += file.edits
            out[at].cut = out[at].cut || file.cut
        }
        return out
    }
}
