import Foundation

/// Conversations the tour pictures: each shows a few of the ways a turn's
/// work is drawn.
public enum SampleChat: String, CaseIterable, Sendable {
    /// Turns that changed one file, changed nothing and go on now.
    case turns
    /// A turn that changed several files, one of them open.
    case files
    /// The same turn with its steps open.
    case steps
    /// A declined call, a subagent, a failure and a stop.
    case decisions
    /// Pictures: yours, one looked at and ones made.
    case pictures

    /// The pictures it shows, for whoever draws the samples.
    public static let shown = ["harbour.png", "mobile-landing.png"]
    /// The one a sample plugin made.
    public static let made = "harbour-at-dusk.png"

    var busy: Bool { self == .turns }

    var opened: Set<String> {
        switch self {
        case .files: ["work/o/tool/7/file/src/auth/cookie.ts"]
        case .steps: ["work/o/tool/7", "o/thought/1", "o/tool/5"]
        case .turns, .decisions, .pictures: []
        }
    }

    func rows(_ now: Int64) -> [Row] {
        switch self {
        case .turns: Self.turnRows(now)
        case .files, .steps: Self.openedRows
        case .decisions: Self.decisionRows
        case .pictures: Self.pictureRows
        }
    }

    private static func tool(_ key: String, _ name: String, _ on: String, state: String = "done", result: String = "", diff: String = "",
                             took: Int64 = 0, time: Int64 = 0, error: String = "", images: [String] = []) -> Row {
        var row = Row(key: key, kind: "tool", title: name, subtitle: on, state: state, time: time, result: result, diff: diff, runMs: took,
                      command: name == "shell" ? on : "", images: images)
        row.error = error
        return row
    }

    private static func turnRows(_ now: Int64) -> [Row] {
        [
            Row(key: "u1", kind: "user", text: "The handoff note is out of date. Can you bring it up to the current state?"),
            Row(key: "a/thought/0", kind: "thinking", text: "**Comparing the note with the code**\n\nTwo sections describe work that has landed since."),
            tool("a/tool/1", "read", "HANDOFF.md", took: 900),
            tool("a/tool/2", "grep", "browser", took: 400),
            tool("a/tool/3", "edit", "docs/HANDOFF.md", result: "+6 −2",
                 diff: "--- docs/HANDOFF.md\n+++ docs/HANDOFF.md\n@@ -12,5 +12,9 @@\n ## Browser\n-Not started.\n-Needs a design.\n+The browser runs beside the chat.\n+\n+- Tabs keep their place\n+- Downloads land in the project\n+- Sign-ins stay on this computer\n+\n ## Next", took: 1_100),
            tool("a/tool/4", "shell", "git diff --stat", took: 38_600),
            Row(key: "a/text/0", kind: "markdown", html: "<p>The note now says what's built and what's left. The <strong>browser</strong> section was the one that had fallen behind: it listed the work as not started.</p>", state: "done"),
            Row(key: "u2", kind: "user", text: "And where is the relay's limit set?"),
            tool("b/tool/1", "grep", "max_phones", took: 800),
            tool("b/tool/2", "read", "crates/harlo-relay/src/limits.rs", took: 5_200),
            Row(key: "b/text/0", kind: "markdown", html: "<p>In <code>crates/harlo-relay/src/limits.rs</code>: eight phones for each computer.</p>", state: "done"),
            Row(key: "u3", kind: "user", text: "Raise it to twelve and run the tests."),
            Row(key: "c/text/0", kind: "markdown", html: "<p>I'll change the limit, then run the relay's tests.</p>", state: "done"),
            tool("c/tool/1", "edit", "crates/harlo-relay/src/limits.rs", result: "+1 −1", took: 900),
            tool("c/tool/2", "shell", "cargo test -p harlo-relay", state: "running", time: now - 72_000),
        ]
    }

