import XCTest
@testable import HarloKit

/// A turn's work gathered in one box: what it names, its steps, its files.
final class WorkTests: XCTestCase {
    private func tool(_ key: String, _ name: String, _ on: String, state: String = "done", result: String = "", diff: String = "",
                      took: Int64 = 0) -> Row {
        var row = Row(key: "m/tool/" + key, kind: "tool", title: name, subtitle: on, state: state, result: result, diff: diff, runMs: took)
        row.callId = key
        return row
    }

    private func patch(_ path: String) -> String {
        "--- \(path)\n+++ \(path)\n@@ -3,3 +3,4 @@\n kept\n-old\n+new\n+more\n kept\n"
    }

    func testEachTurnsWorkFollowsItsAnswers() {
        let rows = [
            Row(key: "u1", kind: "user"),
            Row(key: "t1", kind: "thinking", text: "Look first"),
            tool("a", "read", "src/a.rs"),
            Row(key: "m1", kind: "markdown"),
            tool("b", "shell", "cargo test"),
            Row(key: "m2", kind: "markdown"),
            Row(key: "u2", kind: "user"),
            tool("c", "shell", "./build.sh", state: "running"),
        ]
        let items = TranscriptItem.build(rows, doing: Doing(verb: "Running"))
        XCTAssertEqual(items.map(\.id), ["u1", "m1", "m2", "work/m/tool/b", "u2", "live"])
        guard case .work(let work) = items[3], case .live(_, let live) = items[5] else { return XCTFail("\(items)") }
        XCTAssertEqual(work.rows.map(\.key), ["t1", "m/tool/a", "m/tool/b"])
        XCTAssertEqual(live.rows.map(\.key), ["m/tool/c"])
        XCTAssertEqual(TranscriptItem.build([]), [])
    }

    func testDecisionsStopsAndSubagentsStayWhereTheyHappened() {
        var child = tool("s", "Subagent: explore", "Find the cause")
        child.child = "ses_2"
        let rows = [
            Row(key: "u", kind: "user"),
            tool("a", "shell", "git clean -fdx", state: "error", result: "Declined"),
            child,
            tool("b", "read", "a.rs"),
            Row(key: "stop", kind: "notice", text: "Stopped.", title: "warning"),
            // It goes on by itself: a part of its own.
            tool("c", "read", "b.rs"),
            Row(key: "m", kind: "markdown"),
        ]
        XCTAssertEqual(TranscriptItem.build(rows).map(\.id),
                       ["u", "m/tool/a", "m/tool/s", "work/m/tool/b", "stop", "m", "work/m/tool/c"])
    }

    func testWhatACallDrewFollowsItsAnswer() {
        var picture = tool("p", "execute", "Draw it")
        picture.views = CallView.all([["plugin": "studio", "view": [["type": "section", "children": [["type": "image", "src": "a.png"]]]]]])
        var words = tool("w", "execute", "Count")
        words.views = CallView.all([["plugin": "studio", "view": [["type": "text", "text": "3"]]]])
        let items = TranscriptItem.build([Row(key: "u", kind: "user"), picture, words, Row(key: "m", kind: "markdown")])
        XCTAssertEqual(items.map(\.id), ["u", "m", "made/m/tool/p", "work/m/tool/w"])
    }

    func testStepsAreSaidAsOnTheDesktop() {
        let work = Work(rows: [
            Row(key: "t", kind: "thinking", text: "## **Planning** the fix\n\nThe cookie expires first."),
            tool("1", "read", "src/cookie.ts"), tool("2", "read", "src/redirect.ts"),
            tool("3", "edit", "src/cookie.ts"), tool("4", "edit", "src/cookie.ts"),
            tool("5", "shell", "npm test"),
            tool("6", "shell", "npm run test:browser", state: "error", result: "Failed"),
            tool("7", "mcp__docs__find_page", "cookies"),
        ])
        XCTAssertEqual(work.steps.map { $0.verb + " | " + $0.object }, [
            "Thought | Planning the fix", "Read | cookie.ts and redirect.ts", "Edited | cookie.ts, twice",
            "Ran | npm test", "Failed | npm run test:browser", "Used | docs find page cookies",
        ])
        XCTAssertEqual(work.steps[0].thought, "The cookie expires first.")
        XCTAssertEqual(work.steps.map(\.isCode), [false, false, false, true, true, false])
        // One longer than its line opens to all of it.
        let long = WorkStep(Row(key: "l", kind: "thinking", text: "The list jumps because something rebuilds it whole"))
        XCTAssertEqual(long.thought, long.object)
        XCTAssertTrue(long.opens)
        let line = Work.line(work.steps, took: 72_400)
        XCTAssertEqual([line.words, line.failed], ["6 steps · 1 min 12 s", "1 failed"])
        XCTAssertEqual(Work.line([work.steps[0]], took: 400).words, "1 step")
    }

    func testFilesAreListedAsASentenceNamesThem() {
        XCTAssertEqual(StepWords.listed(["a/b.md", "a/b.md", "a/b.md"]), "b.md, 3 times")
        XCTAssertEqual(StepWords.listed(["a.rs", "b.rs", "b.rs", "c.rs"]), "a.rs, b.rs twice and c.rs")
        XCTAssertEqual(StepWords.listed(["x/mod.rs", "y/mod.rs"]), "x/mod.rs and y/mod.rs")
        XCTAssertEqual(StepWords.listed([]), "")
    }

