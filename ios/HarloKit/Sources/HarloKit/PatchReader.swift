import Foundation

/// Reads unified patches a line at a time.
struct PatchReader {
    /// The file bare lines belong to, when no header names one.
    let path: String
    private(set) var files: [ChangedFile] = []
    /// Lines the hunk being read still has, before and after the change: a
    /// removed line can look like a header (`--- a`), so what's a header is
    /// told by the count.
    private var oldLeft = 0
    private var newLeft = 0
    private var oldLine = 0
    private var newLine = 0
    private var oldPath = ""
    /// A header was read: what follows is a patch, not bare lines.
    private var patched = false

    /// What Harlo ends a text with that it cut.
    static let cutMark = "… (the rest is in Harlo"

    init(path: String) {
        self.path = path
    }

    mutating func take(_ line: Substring) {
        if line.hasPrefix(Self.cutMark) {
            if !files.isEmpty { files[files.count - 1].cut = true }
        } else if oldLeft > 0 || newLeft > 0 {
            add(line)
        } else if line.hasPrefix("--- ") {
            oldPath = String(line.dropFirst(4))
            patched = true
        } else if patched, line.hasPrefix("+++ ") {
            start(String(line.dropFirst(4)))
        } else if patched, line.hasPrefix("@@ ") {
            hunk(line)
        } else if !patched {
            if files.isEmpty {
                files = [ChangedFile(path: path)]
                files[0].edits = [[]]
            }
            add(line)
        }
    }

    /// A file's patch starts: named as it is now, or as it was when it's gone.
    private mutating func start(_ newPath: String) {
        var (old, new) = (oldPath, newPath)
        if old.hasPrefix("a/"), new.hasPrefix("b/") {
            old.removeFirst(2)
            new.removeFirst(2)
        }
        var file = ChangedFile(path: new == "/dev/null" ? old : new)
        file.edits = [[]]
        files.append(file)
    }

    /// `@@ -3,8 +3,8 @@`: where the next lines are, and how many.
    private mutating func hunk(_ line: Substring) {
        guard !files.isEmpty else { return }
        let parts = line.split(separator: " ")
        guard parts.count >= 3 else { return }
        (oldLine, oldLeft) = Self.range(parts[1])
        (newLine, newLeft) = Self.range(parts[2])
        let at = files.count - 1
        if files[at].edits[0].isEmpty == false { files[at].edits[0].append(ChangedLine(.gap)) }
    }

    /// `-3,8` as its line and count (a count left out is 1).
    private static func range(_ part: Substring) -> (Int, Int) {
        let numbers = part.dropFirst().split(separator: ",").map { Int($0) ?? 0 }
        return (numbers.first ?? 0, numbers.count > 1 ? numbers[1] : 1)
    }

    private mutating func add(_ line: Substring) {
        let at = files.count - 1
        guard at >= 0 else { return }
        let text = String(line.dropFirst())
        switch line.first {
        case "+":
            files[at].added += 1
            files[at].edits[0].append(ChangedLine(.added, patched ? newLine : nil, text))
            newLine += 1
            newLeft -= 1
        case "-":
            files[at].removed += 1
            files[at].edits[0].append(ChangedLine(.removed, patched ? oldLine : nil, text))
            oldLine += 1
            oldLeft -= 1
        case "\\":
            // ("\ No newline at end of file": about the line before.)
            break
        default:
            files[at].edits[0].append(ChangedLine(.kept, patched ? newLine : nil, text))
            oldLine += 1
            newLine += 1
            oldLeft -= 1
            newLeft -= 1
        }
    }
}