    private static let openedRows = [
        Row(key: "u1", kind: "user", text: "People get signed out when they open a link from an email. Find out why and fix it."),
        tool("o/tool/0", "read", "src/auth/cookie.ts", took: 400),
        tool("o/tool/1", "read", "src/auth/redirect.ts", took: 400),
        Row(key: "o/thought/1", kind: "thinking", text: "**Looking at how the cookie is set**\n\nThe cookie is strict, so a page opened from another site doesn't send it. Lax sends it when someone follows a link, and still keeps it from forms on other sites."),
        tool("o/tool/2", "edit", "src/auth/cookie.ts", result: "+4 −1",
             diff: "--- src/auth/cookie.ts\n+++ src/auth/cookie.ts\n@@ -8,5 +8,8 @@\n export const session = {\n   httpOnly: true,\n-  sameSite: \"strict\",\n+  // A link from an email is another site's.\n+  sameSite: \"lax\",\n+  secure: true,\n+  path: \"/\",\n   maxAge: days(30),\n };", took: 500),
        tool("o/tool/3", "edit", "src/auth/redirect.ts", result: "+21 −7",
             diff: "--- src/auth/redirect.ts\n+++ src/auth/redirect.ts\n@@ -1,1 +1,21 @@\n" + String(repeating: "-a\n", count: 7) + String(repeating: "+b\n", count: 21), took: 500),
        tool("o/tool/4", "write", "tests/sign-in-from-email.spec.ts", result: "+58 −0",
             diff: "--- /dev/null\n+++ tests/sign-in-from-email.spec.ts\n@@ -0,0 +1,58 @@\n" + String(repeating: "+c\n", count: 58), took: 600),
        tool("o/tool/5", "shell", "npm run test:browser", state: "error", result: "Failed", took: 12_300, error: "Error: no browser is installed. Run `npx playwright install` first."),
        tool("o/tool/6", "shell", "npx playwright install chromium && npm run test:browser", took: 61_000),
        tool("o/tool/7", "edit", "CHANGELOG.md", result: "+3 −0", diff: "--- CHANGELOG.md\n+++ CHANGELOG.md\n@@ -1,1 +1,4 @@\n # Changes\n+\n+- Links from emails keep you\n+  signed in.\n", took: 300),
        Row(key: "o/text/0", kind: "markdown", html: "<p>The session cookie was <code>strict</code>, so a browser didn't send it with a page opened from another site, such as a mail app. It's <code>lax</code> now, and a new test opens the app from an email's link.</p>", state: "done"),
    ]

    private static let decisionRows: [Row] = {
        var child = tool("d/tool/2", "Subagent: explore", "Find every place that reads the cache")
        child.child = "ses_2"
        return [
            Row(key: "u1", kind: "user", text: "Clean the build folders."),
            tool("d/tool/1", "shell", "git clean -fdx", state: "error", result: "Declined", error: "The person declined this call and said: Keep the fixtures"),
            child,
            tool("d/tool/3", "shell", "cargo clean -p harlo-core", took: 2_400),
            tool("d/tool/4", "shell", "cargo clean -p harlo-relay", state: "error", result: "Failed", took: 700, error: "error: package ID specification `harlo-relay` did not match any packages"),
            Row(key: "d/text/0", kind: "markdown", html: "<p>The core crate's build is gone. The relay isn't a package of this workspace, so there was nothing to clean.</p>", state: "done"),
            Row(key: "n1", kind: "notice", text: "Switched to GPT-6.2 Sol", title: "info"),
            Row(key: "u2", kind: "user", text: "Thanks"),
            tool("e/tool/1", "read", "README.md", took: 300),
            Row(key: "n2", kind: "notice", text: "Stopped.", title: "warning"),
        ]
    }()

    private static let pictureRows: [Row] = {
        var made = tool("p/tool/2", "execute", "Paint the harbour at dusk", took: 21_000)
        made.views = CallView.all([["plugin": "studio", "view": [["type": "image", "src": .string(Self.made), "alt": "The harbour at dusk"]]]])
        return [
            Row(key: "u1", kind: "user", text: "Make this one at dusk, for the landing page", images: ["harbour.png"]),
            tool("p/tool/1", "read", "shots/mobile-landing.png", took: 600, images: ["mobile-landing.png"]),
            made,
            Row(key: "p/text/0", kind: "markdown", html: "<p>Here's the harbour at dusk, with room at the top for the page's title.</p>", state: "done"),
        ]
    }()
}

extension HarloModel {
    /// Opens a sample conversation.
    public func openSample(_ chat: SampleChat, now: Date = Date.now) {
        let s = Self.sampleSession(now: now)
        s.rows = chat.rows(Int64(now.timeIntervalSince1970 * 1000))
        s.opened = chat.opened
        s.status = chat.busy ? "busy" : ""
        s.git = true
        s.todos = []
        s.followUp = []
        session = s
    }

    /// Gives the samples a picture to show, as your computer would.
    public func addSamplePicture(_ picture: Picture, named path: String) {
        features.insert("pictures")
        for size in ["thumb|", "screen|"] {
            pictures[size + path] = picture
            pictures[size + "view|studio|" + path] = picture
        }
    }
}