    func testWorkThatChangedNothingIsSummedUp() {
        func said(_ rows: [Row]) -> [String] {
            let summary = Work(rows: rows).summary
            return [summary.symbol, summary.words]
        }
        XCTAssertEqual(said([tool("1", "grep", "x"), tool("2", "read", "a.rs"), tool("3", "read", "a.rs"), tool("4", "grep", "y")]),
                       ["magnifyingglass", "Searched the project, read 1 file"])
        XCTAssertEqual(said([tool("1", "shell", "a"), tool("2", "shell", "a"), tool("3", "webfetch", "u"), tool("4", "skill", "s"), tool("5", "todowrite", "")]),
                       ["terminal", "Ran 2 commands, read 1 page, loaded 1 skill and more"])
        XCTAssertEqual(said([Row(key: "t", kind: "thinking")]), ["lightbulb", "Thought it over"])
        XCTAssertEqual(said([tool("1", "shell", "a", state: "error")]), ["wrench.and.screwdriver", "Nothing went through"])
    }

    func testAFinishedRunsTimeCountsOnce() {
        var first = tool("1", "read", "a", took: 5_000), second = tool("2", "read", "b", took: 2_000)
        for group in [first.key] {
            (first.group, second.group) = (group, group)
        }
        first.summary = "Read 2 files"
        // (The first row holds the run's time, its own in it.)
        XCTAssertEqual(Work(rows: [first, second, tool("3", "shell", "x", took: 1_000)]).took, 6_000)
        first.groupOpen = true
        XCTAssertEqual(Work(rows: [first, second]).took, 7_000)
    }

    /// A long session's rows are gathered again as each piece of an answer
    /// arrives, so that has to stay quick.
    func testALongSessionIsGatheredQuickly() {
        let rows = (0..<300).map { n in
            n % 10 == 0 ? Row(key: "u\(n)", kind: "user") : tool("\(n)", "edit", "src/a\(n % 4).rs", diff: patch("src/a\(n % 4).rs"))
        }
        let start = ContinuousClock.now
        for _ in 0..<20 {
            for case .work(let work) in TranscriptItem.build(rows) { XCTAssertEqual(work.files.count, 4) }
        }
        XCTAssertLessThan((ContinuousClock.now - start) / 20, .milliseconds(16))
    }

    func testPatchesAreRead() {
        let edit = tool("1", "edit", "src/a.rs", diff: patch("src/a.rs"))
        XCTAssertEqual(edit.files.map(\.path), ["src/a.rs"])
        XCTAssertEqual(edit.files[0].edits, [[
            ChangedLine(.kept, 3, "kept"), ChangedLine(.removed, 4, "old"), ChangedLine(.added, 4, "new"),
            ChangedLine(.added, 5, "more"), ChangedLine(.kept, 6, "kept"),
        ]])
        // Two files in one call; a removed line that looks like a header;
        // a new file; a cut end.
        let both = tool("2", "apply_patch", "", diff: "--- src/a.rs\n+++ src/a.rs\n@@ -1,2 +1 @@\n--- a\n kept\n@@ -9 +8 @@\n-x\n+y\n"
            + "\n--- /dev/null\n+++ docs/new.md\n@@ -0,0 +1,2 @@\n+one\n… (the rest is in Harlo on your computer)")
        XCTAssertEqual(both.files.map { "\($0.path) +\($0.added) -\($0.removed) \($0.cut)" }, ["src/a.rs +1 -2 false", "docs/new.md +1 -0 true"])
        XCTAssertEqual(both.files[0].edits[0].map(\.kind), [.removed, .kept, .gap, .removed, .added])
        XCTAssertEqual(both.files[1].folder, "docs")
        // The same file again is one file.
        let files = Work(rows: [edit, both]).files
        XCTAssertEqual(files.map { "\($0.name) +\($0.added) -\($0.removed) \($0.edits.count)" }, ["a.rs +3 -3 2", "new.md +1 -0 1"])
        // Bare lines, without a header.
        XCTAssertEqual(tool("3", "edit", "b.rs", diff: "+a\n-b\n c").files.map { "\($0.path) +\($0.added) -\($0.removed)" }, ["b.rs +1 -1"])
        XCTAssertEqual([1, 4, 5].map(Work.named), [1, 4, 3])
    }

    func testWhatItDoesNowIsSaid() {
        func now(_ rows: Row...) -> String { Doing(turn: rows[...]).text }
        XCTAssertEqual(now(tool("1", "edit", "src/sidebar.rs", state: "running")), "Editing sidebar.rs")
        XCTAssertEqual(now(tool("1", "shell", "npm test", state: "running")), "Running npm test")
        XCTAssertEqual(now(Row(key: "t", kind: "thinking", text: "**Looking** around\nmore")), "Thinking Looking around")
        XCTAssertEqual(now(Row(key: "m", kind: "markdown")), "Writing")
        XCTAssertEqual(now(), "Working")
        XCTAssertEqual(Doing(UIRequest(["approval": true, "wants": "run a command"])).text, "Waiting for your approval to run a command")
        XCTAssertEqual(Doing(UIRequest(["method": "ask"])).text, "Waiting for your answer")
    }
}
