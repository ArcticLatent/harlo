import Foundation
import XCTest

@testable import HarloKit

final class HarloKitTests: XCTestCase {
    func testBase64ReadsBothAlphabets() throws {
        let bytes = Data([0xfb, 0xff, 0x01])
        XCTAssertEqual(Base64.encode(bytes), "+/8B")
        XCTAssertEqual(Base64.encodeURL(bytes), "-_8B")
        XCTAssertEqual(try Base64.decode("-_8B"), bytes)
        XCTAssertEqual(try Base64.decode("+/8B"), bytes)
        XCTAssertEqual(try Base64.decode("AQ"), Data([1]))
        XCTAssertThrowsError(try Base64.decode("!!"))
    }

    func testJSONKeepsIntegers() throws {
        let v: JSON = ["c": "x", "s": 3, "f": .double(1.5), "ok": true, "none": nil]
        let text = String(decoding: try v.data(), as: UTF8.self)
        XCTAssertEqual(text, #"{"c":"x","f":1.5,"none":null,"ok":true,"s":3}"#)
        XCTAssertEqual(try JSON.parse(text), v)
        XCTAssertEqual(try JSON.parse("{\"s\": 2.0}")["s"].int, 2)
        XCTAssertEqual(v["missing"].text, "")
    }

    func testBoxBothWaysAndTampering() throws {
        let phone = KeyPair.generate(), harlo = KeyPair.generate()
        XCTAssertEqual(try KeyPair(secret: phone.secret).publicKey, phone.publicKey)
        let ours = try Box(theirPublic: harlo.publicKey, ours: phone)
        let theirs = try Box(theirPublic: phone.publicKey, ours: harlo)
        let frame = ours.seal(Data("hello".utf8))
        XCTAssertEqual(try theirs.open(frame), Data("hello".utf8))
        XCTAssertEqual(try Base64.decode(frame).count, 24 + 16 + 5)
        // A flipped bit, or a stranger's key: doesn't open.
        var raw = [UInt8](try Base64.decode(frame))
        raw[30] ^= 1
        XCTAssertThrowsError(try theirs.open(Base64.encode(Data(raw))))
        let stranger = try Box(theirPublic: harlo.publicKey, ours: KeyPair.generate())
        XCTAssertThrowsError(try theirs.open(stranger.seal(Data("x".utf8))))
        XCTAssertThrowsError(try theirs.open(Base64.encode(Data(count: 30))))
        XCTAssertThrowsError(try KeyPair(secret: Data(count: 31)))
    }

    func testChannelRefusesReplaysAndOtherConnections() throws {
        let phone = KeyPair.generate(), harlo = KeyPair.generate()
        var mine = Channel(box: try Box(theirPublic: harlo.publicKey, ours: phone), id: "conn1")
        var theirs = Channel(box: try Box(theirPublic: phone.publicKey, ours: harlo), id: "conn1")
        let f1 = try mine.seal(["op": "sessions"])
        XCTAssertEqual(try theirs.open(f1), ["op": "sessions"])
        XCTAssertThrowsError(try theirs.open(f1))
        let f2 = try mine.seal(["op": "ping"])
        XCTAssertEqual(try theirs.open(f2)["op"], "ping")
        var other = Channel(box: try Box(theirPublic: harlo.publicKey, ours: phone), id: "conn2")
        XCTAssertThrowsError(try theirs.open(try other.seal([:])))
    }

    func testOffersFromLinks() throws {
        let key = Base64.encode(KeyPair.generate().publicKey)
        let offer = { (extra: JSON) -> String in
            var v: JSON = ["v": 1, "k": .string(key), "c": "code1", "n": "desk"]
            for (k, x) in extra.object ?? [:] { v[k] = x }
            return Base64.encodeURL(try! v.data())
        }
        let direct = try PairingOffer(scanned: "http://192.168.1.5:7676/#p=\(offer([:]))")
        XCTAssertEqual(direct.endpoint?.absoluteString, "ws://192.168.1.5:7676/ws")
        XCTAssertEqual([direct.code, direct.name, direct.key], ["code1", "desk", key])
        let funnel = try PairingOffer(scanned: " https://desk.tail1234.ts.net:8443/#p=\(offer([:])) ")
        XCTAssertEqual(funnel.endpoint?.absoluteString, "wss://desk.tail1234.ts.net:8443/ws")
        let relay = try PairingOffer(scanned: "https://relay.example.com/#p=\(offer(["r": "wss://relay.example.com/", "i": "abc"]))")
        XCTAssertEqual(relay.endpoint?.absoluteString, "wss://relay.example.com/ws?id=abc")
        XCTAssertEqual(try PairingOffer(scanned: offer([:])).key, key)
        XCTAssertNil(try PairingOffer(scanned: offer([:])).endpoint)
        XCTAssertThrowsError(try PairingOffer(scanned: "https://example.com/"))
        XCTAssertThrowsError(try PairingOffer(scanned: "https://example.com/#p=nonsense"))
        XCTAssertThrowsError(try PairingOffer(scanned: offer(["v": 2])))
        XCTAssertEqual(fingerprint(key).count, 19)
    }

    /// Among equally good ways in (two home addresses here; see
    /// testWaysInBestFirst for the ranks).
    func testPairedHarloTriesTheLastGoodEndpointFirst() {
        let a = URL(string: "ws://192.168.1.5:7676/ws")!, b = URL(string: "ws://10.0.0.2:7676/ws")!
        var h = PairedHarlo(key: "k", name: "desk", endpoints: [a])
        h.add(b)
        h.add(a)
        XCTAssertEqual(h.tryOrder, [a, b])
        h.lastEndpoint = b
        XCTAssertEqual(h.tryOrder, [b, a])
    }

    func testRowChangesApply() {
        let row = { (k: String) in Row(key: k, kind: "markdown") }
        var rows = [row("a"), row("b"), row("c")]
        rows.apply([.update(at: 1, row: row("B")), .remove(at: 0, count: 1), .insert(at: 2, rows: [row("d")])])
        XCTAssertEqual(rows.map(\.key), ["B", "c", "d"])
        // Out of range: ignored or clamped, never a crash.
        rows.apply([.update(at: 9, row: row("x")), .remove(at: 2, count: 5), .insert(at: 99, rows: [row("e")])])
        XCTAssertEqual(rows.map(\.key), ["B", "c", "e"])
    }

    func testEventsAndRequests() throws {
        let ev = Event(try JSON.parse(#"""
            {"ev":"request","key":"live1","request":{"id":"ui_1","method":"ask","approval":false,"options":[],
             "questions":[{"id":"db","question":"Which database?","options":[{"label":"SQLite"},"Postgres"],"multi":true}]}}
            """#))
        guard case .request(let key, let req)? = ev else { return XCTFail("not a request: \(String(describing: ev))") }
        XCTAssertEqual(key, "live1")
        XCTAssertEqual(req.questions.first?.options, ["SQLite", "Postgres"])
        XCTAssertEqual(req.questions.first?.multi, true)
        let answer = UIRequest.askAnswer(req.questions, picked: [["SQLite"]], typed: ["  "])
        XCTAssertEqual(answer, ["answers": [["id": "db", "selectedOptions": ["SQLite"]]]])
        let rows = Event(try JSON.parse(#"{"ev":"rows","key":"k","changes":[{"op":"insert","at":0,"rows":[{"key":"r1","kind":"tool","group":"r1","summary":"Ran 2 commands","groupOpen":true}]},{"op":"bogus"}]}"#))
        guard case .rows(_, let changes)? = rows, case .insert(_, let inserted)? = changes.first else { return XCTFail("not rows") }
        XCTAssertEqual(changes.count, 1)
        XCTAssertEqual([inserted[0].summary, inserted[0].group], ["Ran 2 commands", "r1"])
        XCTAssertTrue(inserted[0].groupOpen)
        XCTAssertEqual(Event(["ev": "revoked"]), .revoked)
        XCTAssertNil(Event(["ev": "later"]))
        let s = SessionSummary.list(try JSON.parse(#"[{"key":"a","title":"T","where":"~/p","modified":5,"status":"busy"}]"#))
        XCTAssertEqual([s[0].location, s[0].status], ["~/p", "busy"])
        XCTAssertEqual(s[0].modified, 5)
    }
}

final class HelloTests: XCTestCase {
    let harlo = KeyPair.generate(), phone = KeyPair.generate()

    func hello(code: String? = nil, sealsCode: Bool = true) throws -> Hello {
        try Hello(identity: phone, harloKey: harlo.publicKey, code: code, sealsCode: sealsCode, deviceName: "My phone")
    }

    func testThePairingCodeGoesSealed() throws {
        let sealed = try hello(code: "one-time")
        XCTAssertNil(sealed.message["code"].string)
        XCTAssertFalse(String(decoding: try sealed.message.data(), as: UTF8.self).contains("My phone"))
        let opened = try Box(theirPublic: phone.publicKey, ours: harlo).open(sealed.message["sealed"].text)
        XCTAssertEqual(try JSON.parse(opened), ["code": "one-time", "name": "My phone"])
        // A harlo from before that takes it as it is.
        let plain = try hello(code: "one-time", sealsCode: false)
        XCTAssertEqual(plain.message["code"].string, "one-time")
        XCTAssertTrue(plain.message["sealed"].isNull)
        // Paired: nothing to seal.
        XCTAssertTrue(try hello().message["sealed"].isNull)
    }

    func testOffersSayWhetherTheCodeGoesSealed() throws {
        func offer(_ more: JSON) throws -> PairingOffer {
            var v: JSON = ["v": 1, "k": .string(Base64.encode(harlo.publicKey)), "c": "code", "n": "pc"]
            for (key, value) in more.object ?? [:] { v[key] = value }
            return try PairingOffer(encoded: Base64.encodeURL(try v.data()))
        }
        XCTAssertTrue(try offer(["s": 1]).sealsCode)
        XCTAssertFalse(try offer([:]).sealsCode)
    }

    /// Only harlo can make the app forget its pairing.
    func testARefusalNeedsHarlosProof() throws {
        let said = try hello()
        let nonce = said.message["nonce"]
        func denied(by key: KeyPair, _ nonce: JSON) throws -> JSON {
            let proof = try Box(theirPublic: phone.publicKey, ours: key).seal(try (["denied": nonce] as JSON).data())
            return ["type": "denied", "reason": "Removed.", "proof": .string(proof)]
        }
        XCTAssertEqual(said.refusal(try denied(by: harlo, nonce)), .removed("Removed."))
        XCTAssertEqual(said.refusal(["type": "denied", "reason": "Removed."]), .denied("Removed."))
        XCTAssertEqual(said.refusal(try denied(by: KeyPair.generate(), nonce)), .denied("Removed."))
        XCTAssertEqual(said.refusal(try denied(by: harlo, try hello().message["nonce"])), .denied("Removed."), "one from before")
    }

    func testOnlyHarlosOwnRefusalEndsTheRace() async {
        let (a, b, c) = (URL(string: "ws://a/ws")!, URL(string: "ws://b/ws")!, URL(string: "ws://c/ws")!)
        func outcome(_ errors: [URL: HarloError]) async -> HarloError? {
            do {
                _ = try await Race.first([a, b, c], headStart: 0) { url in throw errors[url]! }
                return nil
            } catch { return error as? HarloError }
        }
        let gone = HarloError.closed("Nothing there.")
        // The last to fail still counts: a stranger's refusal didn't end it.
        let refused = await outcome([a: gone, b: .denied("Go away."), c: gone])
        XCTAssertEqual(refused, .denied("Go away."))
        let removed = await outcome([a: .denied("Go away."), b: .removed("Removed."), c: .removed("Removed.")])
        XCTAssertEqual(removed, .removed("Removed."))
        let nothing = await outcome([a: gone, b: .closed("b"), c: .closed("c")])
        XCTAssertEqual(nothing, gone)
    }
}

@MainActor
final class LeavingTests: XCTestCase {
    /// A message sent just before the app goes to the background still goes.
    func testLeavingWaitsForWhatsOnItsWay() async throws {
        let store = MemoryStore()
        store.save("host", try JSONEncoder().encode(PairedHarlo(key: Base64.encode(KeyPair.generate().publicKey), name: "pc", endpoints: [])))
        let m = HarloModel(store: store, deviceName: "iPhone")
        var asked: [Bool] = []
        m.keepAwake = { asked.append($0) }
        m.state = .connected
        m.active = true

        // Nothing on its way: it hangs up at once.
        m.suspend()
        XCTAssertEqual(m.state, .waiting(""))
        XCTAssertEqual(asked, [])

        m.state = .connected
        await m.sending {
            m.suspend()
            XCTAssertEqual(m.state, .connected, "still sending")
            XCTAssertEqual(asked, [true])
        }
        XCTAssertEqual(m.state, .waiting(""))
        XCTAssertEqual(asked, [true, false])

        // Back before it was done: it stays connected.
        m.state = .connected
        m.active = true
        await m.sending {
            m.suspend()
            m.resume()
        }
        XCTAssertNotEqual(m.state, .waiting(""))
        XCTAssertEqual(asked, [true, false, true, false])
        m.suspend()

        // iOS gives it no longer.
        m.state = .connected
        await m.sending {
            m.suspend()
            m.leave()
            XCTAssertEqual(m.state, .waiting(""))
        }
        XCTAssertEqual(asked, [true, false, true, false, true, false])
    }
}

final class RichTextTests: XCTestCase {
    func testParagraphsAndInlineStyles() {
        let b = RichText.parse("<p>Hello <strong>world</strong> &amp; <code>x &lt; y</code>, <em>see</em> <a href=\"https://x.dev\">this</a>\nand <a href=\"javascript:alert(1)\">that</a>.</p>")
        guard case .paragraph(let spans)? = b.first, b.count == 1 else { return XCTFail("\(b)") }
        XCTAssertEqual(RichText.plain(spans), "Hello world & x < y, see this and that.")
        XCTAssertEqual(spans.first { $0.bold }?.text, "world")
        XCTAssertEqual(spans.first { $0.code }?.text, "x < y")
        XCTAssertEqual(spans.first { $0.italic }?.text, "see")
        XCTAssertEqual(spans.first { $0.link != nil }?.link, "https://x.dev")
        XCTAssertEqual(spans.filter { $0.link != nil }.count, 1, "javascript: links are plain text")
    }

    func testListsQuotesHeadingsRules() {
        let b = RichText.parse("<ol start=\"3\">\n<li>three</li>\n<li>four\n<ul>\n<li>nested <strong>x</strong></li>\n</ul>\n</li>\n</ol>")
        guard case .list(true, 3, let items)? = b.first else { return XCTFail("\(b)") }
        XCTAssertEqual(items.count, 2)
        XCTAssertEqual(items[1].count, 2)
        guard case .list(false, _, let inner) = items[1][1], case .paragraph(let s)? = inner.first?.first else { return XCTFail("\(items[1])") }
        XCTAssertEqual(RichText.plain(s), "nested x")
        // Loose list items (paragraphs inside).
        let loose = RichText.parse("<ul>\n<li>\n<p>one</p>\n</li>\n<li>\n<p>two</p>\n</li>\n</ul>")
        guard case .list(false, 1, let li)? = loose.first else { return XCTFail("\(loose)") }
        XCTAssertEqual(li.map { $0.count }, [1, 1])
        XCTAssertEqual(RichText.parse("<h2>Title <code>x</code></h2>"), [.heading(level: 2, [Span("Title "), Span("x", code: true)])])
        guard case .quote(let q)? = RichText.parse("<blockquote>\n<p>quoted</p>\n</blockquote>").first else { return XCTFail() }
        XCTAssertEqual(q, [.paragraph([Span("quoted")])])
        XCTAssertEqual(RichText.parse("<hr />"), [.rule])
        XCTAssertEqual(RichText.parse("plain <b>text</b>"), [.paragraph([Span("plain "), Span("text", bold: true)])])
        // A reply's prose comes as one row: its blocks one after another.
        let reply = RichText.parse("<p>Done:</p>\n<ul>\n<li>one</li>\n</ul>\n<h2>Next</h2>\n<p>More.</p>")
        XCTAssertEqual(reply.count, 4, "\(reply)")
        XCTAssertEqual(reply.last, .paragraph([Span("More.")]))
    }

    func testCodeKeepsLinesAndTokens() {
        let b = RichText.parse("<pre style=\"margin:0;\"><span class=\"s2\">fn</span> main() {\n    <span class=\"s3\">&quot;hi&quot;</span>\n}</pre>")
        guard case .code(let spans)? = b.first else { return XCTFail("\(b)") }
        XCTAssertEqual(RichText.plain(spans), "fn main() {\n    \"hi\"\n}")
        XCTAssertEqual(spans.first?.token, 2)
        XCTAssertEqual(spans.first { $0.token == 3 }?.text, "\"hi\"")
        XCTAssertTrue(spans.allSatisfy { $0.code })
        // Markdown's own code block (pre > code).
        guard case .code(let md)? = RichText.parse("<pre><code>a  b\n</code></pre>").first else { return XCTFail() }
        XCTAssertEqual(RichText.plain(md), "a  b")
    }

    /// A long code block comes whole in its first row (the server joins its
    /// pieces): all of its lines parse, the last one included.
    func testALongCodeBlockParsesWhole() {
        let lines = (1...320).map { "<span class=\"s2\">echo</span> line \($0)" }
        let b = RichText.parse("<pre style=\"margin:0;\">" + lines.joined(separator: "\n") + "</pre>")
        guard case .code(let spans)? = b.first else { return XCTFail("\(b)") }
        let text = RichText.plain(spans).split(separator: "\n")
        XCTAssertEqual(text.count, 320)
        XCTAssertEqual(text.last, "echo line 320")
    }

    func testACodeBlocksBlankLinesAreKept() {
        // harlo's own block: its lines exactly, blank ones at the end too.
        let code = (1...452).map { [150, 300, 301, 450, 451, 452].contains($0) ? "" : "v\($0) = '&lt;\($0)&gt;'" }.joined(separator: "\n")
        guard case .code(let spans)? = RichText.parse("<pre style=\"margin:0;\">" + code + "</pre>").first else { return XCTFail() }
        let text = RichText.plain(spans)
        XCTAssertEqual(text.components(separatedBy: "\n").count, 452)
        XCTAssertTrue(text.hasSuffix("v449 = '<449>'\n\n\n"))
        // A Markdown renderer's, in a list or a quote: its own last newline isn't a line.
        guard case .code(let nested)? = RichText.parse("<pre><code class=\"language-sh\">ls\n</code></pre>").first else { return XCTFail() }
        XCTAssertEqual(RichText.plain(nested), "ls")
    }

    func testTables() {
        let html = "<table border=\"1\" cellspacing=\"0\" cellpadding=\"6\" style=\"border-collapse: collapse;\"><thead><tr><th>A</th><th>B</th></tr></thead><tbody>\n<tr><td>1</td><td><code>2</code></td></tr>\n</tbody></table>"
        guard case .table(let head, let rows)? = RichText.parse(html).first else { return XCTFail() }
        XCTAssertEqual(head.map(RichText.plain), ["A", "B"])
        XCTAssertEqual(rows.map { $0.map(RichText.plain) }, [["1", "2"]])
    }

    func testBrokenHTMLDoesNotLoseText() {
        XCTAssertEqual(RichText.plain(paragraph(RichText.parse("<p>a < b and <unknown>c</p>"))), "a < b and c")
        XCTAssertEqual(RichText.plain(paragraph(RichText.parse("<p>open <strong>bold"))), "open bold")
        XCTAssertEqual(RichText.plain(paragraph(RichText.parse("<p>&#x1F600; &#65; &bogus; &</p>"))), "😀 A &bogus; &")
    }

    private func paragraph(_ b: [RichBlock]) -> [Span] {
        if case .paragraph(let s)? = b.first { return s }
        return []
    }
}

final class ModelPartsTests: XCTestCase {
    func testApprovalAnswers() {
        let options = UIRequest(["id": "1", "method": "select", "approval": true, "options": ["Approve", "Deny"]])
        XCTAssertEqual(options.approval(true), ["value": "Approve"])
        XCTAssertEqual(options.approval(false), ["value": "Deny"])
        let plain = UIRequest(["id": "2", "method": "confirm"])
        XCTAssertEqual(plain.approval(true), ["confirmed": true])
        XCTAssertEqual(UIRequest.role(of: "Allow tool"), .allow)
        XCTAssertEqual(UIRequest.role(of: "Reject"), .deny)
        XCTAssertEqual(UIRequest.role(of: "Notes"), .plain)
        XCTAssertEqual(UIRequest.role(of: "No, keep it"), .deny)
    }

    /// iOS fails the first LAN connection as "offline" while it asks for
    /// Local Network access; pairing retries those, not refusals.
    func testOfflineIsTold() {
        XCTAssertTrue(HarloClient.isOffline(URLError(.notConnectedToInternet)))
        XCTAssertTrue(HarloClient.isOffline(URLError(.dataNotAllowed)))
        XCTAssertFalse(HarloClient.isOffline(URLError(.cannotConnectToHost)))
        XCTAssertFalse(HarloClient.isOffline(URLError(.cancelled)))
        XCTAssertFalse(HarloClient.isOffline(HarloError.denied("no")))
    }

    func testColoursAsHarloSendsThem() {
        XCTAssertEqual(RGBA(hex: "#ff0000"), RGBA(1, 0, 0))
        // Qt's #AARRGGBB.
        let c = RGBA(hex: "#80ffffff")!
        XCTAssertEqual(c.a, 128.0 / 255, accuracy: 0.001)
        XCTAssertEqual(c.over(RGBA(0, 0, 0)).r, 128.0 / 255, accuracy: 0.001)
        XCTAssertNil(RGBA(hex: "red"))
        let colors: JSON = ["surface": ["background": "#ff101010", "foreground": "#ffeeeeee"], "primary": ["base": "#ffc6a0f6"],
                            "syntax": ["base": ["keyword": "#ffc6a0f6"]]]
        let p = Palette(colors, light: false)
        XCTAssertNotNil(p)
        XCTAssertEqual(p?.token(2), RGBA(hex: "#ffc6a0f6"))
        // Working: the info colour (the theme's accent when it has none), as the desktop's.
        XCTAssertEqual(p?.status("busy"), p?.info)
        XCTAssertEqual(p?.status("busy"), p?.primary)
        XCTAssertNil(Palette(["surface": ["background": "#ff101010"]], light: true))
    }

    func testWrappedCodeBreaksBetweenItsParts() {
        XCTAssertEqual(RichText.breakable("rows.extend(project_rows(project, input));"),
                       "rows.\u{200B}extend(\u{200B}project_rows(\u{200B}project,\u{200B} input));")
        XCTAssertEqual(RichText.breakable("crate::projects"), "crate::\u{200B}projects")
        XCTAssertEqual(RichText.breakable("a: b"), "a: b", "a single colon has its space")
        XCTAssertEqual(RichText.plain(RichText.breakable([Span("f(x)", token: 5)])).replacingOccurrences(of: "\u{200B}", with: ""), "f(x)")
    }

    func testSlashCommandsMatchWhatsTyped() {
        let all = [SlashCommand(name: "plan"), SlashCommand(name: "compact"), SlashCommand(name: "explain-plan")]
        XCTAssertEqual(SlashCommand.matching(all, typed: "/pl").map(\.name), ["plan", "explain-plan"])
        XCTAssertEqual(SlashCommand.matching(all, typed: "/").count, 3)
        XCTAssertTrue(SlashCommand.matching(all, typed: "/plan now").isEmpty)
        XCTAssertTrue(SlashCommand.matching(all, typed: "plan").isEmpty)
    }

    func testChangesInAFolderOfRepositories() {
        let c = Changes(["branch": "", "repos": [["name": "alpha", "branch": "main", "changes": 2, "ahead": 1], ["name": "group/beta", "branch": "dev", "changes": 1], ["name": "gamma", "branch": "main", "changes": 0]],
                         "files": [["path": "alpha/README.md", "status": "M"], ["path": "alpha/notes.md", "status": "?", "untracked": true], ["path": "group/beta/x.rs", "status": "M"]]])
        XCTAssertEqual(c.repos.map(\.name), ["alpha", "group/beta", "gamma"])
        XCTAssertEqual(c.files(in: c.repos[0]).map(\.name), ["README.md", "notes.md"])
        XCTAssertEqual(c.files(in: c.repos[1]).map(\.path), ["group/beta/x.rs"])
        XCTAssertTrue(c.files(in: c.repos[2]).isEmpty)
        XCTAssertTrue(Changes(["branch": "main", "files": []]).repos.isEmpty, "one repository: no list")
    }

    func testActionLog() {
        let log = ActionLog(["commands": 1, "failed": 1, "changed": ["a.rs"], "read": [], "actions": [
            ["ts": 1000, "kind": "edit", "tool": "edit", "target": "a.rs", "result": "+1 −0"],
            ["ts": nil, "kind": "command", "tool": "bash", "target": "make", "result": "exit 2", "error": true],
            ["kind": "edit", "tool": "patch", "target": "x.rs, y.rs", "pending": true]]])
        XCTAssertEqual(log.entries.map(\.kind), ["edit", "command", "edit"])
        XCTAssertEqual(log.total, 3, "no total: the entries are all of them")
        XCTAssertEqual(ActionLog(["total": 28412, "actions": [["kind": "read", "tool": "read", "target": "a.rs"]]]).total, 28412)
        XCTAssertEqual(log.entries[0].time, 1000)
        XCTAssertNil(log.entries[1].time)
        XCTAssertTrue(log.entries[1].failed && log.entries[2].running)
        XCTAssertEqual(log.entries.map(\.isFile), [true, false, false], "a patch of several files doesn't open one")
        XCTAssertEqual([log.commands, log.failed], [1, 1])
        XCTAssertEqual(log.changed, ["a.rs"])
    }

    func testNewSessionChoices() {
        let c = NewSessionChoices(["projects": [["id": 3, "name": "harlo", "where": "~/harlo", "agent": "other", "approvals": ["claude": "write", "harlo": ""]]],
                                   "agents": [["id": "claude", "label": "Claude"], ["id": "harlo", "label": "Harlo"]], "defaultAgent": "harlo",
                                   "approvals": ["claude": "always-ask", "harlo": ""],
                                   "models": [["harness": "claude", "model": "a/x"], ["harness": "harlo", "model": "b/y"], ["harness": "claude", "model": "a/x"]]])
        // other isn't offered: the first agent that is.
        XCTAssertEqual(c.agent(for: c.projects.first), "claude")
        XCTAssertEqual(c.agent(for: nil), "harlo")
        XCTAssertEqual(c.models(for: "claude"), ["a/x"])
        XCTAssertEqual(c.approval(for: "claude", in: nil), "always-ask")
        XCTAssertEqual(c.approval(for: "claude", in: c.projects.first), "write")
        XCTAssertEqual(c.approval(for: "harlo", in: nil), "")
        XCTAssertTrue(c.templates.isEmpty)
        // Another machine's project: its agents only.
        let m = NewSessionChoices(["projects": [["id": 1, "name": "web", "agent": "claude"], ["id": 2, "name": "pipeline", "host": "nas", "agent": "claude", "agents": ["harlo", "other"]],
                                                ["id": 3, "name": "tools", "host": "box"]],
                                   "agents": [["id": "claude", "label": "Claude"], ["id": "harlo", "label": "Harlo"], ["id": "other", "label": "Other"]], "defaultAgent": "claude"])
        XCTAssertEqual(m.agents(for: m.projects[1]).map(\.id), ["harlo", "other"])
        XCTAssertEqual(m.agent(for: m.projects[1]), "harlo", "claude isn't on nas: its first agent")
        XCTAssertEqual(m.agents(for: m.projects[2]).count, 3, "not checked yet: all")
        XCTAssertEqual(m.machines.map(\.host), ["", "box", "nas"], "this computer first")
        let t = NewSessionChoices(["templates": [["id": "t1", "name": "Review", "harness": "claude", "model": "a/x", "approval": "write", "text": "Review it"],
                                                 ["id": "", "name": "no id"], ["id": "t3", "name": ""]]]).templates
        XCTAssertEqual(t.map(\.name), ["Review"], "only complete templates")
        XCTAssertEqual([t[0].agent, t[0].model, t[0].approval, t[0].text], ["claude", "a/x", "write", "Review it"])
    }

    func testTheDefaultThemeAndTheSample() {
        XCTAssertEqual(Theme.standard.family, "harlo")
        // Harlo Dark and Harlo Light, as the desktop has them.
        XCTAssertEqual(Theme.standard.dark.primary, RGBA(hex: "#ccc0fc"))
        XCTAssertEqual(Theme.standard.dark.background, RGBA(hex: "#191b20"))
        XCTAssertEqual(Theme.standard.light.primary, RGBA(hex: "#65479c"))
        XCTAssertEqual(Theme.standard.light.background, RGBA(hex: "#fbfafd"))
        XCTAssertTrue(Theme.standard.light.isLight)
    }

    func testWorkspaceRolesNearTheDesktops() {
        // The roles the phone works out come within a shade of the ones
        // Harlo Dark and Light name (their palettes in themes/native).
        func near(_ a: RGBA, _ hex: String, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
            let b = RGBA(hex: hex)!
            let d = max(abs(a.r - b.r), abs(a.g - b.g), abs(a.b - b.b))
            XCTAssertLessThan(d, 0.04, "\(what): \(a.hex) against \(hex)", file: file, line: line)
        }
        let (d, l) = (Theme.standard.dark, Theme.standard.light)
        near(d.strong, "#f0f0f2", "dark text")
        near(l.strong, "#292633", "light text")
        near(d.panel, "#1d2025", "dark panel")
        near(l.panel, "#f6f5f9", "light panel")
        near(d.active, "#342f46", "dark active")
        near(l.active, "#e9e2f6", "light active")
        near(l.message, "#f0edf6", "light message")
        near(l.warningSoft, "#f8eedb", "light amber fill")
        near(l.soft(l.success), "#e6f2e9", "light green fill")
        near(l.soft(l.error), "#fae9ee", "light red fill")
    }

    func testStatusColoursReadAsText() throws {
        for dark in [false, true] {
            let p = Theme.standard.palette(dark: dark)
            for c in [p.warning, p.error, p.success] {
                XCTAssertGreaterThanOrEqual(c.contrast(with: p.background), 4.5, "\(c.hex) on \(p.background.hex)")
            }
        }
        // (Already legible: left as it is.)
        let black = RGBA(0, 0, 0), white = RGBA(1, 1, 1)
        XCTAssertEqual(black.legible(on: white, toward: black).hex, "#000000")
    }

    @MainActor
    func testSample() {
        let m = HarloModel.sample()
        XCTAssertEqual(m.state, .connected)
        XCTAssertEqual(m.sessions.count, 7)
        m.openSample(asking: true)
        XCTAssertEqual(m.session?.requests.count, 1)
        XCTAssertTrue(m.session?.items.contains { if case .work = $0 { return true }; return false } ?? false)
        XCTAssertFalse(RichText.parse(m.session?.rows.first { $0.kind == "code" }?.html ?? "").isEmpty)
    }

    @MainActor func testWhatNeedsYou() {
        let m = HarloModel.sample()
        let later: JSON = ["id": "q2", "method": "ask", "questions": [["id": "a", "question": "Which?", "options": ["x", "y"]]], "asked": 9_000_000_000_000]
        var list = m.sessions
        list[0] = SessionSummary(["key": "live:1", "title": "One", "harness": "other", "requests": [later]])
        m.sessions = list
        XCTAssertEqual(m.waiting.map(\.request.id), ["r1", "q2"], "oldest first")
        XCTAssertEqual(m.waiting.first?.session.key, "live:2")
        XCTAssertEqual(m.waiting.first?.request.approval(true), ["value": "Approve"])
        // Answered from the list: hidden until harlo drops it, then forgotten.
        m.answered.insert("r1")
        XCTAssertEqual(m.waiting.map(\.request.id), ["q2"])
        list[1].requests = []
        m.sessions = list
        XCTAssertTrue(m.answered.isEmpty)
    }

    func testHarlosAddresses() throws {
        // A pairing code with the other addresses.
        let raw: JSON = ["v": 1, "k": .string(Base64.encode(Data(repeating: 1, count: 32))), "c": "x",
                         "e": ["ws://100.64.0.2:7676/ws", "ws://192.168.1.5:7676/ws"]]
        let offer = try PairingOffer(encoded: Base64.encodeURL(try raw.data()), page: URL(string: "http://192.168.1.5:7676"))
        XCTAssertEqual(offer.endpoints.map(\.absoluteString), ["ws://192.168.1.5:7676/ws", "ws://100.64.0.2:7676/ws"])
        // harlo's list wins for its own addresses; a relay added by hand stays.
        var h = PairedHarlo(key: "k", name: "", endpoints: [URL(string: "ws://192.168.1.5:7676/ws")!, URL(string: "ws://10.0.0.9:7676/ws")!,
                                                            URL(string: "wss://relay.example/ws?id=a")!])
        h.lastEndpoint = h.endpoints[0]
        h.learn([URL(string: "ws://100.64.0.2:7676/ws")!, URL(string: "ws://192.168.1.5:7676/ws")!])
        XCTAssertEqual(h.endpoints.map(\.absoluteString), ["ws://192.168.1.5:7676/ws", "wss://relay.example/ws?id=a", "ws://100.64.0.2:7676/ws"])
        h.learn([])
        XCTAssertEqual(h.endpoints.count, 3)
    }

    func testWaysInBestFirst() {
        let u = { (s: String) in URL(string: s)! }
        XCTAssertEqual(Endpoints.rank(u("ws://192.168.1.5:7676/ws")), 0)
        XCTAssertEqual(Endpoints.rank(u("ws://10.0.0.2:7676/ws")), 0)
        XCTAssertEqual(Endpoints.rank(u("ws://100.101.2.3:7676/ws")), 1)
        XCTAssertEqual(Endpoints.rank(u("wss://desk.tail1.ts.net:8443/ws")), 2)
        XCTAssertEqual(Endpoints.rank(u("wss://relay.example/ws?id=x")), 3)
        var h = PairedHarlo(key: "k", name: "", endpoints: [u("wss://relay.example/ws?id=x"), u("ws://100.101.2.3:7676/ws"), u("ws://192.168.1.5:7676/ws")])
        h.lastEndpoint = h.endpoints[0]
        XCTAssertEqual(h.tryOrder.map { $0.host ?? "" }, ["192.168.1.5", "100.101.2.3", "relay.example"])
    }

    func testPathsInRepliesOpen() {
        func p(_ t: String) -> String? { FileLinks.path(t).map { $0.line > 0 ? "\($0.path):\($0.line)" : $0.path } }
        XCTAssertEqual(p("src/app.rs:42"), "src/app.rs:42")
        XCTAssertEqual(p("crates/x/src/lib.rs:10:5"), "crates/x/src/lib.rs:10")
        XCTAssertEqual(p("Cargo.toml"), "Cargo.toml")
        XCTAssertEqual(p("./web/index.ts#L7"), "./web/index.ts:7")
        XCTAssertEqual(p("ios/Harlo/Makefile"), "ios/Harlo/Makefile")
        for not in ["self.rows", "v1.2.3", "rebuild()", "https://a.b/c.rs", "a b.rs", "--release", "crates/", "1.5", "foo:bar.rs", "@x/y.ts", "x = 1"] {
            XCTAssertNil(p(not), not)
        }
        let url = FileLinks.url("src/a b.rs", line: 3)!
        XCTAssertEqual(FileLinks.target(url)?.path, "src/a b.rs")
        XCTAssertEqual(FileLinks.target(url)?.line, 3)
        XCTAssertNil(FileLinks.target(URL(string: "https://example.com")!))
        // In a reply: a code span that's a path, and a word with a folder.
        let blocks = FileLinks.link(RichText.parse("<p>See <code>Cargo.toml</code> and crates/a/src/b.rs:9. Not <code>self.x</code> or a/b.</p><pre><code>src/c.rs</code></pre>"))
        guard case .paragraph(let spans) = blocks.first else { return XCTFail("a paragraph") }
        XCTAssertEqual(spans.compactMap { $0.link.flatMap { URL(string: $0) }.flatMap(FileLinks.target)?.path }, ["Cargo.toml", "crates/a/src/b.rs"])
        XCTAssertEqual(RichText.plain(spans), "See Cargo.toml and crates/a/src/b.rs:9. Not self.x or a/b.")
        guard case .code(let code) = blocks.last else { return XCTFail("code") }
        XCTAssertTrue(code.allSatisfy { $0.link == nil }, "code blocks stay as they are")
    }

    func testLongestLineOfAFile() {
        var f = FileText(["path": "a.py", "lines": ["<span class=\"s1\">import</span> sys", "x = a &lt; b &amp;&amp; c", "\tpass", ""]])
        XCTAssertEqual(f.longestLine, 1)
        f.lines = ["<b>abcdefghij</b>", "\t\t\tx"]
        XCTAssertEqual(f.longestLine, 1, "tags don't count, tabs count four")
        f.lines = []
        XCTAssertNil(f.longestLine)
    }

    @MainActor func testPicturesInRepliesAndTheirNames() {
        // A picture on its own line is a picture block; inside a sentence
        // it stays its words.
        let blocks = RichText.parse("<p>Here:</p>\n<p><em data-img=\"docs/a &quot;b&quot;.png\">The sidebar</em></p>\n<p>See <em data-img=\"x.png\">x</em> too.</p><ul><li><em data-img=\"c.png\">c</em></li></ul>")
        XCTAssertEqual(blocks[1], .picture(src: "docs/a \"b\".png", alt: "The sidebar"))
        guard case .paragraph(let spans) = blocks[2] else { return XCTFail("\(blocks[2])") }
        XCTAssertEqual(RichText.plain(spans), "See x too.")
        XCTAssertEqual(RichText.pictures(blocks), ["docs/a \"b\".png", "c.png"])
        XCTAssertEqual(RichText.plainText(Array(blocks.prefix(2))), "Here:\n\nThe sidebar")
        XCTAssertEqual(RichText.parse("<p><em>just words</em></p>"), [.paragraph([Span("just words", italic: true)])])

        // Names: a file's own; one harlo made up says where it came from.
        XCTAssertTrue(PictureNames.isMadeUp("930bbd53bde91971bc307bea8ed0503c.jpg"))
        XCTAssertFalse(PictureNames.isMadeUp("sidebar.png"))
        XCTAssertEqual(PictureNames.spoken("sidebar-dark_mode.png"), "sidebar dark mode")
        XCTAssertEqual(PictureNames.spoken("art/sun.png"), "sun")
        XCTAssertEqual(PictureNames.spoken("You sent · Fix it. Then this.png"), "You sent · Fix it. Then this.png")
        let cache = "/home/you/.cache/harlo/pictures/"
        let s = OpenSession(key: "live:1")
        s.rows = [Row(key: "u", kind: "user", images: [cache + "930bbd53bde91971bc307bea8ed0503c.jpg"]),
                  Row(key: "t", kind: "tool", title: "screenshot", images: [cache + "aaaaaaaaaaaaaaaa1111.png", cache + "bbbbbbbbbbbbbbbb2222.png"]),
                  Row(key: "r", kind: "tool", title: "read", subtitle: "/home/you/p/out/shot.png", images: [cache + "cccccccccccccccc3333.png"]),
                  Row(key: "m", kind: "markdown", images: ["/home/you/p/docs/sidebar.png"])]
        XCTAssertEqual(s.pictureName(cache + "930bbd53bde91971bc307bea8ed0503c.jpg"), "You sent")
        XCTAssertEqual(s.pictureName(cache + "bbbbbbbbbbbbbbbb2222.png"), "From Screenshot 2")
        XCTAssertEqual(s.pictureName(cache + "cccccccccccccccc3333.png"), "From Read shot.png")
        XCTAssertEqual(s.pictureName("/home/you/p/docs/sidebar.png"), "sidebar.png", "the session's folder not known")
        // In the session's folder: its path there.
        s.folder = "~/p"
        XCTAssertEqual(s.pictureName("/home/you/p/docs/sidebar.png"), "docs/sidebar.png")
        XCTAssertEqual(PictureNames.inFolder("/root/p/a.png", "~/p"), "a.png")
        XCTAssertEqual(PictureNames.inFolder("/srv/p/a.png", "/srv/p/"), "a.png")
        XCTAssertNil(PictureNames.inFolder("/home/you/q/a.png", "~/p"))
        XCTAssertNil(PictureNames.inFolder("/home/you/pq/a.png", "~/p"))
        // Shown in its reply's place, it's named by the reply's words.
        s.rows += [Row(key: "harlo-m4:0:0", kind: "markdown", html: "<p>Now:</p><p><em data-img=\"docs/now.png\">The sidebar now</em></p>"),
                   Row(key: "harlo-m4:0:pics", kind: "images", images: ["/home/you/p/docs/now.png"])]
        XCTAssertEqual(s.pictureName("/home/you/p/docs/now.png"), "The sidebar now")
        // A reply's picture without words: "In a reply".
        s.rows += [Row(key: "harlo-m5:0:0", kind: "markdown", html: "<p>Done.</p>"),
                   Row(key: "harlo-m5:0:pics", kind: "images", images: [cache + "dddddddddddddddd4444.png"])]
        XCTAssertEqual(s.pictureName(cache + "dddddddddddddddd4444.png"), "In a reply")
        // Two messages' photos: told apart by their first words; two in one
        // message by their number.
        s.rows += [Row(key: "u2", kind: "user", text: "\nAnd this one, from the other window please?", images: [cache + "eeeeeeeeeeeeeeee5555.png"])]
        XCTAssertEqual(s.pictureName(cache + "930bbd53bde91971bc307bea8ed0503c.jpg"), "You sent")
        XCTAssertEqual(s.pictureName(cache + "eeeeeeeeeeeeeeee5555.png"), "You sent · And this one, from the…")
        s.rows[0].text = "Make me a sun"
        XCTAssertEqual(s.pictureName(cache + "930bbd53bde91971bc307bea8ed0503c.jpg"), "You sent · Make me a sun")
        XCTAssertEqual(s.pictureName(cache + "aaaaaaaaaaaaaaaa1111.png"), "From Screenshot 1")
        XCTAssertEqual(PictureNames.firstWords("Make me a sun picture please, a big yellow one"), "Make me a sun picture…")
    }

    func testDiffLinesColouredAsCode() {
        let d = FileDiff(["path": "a.rs", "hunks": [["header": "@@ -1 +1 @@", "lines": [
            ["k": "+", "n": 1, "t": "let x = 1;", "h": "<span class=\"s1\">let</span> x = 1;"],
            ["k": "-", "o": 1, "t": "old"]]]]])
        let lines = d.hunks[0].lines
        XCTAssertEqual(lines[0].spans.first, Span("let", code: true, token: 1))
        XCTAssertEqual(RichText.plain(lines[0].spans), "let x = 1;")
        XCTAssertEqual(lines[1].spans, [Span("old", code: true)], "from an older harlo, its plain text")
    }

    func testPictureLinksOpenTheViewer() {
        XCTAssertEqual(FileLinks.path("shot.png")?.path, "shot.png")
        XCTAssertTrue(PictureNames.isPicture("docs/a.PNG"))
        XCTAssertFalse(PictureNames.isPicture(".png"))
        XCTAssertFalse(PictureNames.isPicture("src/a.rs"))
        let shown = ["/home/you/.cache/harlo/pictures/1.jpg", "/home/you/p/docs/sidebar.png"]
        XCTAssertEqual(PictureNames.match("docs/sidebar.png", in: shown), shown[1])
        XCTAssertEqual(PictureNames.match("./docs/sidebar.png", in: shown), shown[1])
        XCTAssertEqual(PictureNames.match(shown[0], in: shown), shown[0])
        XCTAssertNil(PictureNames.match("bar.png", in: shown), "a whole name only")
        XCTAssertEqual(PictureNames.name(shown[1]), "sidebar.png")
    }

    func testLongCodeFolds() {
        let spans = [Span("a\nb\n", code: true, token: 2), Span("c\nd", code: true)]
        XCTAssertEqual(RichText.lineCount(spans), 4)
        XCTAssertEqual(RichText.plain(RichText.firstLines(spans, 2)), "a\nb")
        XCTAssertEqual(RichText.plain(RichText.firstLines(spans, 3)), "a\nb\nc")
        XCTAssertEqual(RichText.plain(RichText.firstLines(spans, 9)), "a\nb\nc\nd")
        XCTAssertEqual(RichText.firstLines(spans, 1).first?.token, 2)
    }

    func testNewSessionModelsUsedFirstThenAll() {
        let c = NewSessionChoices(["models": [["harness": "other", "model": "openai/gpt-5"]],
                                   "agentModels": ["other": [["id": "anthropic/claude-sonnet-4-5", "name": "Claude Sonnet 4.5"], ["id": "openai/gpt-5", "name": "GPT-5"]]]])
        XCTAssertEqual(c.modelChoices(for: "other").map(\.id), ["openai/gpt-5", "anthropic/claude-sonnet-4-5"])
        XCTAssertEqual(c.modelChoices(for: "other").first?.name, "GPT-5")
        XCTAssertTrue(c.modelChoices(for: "harlo").isEmpty)
    }

    func testMentions() {
        XCTAssertEqual(Mention.query(in: "look at @src/ma"), "src/ma")
        XCTAssertEqual(Mention.query(in: "@"), "")
        XCTAssertNil(Mention.query(in: "mail me@example.com"))
        XCTAssertNil(Mention.query(in: "@src/a.rs and"))
        XCTAssertEqual(Mention.insert("src/main.rs", into: "look at @src/ma"), "look at @src/main.rs ")
    }

    func testToolsNamedAsTheDesktopNamesThem() {
        // Harlo's and Claude Code's own.
        XCTAssertEqual(ToolName.words("bash", running: false), "Ran command")
        XCTAssertEqual(ToolName.words("Bash", running: true), "Running command")
        XCTAssertEqual(ToolName.words("run_code", running: false), "Ran a program")
        XCTAssertEqual(ToolName.words("ast_grep", running: false), "Searched the code's structure")
        XCTAssertEqual(ToolName.words("debug", running: true), "Debugging")
        XCTAssertEqual(ToolName.symbol("memory"), "note.text")
        // Words under a question or a task, a path or a command under the rest.
        XCTAssertTrue(ToolName.saysWords("ask"))
        XCTAssertTrue(ToolName.saysWords("AskUserQuestion"))
        XCTAssertTrue(ToolName.saysWords("task"))
        XCTAssertEqual(ToolName.line("mcp__harlo__request_approval", "title=Merge the branch  message=Ready to merge.").text, "Merge the branch")
        XCTAssertTrue(ToolName.line("harlo_request_approval", "title=Merge the branch").words)
        XCTAssertFalse(ToolName.line("list_sessions", "limit=5").words)
        XCTAssertEqual(ToolName.line("bash", "ls -la").text, "ls -la")
        XCTAssertFalse(ToolName.saysWords("bash"))
        XCTAssertFalse(ToolName.saysWords("read"))
        XCTAssertEqual(ToolName.words("hashline_edit", running: false), "Edited file")
        XCTAssertEqual(ToolName.words("AskUserQuestion", running: false), "Asked you")
        XCTAssertEqual(ToolName.words("web_search", running: false), "Searched the web")
        // harlo's, under either agent's name for them.
        XCTAssertEqual(ToolName.words("mcp__harlo__read_session", running: false), "Harlo: read a session")
        XCTAssertEqual(ToolName.words("harlo_list_sessions", running: false), "Harlo: list sessions")
        XCTAssertEqual(ToolName.symbol("harlo_read_session"), "person.2")
        // An MCP server's.
        XCTAssertEqual(ToolName.words("mcp__context-mode__ctx_execute", running: false), "context-mode ctx execute")
        XCTAssertEqual(ToolName.symbol("mcp__context-mode__ctx_execute"), "puzzlepiece.extension")
        XCTAssertNil(ToolName.mcp("mcp__x"))
        // One it doesn't know.
        XCTAssertEqual(ToolName.words("web_thing", running: false), "Web thing")
        XCTAssertTrue(ToolName.isCommand("bash"))
        XCTAssertFalse(ToolName.isCommand("read"))
    }

    @MainActor
    func testASubagentsCardOpensItsSessionAndGoingBackReturns() {
        let card = Row(["key": "s", "kind": "tool", "title": "Subagent: explore", "subtitle": "Find the file", "child": "ses_child"])
        XCTAssertEqual(card.child, "ses_child")
        XCTAssertEqual(Row(["key": "t", "kind": "tool", "title": "bash"]).child, "", "an older harlo doesn't say")

        let m = HarloModel(store: MemoryStore(), deviceName: "iPhone")
        m.startDemo()
        // Nothing is open: there is nowhere to open it from.
        m.openChild(card.child, title: card.subtitle)
        XCTAssertNil(m.session)
        m.open(SessionSummary(["key": "live:2", "title": "Parent"]))
        XCTAssertFalse(m.opensFromAnother)
        m.openChild(card.child, title: card.subtitle)
        XCTAssertEqual(m.session?.key, "ses_child")
        XCTAssertEqual(m.session?.title, "Find the file")
        XCTAssertTrue(m.opensFromAnother)
        // Back leads to the session it was opened from, then to the list.
        m.back()
        XCTAssertEqual(m.session?.key, "live:2")
        XCTAssertFalse(m.opensFromAnother)
        m.back()
        XCTAssertNil(m.session)
        // Closing goes to the list at once, and forgets the way back.
        m.open(SessionSummary(["key": "live:2", "title": "Parent"]))
        m.openChild(card.child, title: card.subtitle)
        m.close()
        XCTAssertNil(m.session)
        XCTAssertFalse(m.opensFromAnother)
        // Opened from the list, a session goes back to the list.
        m.open(SessionSummary(["key": "live:2", "title": "Parent"]))
        m.openChild(card.child, title: card.subtitle)
        m.open(SessionSummary(["key": "live:3", "title": "Another"]))
        XCTAssertFalse(m.opensFromAnother)
        m.back()
        XCTAssertNil(m.session)
    }

    func testRowsSayWhatACallIsForAndShowACommandsEnd() {
        let lines = (1...3000).map { "line \($0)" }.joined(separator: "\n")
        let r = Row(["key": "t", "kind": "tool", "title": "bash", "text": .string(lines), "label": "Run the tests", "command": "cargo test", "model": "codex/gpt-6.1-sol"])
        XCTAssertEqual([r.label, r.command, r.model], ["Run the tests", "cargo test", "codex/gpt-6.1-sol"])
        let shown = r.shownOutput()
        XCTAssertTrue(shown.hasPrefix("…\nline "))
        XCTAssertTrue(shown.hasSuffix("line 3000"))
        XCTAssertLessThanOrEqual(shown.count, 6002)
        let read = Row(key: "r", kind: "tool", text: lines, title: "read")
        XCTAssertTrue(read.shownOutput().hasPrefix("line 1\n"))
        XCTAssertTrue(read.shownOutput().hasSuffix("\n…"))
        XCTAssertEqual(Row(key: "s", kind: "tool", text: "ok", title: "bash").shownOutput(), "ok")
    }

    func testToolOutputAsCodeAsHarloSendsIt() throws {
        let r = Row(["key": "g", "kind": "tool", "title": "bash", "command": "grep -n fn src",
                     "commandHtml": "grep -n <span class=\"s2\">fn</span> src",
                     "code": ["path": "", "total": 3, "more": false, "earlier": false, "lines": [
                         ["n": "", "c": false, "h": "", "f": "src/main.rs"],
                         ["n": "3", "c": false, "h": "<span class=\"s2\">fn</span> main() {", "f": ""],
                         ["n": "4", "c": true, "h": "    let x = 1;", "f": ""]]]])
        let code = try XCTUnwrap(r.code)
        XCTAssertEqual(code.lines.map(\.file), ["src/main.rs", "", ""])
        XCTAssertEqual(code.lines[1].number, "3")
        XCTAssertEqual(code.lines[1].spans.first, Span("fn", code: true, token: 2))
        XCTAssertTrue(code.hasContext)
        XCTAssertEqual(code.total, 3)
        XCTAssertEqual(RichText.plain(r.commandSpans), "grep -n fn src")
        XCTAssertNil(Row(["key": "l", "kind": "tool", "title": "bash", "text": "ok", "code": nil]).code, "a log isn't code")
    }

    func testFilesAndBranchesAsHarloSendsThem() {
        let f = FileText(["path": "a.rs", "total": 9000, "cut": true, "lines": ["<span class=\"s2\">fn</span> main() {}"]])
        XCTAssertEqual(f.spans(0).first, Span("fn", code: true, token: 2))
        XCTAssertEqual(RichText.plain(f.spans(0)), "fn main() {}")
        XCTAssertTrue(f.cut)
        let b = Branches(["current": "main", "changed": 2, "local": [["name": "main", "ahead": 1, "date": 5]], "remote": [["name": "origin/x"]]])
        XCTAssertEqual(b.local.first?.ahead, 1)
        XCTAssertEqual(b.remote.map(\.name), ["origin/x"])
        XCTAssertEqual(b.changed, 2)
    }

    func testSessionsByDay() {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "UTC")!
        let now = Date(timeIntervalSince1970: 1_760_000_000)  // 2025-10-09 08:53 UTC
        let t = Int64(now.timeIntervalSince1970)
        func s(_ key: String, _ ago: Int64, status: String = "", pinned: Bool = false) -> SessionSummary {
            SessionSummary(["key": .string(key), "modified": .int(t - ago), "status": .string(status), "pinned": .bool(pinned)])
        }
        let groups = SessionSummary.byDay([s("old", 86400 * 40), s("y", 86400), s("now", 60), s("pin", 86400 * 3, pinned: true), s("week", 86400 * 3),
                                           s("busy", 86400 * 9, status: "busy"), s("month", 86400 * 20)], now: now, calendar: cal)
        XCTAssertEqual(groups.map(\.name), ["Pinned", "Today", "Yesterday", "Previous 7 days", "Previous 30 days", "Older"])
        XCTAssertEqual(groups[1].sessions.map(\.key), ["now", "busy"])
    }

    @MainActor func testMarkedUnreadUntilOpened() {
        let m = HarloModel.sample()
        let s = m.sessions[3]
        XCTAssertFalse(m.isUnread(s))
        XCTAssertTrue(m.isUnread(m.sessions[2]), "harlo's unread")
        m.markUnread(s, true)
        XCTAssertTrue(m.isUnread(s))
        m.open(s)
        XCTAssertFalse(m.isUnread(s))
    }

    func testLiveActivityWordsAreSealed() throws {
        let harlo = KeyPair.generate(), phone = KeyPair.generate()
        let box = try Box(theirPublic: phone.publicKey, ours: harlo)
        let sealed = box.seal(Data(#"{"now":"Running cargo test","title":"Fix it"}"#.utf8))
        let store = MemoryStore()
        store.save("identity", phone.secret)
        store.save("host", try JSONEncoder().encode(PairedHarlo(key: Base64.encode(harlo.publicKey), name: "pc", endpoints: [])))
        XCTAssertEqual(LiveDetail.open(sealed, store: store), LiveDetail(["now": "Running cargo test", "title": "Fix it"]))
        XCTAssertNil(LiveDetail.open("", store: store))
        XCTAssertNil(LiveDetail.open(sealed, store: MemoryStore()))
    }
}

@MainActor
final class DemoTests: XCTestCase {
    func testTheDemoWorksWithoutAHarlo() async throws {
        let m = HarloModel(store: MemoryStore(), deviceName: "iPhone")
        m.startDemo()
        XCTAssertTrue(m.demo)
        XCTAssertEqual(m.state, .connected)
        XCTAssertEqual(m.host?.name, HarloModel.demoName)
        XCTAssertEqual(m.waiting.count, 2, "two approvals waiting")
        // Never connects, never saves a pairing.
        m.resume()
        XCTAssertNil(m.loop)
        XCTAssertNil(m.store.load("host"))

        // Opening one: what it asked still waits; answering it.
        let asking = try XCTUnwrap(m.sessions.first { $0.status == "input" })
        m.open(asking)
        let s = try XCTUnwrap(m.session)
        XCTAssertEqual(s.requests.count, 1)
        await m.answer(s.requests[0], s.requests[0].approval(true))
        XCTAssertTrue(s.requests.isEmpty)
        XCTAssertEqual(s.rows.last?.text, "Approved: the agent goes on.")
        XCTAssertEqual(m.waiting.count, 1)

        // A message: it shows; a reply follows.
        let before = s.rows.count
        let sent = await m.send("Add a test")
        XCTAssertTrue(sent)
        XCTAssertEqual(s.rows.count, before + 1)
        XCTAssertEqual(s.status, "busy")
        try await Task.sleep(nanoseconds: 1_500_000_000)
        XCTAssertEqual(s.rows.count, before + 2)
        XCTAssertEqual(s.status, "")

        // A new session: on the list, open.
        let started = await m.startSession(project: nil, agent: "claude", model: "", text: "Write the README")
        XCTAssertTrue(started)
        XCTAssertEqual(m.sessions.first?.title, "Write the README")
        XCTAssertEqual(m.session?.rows.first?.text, "Write the README")

        // From the list: a waiting one answered without opening it.
        let other = try XCTUnwrap(m.waiting.first)
        await m.answer(other.request, other.request.approval(false), in: other.session.key)
        XCTAssertTrue(m.waiting.isEmpty)

        // Leaving it: back to pairing.
        m.forget()
        XCTAssertFalse(m.demo)
        XCTAssertNil(m.host)
        XCTAssertEqual(m.state, .unpaired)
        XCTAssertTrue(m.sessions.isEmpty)
    }
}

@MainActor
final class WidgetTests: XCTestCase {
    func testTheWidgetShowsWhatNeedsYouFirst() {
        let m = HarloModel.sample()
        let snap = WidgetSnapshot.of(host: "box", sessions: m.sessions, unread: { m.isUnread($0) })
        XCTAssertEqual(snap.items.first?.status, "input", "waiting first")
        XCTAssertEqual(snap.items.map(\.status).prefix(3), ["input", "busy", "unread"])
        XCTAssertEqual(snap.working, 1)
        XCTAssertEqual(snap.waiting, 1)
        XCTAssertEqual(snap.total, 6)
    }

    func testANotificationMovesItsSessionToTheFront() {
        var snap = WidgetSnapshot.sample()
        let done = PushContent(["k": "done", "s": "s5", "t": "Tidy the README", "b": ""])
        snap.apply(done)
        XCTAssertEqual(snap.items.first?.key, "s5")
        XCTAssertEqual(snap.items.first?.status, "unread")
        snap.apply(PushContent(["k": "ask", "s": "new", "t": "Deploy", "b": ""]))
        XCTAssertEqual(snap.items.first?.key, "new")
        XCTAssertEqual(snap.waiting, 2)
        XCTAssertEqual(snap.total, 7)
    }

    func testTheAppKeepsItAndNotForTheDemo() {
        let store = MemoryStore()
        let m = HarloModel(store: store, deviceName: "iPhone")
        var reloads = 0
        m.widgetChanged = { reloads += 1 }
        m.host = PairedHarlo(key: "k", name: "box", endpoints: [])
        // (One time for both: samples a second apart differ.)
        let now = Date()
        m.sessions = HarloModel.sample(now: now).sessions
        XCTAssertEqual(WidgetSnapshot.load(store)?.host, "box")
        XCTAssertEqual(reloads, 1)
        m.sessions = HarloModel.sample(now: now).sessions
        XCTAssertEqual(reloads, 1, "the same: not written again")
        m.forget()
        XCTAssertEqual(WidgetSnapshot.load(store)?.items.count, 0, "unpaired: empty")
        let demo = HarloModel(store: MemoryStore(), deviceName: "iPhone")
        demo.startDemo()
        XCTAssertNil(WidgetSnapshot.load(demo.store))
    }
}

@MainActor
final class LimitsWidgetTests: XCTestCase {
    func testItShowsEachAccountOnce() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let ms = Int64(now.timeIntervalSince1970 * 1000)
        let claude = LimitAccount(provider: "Claude", plan: "max", account: "a@x", windows: [
            LimitWindow(label: "Session (5 h)", usedFraction: 0.92, resetsAt: ms + 3_600_000),
            LimitWindow(label: "Weekly · Opus", usedFraction: 1, resetsAt: ms + 86_400_000, status: "exhausted"),
        ])
        let limits = PlanLimits(machines: [
            PlanLimits.Machine(host: "", accounts: [claude, LimitAccount(provider: "openai-codex", plan: "plus", windows: [])], updatedAt: ms),
            // The same account on a machine: once; another one: with its machine.
            PlanLimits.Machine(host: "nas", accounts: [claude, LimitAccount(provider: "openai-codex", plan: "pro", account: "b@x", windows: [
                LimitWindow(label: "Weekly", usedFraction: 0.2, resetsAt: ms + 2 * 86_400_000)])], updatedAt: ms),
        ])
        let snap = LimitsSnapshot.of(limits, now: now)
        XCTAssertTrue(snap.paired)
        XCTAssertEqual(snap.accounts.map(\.name), ["Claude", "ChatGPT"], "no windows: left out; the same account once")
        XCTAssertEqual(snap.accounts[1].host, "nas")
        XCTAssertEqual(snap.accounts[0].windows.map(\.label), ["5-hour", "Weekly Opus"])
        XCTAssertEqual(snap.accounts[0].windows.map(\.percent), ["92%", "100%"])
        XCTAssertTrue(snap.accounts[0].windows[1].usedUp)
        XCTAssertEqual(snap.accounts[0].fullest?.label, "Weekly Opus")
        XCTAssertTrue(snap.accounts[0].windows[0].nearly)
        // Past a reset: that window is reset; the timeline has each reset.
        XCTAssertEqual(snap.resets(after: now), [now.addingTimeInterval(3600), now.addingTimeInterval(86_400)])
        let later = snap.at(now.addingTimeInterval(2 * 3600))
        XCTAssertEqual(later.accounts[0].windows[0].usedFraction, 0)
        XCTAssertEqual(later.accounts[0].windows[0].resetsAt, 0)
        XCTAssertEqual(later.accounts[0].windows[1].usedFraction, 1, "not reset yet")
        XCTAssertEqual(later.resets(after: now.addingTimeInterval(2 * 3600)), [now.addingTimeInterval(86_400)])
    }

    func testTheAppKeepsItAndNotForTheDemo() {
        let store = MemoryStore()
        let m = HarloModel(store: store, deviceName: "iPhone")
        var reloads = 0
        m.limitsWidgetChanged = { reloads += 1 }
        m.host = PairedHarlo(key: "k", name: "box", endpoints: [])
        let now = Date()
        m.limits = HarloModel.sampleLimits(now: now)
        XCTAssertEqual(LimitsSnapshot.load(store)?.accounts.count, 1)
        XCTAssertEqual(reloads, 1)
        m.limits = HarloModel.sampleLimits(now: now)
        XCTAssertEqual(reloads, 1, "the same: not written again")
        m.forget()
        XCTAssertEqual(LimitsSnapshot.load(store)?.paired, false, "unpaired")
        XCTAssertEqual(reloads, 2)
        let demo = HarloModel(store: MemoryStore(), deviceName: "iPhone")
        demo.startDemo()
        XCTAssertNil(LimitsSnapshot.load(demo.store))
        XCTAssertEqual(LimitsSnapshot.sample(now: now).accounts.first?.windows.first?.percent, "92%")
    }
}

final class ReviewTests: XCTestCase {
    func testCommentsBecomeOneMessage() {
        let m = ReviewComment.message([
            ReviewComment(path: "src/b.rs", side: "new", line: 7, code: "  let x = `y`;", text: "Name it better"),
            ReviewComment(path: "src/a.rs", side: "old", line: 3, code: "check()", text: "Keep this\nit matters"),
        ])
        XCTAssertEqual(m, """
        Review comments on your changes. Please address each one:

        - `src/a.rs:3` (a line you removed): `check()`
          Keep this
          it matters
        - `src/b.rs:7`: `let x = 'y';`
          Name it better
        """)
    }
}

final class LimitsTests: XCTestCase {
    func testPlanLimitsFromHarlo() {
        let v = try! JSON.parse(#"""
        { "here": { "accounts": [{ "provider": "Claude", "plan": "max", "windows": [
            { "label": "Session (5 h)", "usedFraction": 1.0, "status": "exhausted", "resetsAt": 1700000000000 },
            { "label": "Weekly · Opus", "usedFraction": 0.95, "resetsAt": null } ] }], "updatedAt": 5 },
          "hosts": { "nas": { "accounts": [{ "provider": "openai-codex", "windows": [] }] }, "empty": { "accounts": [] } } }
        """#)
        let l = PlanLimits(v)
        XCTAssertEqual(l.machines.map(\.host), ["", "nas"])
        let w = l.machines[0].accounts[0].windows
        XCTAssertTrue(w[0].usedUp)
        XCTAssertEqual(w[1].name, "weekly Opus limit")
        XCTAssertEqual(w[1].resetsAt, 0)
        XCTAssertEqual(l.machines[1].accounts[0].name, "ChatGPT")
        XCTAssertFalse(l.isEmpty)
        XCTAssertTrue(PlanLimits(JSON.null).isEmpty)
        XCTAssertEqual(Event(["ev": "limits", "here": ["accounts": []], "hosts": [:]]), .limits(PlanLimits(machines: [.init(host: "", accounts: [], updatedAt: 0)])))
    }

    func testSessionLimit() {
        XCTAssertNil(SessionLimit(.null))
        let l = SessionLimit(["provider": "Claude", "label": "Weekly", "usedFraction": .double(1), "resetsAt": 9, "out": true, "resetAt": 9])
        XCTAssertEqual(l?.window.name, "weekly limit")
        XCTAssertEqual(l?.out, true)
        XCTAssertEqual(l?.resetAt, 9)
    }

    func testCompactNote() {
        var i = SessionInfo()
        i.contextWindow = 200_000
        i.compactAt = 160_000
        i.contextTokens = 100_000
        XCTAssertEqual(i.compactNote, "")
        i.contextTokens = 148_600
        XCTAssertEqual(i.compactNote, "11k tokens left before the context compacts")
        i.contextTokens = 170_000
        XCTAssertEqual(i.compactNote, "The context is at its limit: it compacts next")
        XCTAssertEqual(i.compactMark, 0.8, accuracy: 1e-9)
        XCTAssertEqual(i.contextWay, 1, "past where it compacts")
        i.contextTokens = 80_000
        XCTAssertEqual(i.contextWay, 0.5, accuracy: 1e-9)
        i.compactAt = 0
        XCTAssertEqual(i.contextWay, 0.4, accuracy: 1e-9, "to the window's end")
        let meta = SessionInfo(["compactAt": 160000, "limitRefused": true])
        XCTAssertEqual(meta.compactAt, 160_000)
        XCTAssertTrue(meta.limitRefused)
    }

    func testResetTime() {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "UTC")!
        let now = Date(timeIntervalSince1970: 1_700_000_000)
        XCTAssertEqual(resetTime(1_700_003_600_000, now: now, calendar: cal), "at 23:13")
        XCTAssertEqual(resetTime(1_700_000_000_000 + 2 * 86_400_000, now: now, calendar: cal), "Thu 22:13")
    }

    /// An older app's saved registration has no `limits`: on.
    func testPushRegistrationFromAnOlderApp() throws {
        let old = #"{"token":"ab","sandbox":false,"asks":true,"done":false}"#
        let p = try JSONDecoder().decode(PushRegistration.self, from: Data(old.utf8))
        XCTAssertFalse(p.done)
        XCTAssertTrue(p.limits)
        XCTAssertEqual(p.json["limits"], .bool(true))
        let c = PushContent(["k": "reset", "s": "limit-Weekly", "t": "Claude's weekly limit has reset"])
        XCTAssertTrue(c.isLimit)
        XCTAssertEqual(c.lines.title, "Claude's weekly limit has reset")
    }

    @MainActor func testSamplesHaveLimits() {
        XCTAssertFalse(HarloModel.sample().limits.isEmpty)
    }
}

final class MachinesTests: XCTestCase {
    func testSessionsSayTheirMachineAndShelf() {
        let s = SessionSummary(["key": "k", "host": "nas", "settled": "Merged"])
        XCTAssertEqual(s.host, "nas")
        XCTAssertEqual(s.settled, "Merged")
        let old = SessionSummary(["key": "k"])
        XCTAssertEqual(old.host, "")
        XCTAssertEqual(old.settled, "")
    }

    func testPlacesOnOtherMachines() {
        var c = NewSessionChoices(["projects": [["id": 1, "name": "web", "agent": "claude"], ["id": 2, "name": "pipeline", "host": "nas", "agent": "claude", "agents": ["harlo"]]],
                                   "agents": [["id": "claude", "label": "Claude"], ["id": "harlo", "label": "Harlo"], ["id": "other", "label": "Other"]], "defaultAgent": "claude",
                                   "machines": [["host": "nas", "connected": true, "home": "/home/r", "agents": ["harlo", "other"]], ["host": "box", "connected": false]]])
        XCTAssertEqual(c.machines.map(\.host), ["", "box", "nas"], "machines without projects too, this computer first")
        XCTAssertEqual(c.host(.home("box")), "box")
        XCTAssertEqual(c.host(.project(2)), "nas")
        XCTAssertEqual(c.host(.project(1)), "")
        XCTAssertTrue(c.needsConnecting(.home("box")))
        XCTAssertFalse(c.needsConnecting(.project(2)))
        XCTAssertFalse(c.needsConnecting(.home("")))
        XCTAssertEqual(c.agents(for: .home("nas")).map(\.id), ["harlo", "other"], "that machine's agents")
        XCTAssertEqual(c.agent(for: .home("nas")), "harlo", "claude isn't there: its first")
        XCTAssertEqual(c.agent(for: .home("")), "claude")
        XCTAssertEqual(c.agent(for: .project(2)), "harlo")
        XCTAssertTrue(c.agents(for: .home("box")).isEmpty, "not connected: nothing known")
        c.connected(RemoteMachine(host: "box", connected: true, home: "/root", agents: ["other"]))
        XCTAssertFalse(c.needsConnecting(.home("box")))
        XCTAssertEqual(c.agent(for: .home("box")), "other")
        // An older harlo: no machines, only those with projects.
        let old = NewSessionChoices(["projects": [["id": 2, "name": "pipeline", "host": "nas"]]])
        XCTAssertTrue(old.hosts.isEmpty)
        XCTAssertEqual(old.machines.map(\.host), ["", "nas"])
        XCTAssertFalse(old.needsConnecting(.project(2)))
    }

    func testASessionsIconShowsItsModelsMaker() {
        let s = SessionSummary(["key": "k", "harness": "claude", "model": "glm-coding/glm-5.3[1m]", "modelName": "GLM 5.3", "maker": "zai-coding-plan"])
        XCTAssertEqual(s.modelName, "GLM 5.3")
        XCTAssertEqual(s.maker, "zai-coding-plan")
        XCTAssertEqual(SessionSummary(["key": "old"]).maker, "", "from a harlo that doesn't say")
        XCTAssertEqual(SessionInfo(["modelId": "opencode-go/claude-haiku-5-5", "maker": "anthropic"]).maker, "anthropic")
    }

    func testProvidersHaveTheirBrandTiles() throws {
        let colors: JSON = ["surface": ["background": "#ff101010", "foreground": "#ffeeeeee"], "primary": ["base": "#ffc6a0f6"]]
        let p = try XCTUnwrap(Palette(colors, light: false))
        let plain = p.makerTile("")
        XCTAssertNotNil(plain.ink)
        XCTAssertEqual(p.makerTile("a provider nobody knows").fill, plain.fill)
        for maker in ["anthropic", "openai", "google", "zai-coding-plan", "kimi-for-coding", "openrouter", "deepseek", "mistral", "xai"] {
            XCTAssertNotEqual(p.makerTile(maker).fill, plain.fill, maker)
        }
        XCTAssertEqual(p.makerTile("openai").fill, RGBA(0, 0, 0))
        XCTAssertEqual(p.makerTile("deepseek").fill, RGBA(hex: "#4D6BFE"))
        // A logo in its own colours isn't tinted.
        XCTAssertNil(p.makerTile("google").ink)
        XCTAssertNil(p.makerTile("kimi-for-coding").ink)
    }

    func testANewSessionsModelHasItsMaker() {
        let c = NewSessionChoices(["agentModels": ["harlo": [["id": "opencode-go/glm-5.3", "name": "GLM 5.3", "maker": "opencode"],
                                                              ["id": "openai/gpt-5", "name": "GPT-5"]]]])
        XCTAssertEqual(c.maker(of: "opencode-go/glm-5.3"), "opencode")
        // From a harlo that doesn't say: the provider's own id.
        XCTAssertEqual(c.maker(of: "openai/gpt-5"), "openai")
        XCTAssertEqual(c.maker(of: ""), "")
    }

    func testAWidgetRowKeepsItsMaker() throws {
        let item = WidgetSnapshot.Item(key: "k", title: "T", harness: "harlo", maker: "openai", status: "busy", modified: 1)
        let back = try JSONDecoder().decode(WidgetSnapshot.Item.self, from: JSONEncoder().encode(item))
        XCTAssertEqual(back, item)
        // Saved by an earlier version of the app.
        let old = Data(#"{"key":"k","title":"T","harness":"harlo","status":"busy","modified":1}"#.utf8)
        XCTAssertEqual(try JSONDecoder().decode(WidgetSnapshot.Item.self, from: old).maker, "")
    }
}

final class HelperTests: XCTestCase {

    func testHarlosMessagesAreHarlos() throws {
        let v: JSON = ["key": "m3:u", "kind": "notice", "title": "harlo", "subtitle": "live:3",
                       "text": "The Harlo session \"Helper\" (live:3) finished and reported: succeeded."]
        let report = Row(v)
        XCTAssertTrue(report.fromHarlo)
        XCTAssertTrue(report.isSent, "it starts a turn")
        XCTAssertEqual(report.subtitle, "live:3")
        let warning = Row(key: "n1", kind: "notice", text: "Careful", title: "warning")
        XCTAssertFalse(warning.fromHarlo)
        XCTAssertFalse(warning.isSent)
        XCTAssertTrue(Row(key: "u1", kind: "user", text: "hi").isSent)
    }

    func testHarlosApprovalSaysWhy() {
        let danger = UIRequest(["id": "1", "method": "select", "title": "Allow tool: bash\nReason: this can't be undone: it resets the branch", "approval": true])
        XCTAssertEqual(danger.tool, "bash")
        XCTAssertEqual(danger.note, "This can't be undone: it resets the branch")
        let details = UIRequest(["id": "5", "method": "select", "title": "Allow tool: bash\nReason: demo approval\nCommand: ls -la", "approval": true])
        XCTAssertEqual(details.note, "Demo approval", "a command line is a detail, not why")
        let outside = UIRequest(["id": "2", "method": "select", "title": "Allow tool: bash\nOutside the sandbox", "approval": true])
        XCTAssertEqual(outside.note, "Outside the sandbox")
        let plain = UIRequest(["id": "3", "method": "select", "title": "Allow tool: write", "approval": true])
        XCTAssertEqual(plain.tool, "write")
        XCTAssertEqual(plain.note, "")
        XCTAssertEqual(UIRequest(["id": "4", "method": "select", "title": "Split into helpers?"]).tool, "")
    }

    @MainActor func testOpeningAgainShowsOnlyWhatsCurrent() {
        let s = OpenSession(key: "live:1")
        s.opened(liveKey: "live:1", harness: "harlo")
        let todo: JSON = ["ev": "todos", "key": "live:1", "phases": [["name": "Fix", "tasks": [["content": "Run the tests", "status": "in_progress"]]]]]
        s.take(Event(todo)!)
        XCTAssertEqual(s.todos.count, 1)
        // Opened again, harlo sends what's current: none left, none show.
        s.liveKey = ""
        s.opened(liveKey: "live:2", harness: "harlo")
        XCTAssertTrue(s.todos.isEmpty)
    }

    @MainActor func testStoppedMessagesComeBack() {
        let jpeg = Data([0xFF, 0xD8, 0xFF, 1, 2, 3])
        let ev = Event(["ev": "unsent", "key": "live:1", "text": "fix the tests\n\nthen this",
                        "photos": [["data": .string(jpeg.base64EncodedString()), "mimeType": "image/jpeg"], ["data": "not base64!", "mimeType": "image/png"]]])
        guard case .unsent(let k, let text, let photos)? = ev else { return XCTFail("\(String(describing: ev))") }
        XCTAssertEqual(k, "live:1")
        XCTAssertEqual(text, "fix the tests\n\nthen this")
        XCTAssertEqual(photos.map(\.data), [jpeg])
        let s = OpenSession(key: "live:1")
        s.opened(liveKey: "live:1", harness: "harlo")
        s.draft = "typed since"
        s.take(ev!)
        // Above what's typed meanwhile, its photos for the composer.
        XCTAssertEqual(s.draft, "fix the tests\n\nthen this\n\ntyped since")
        XCTAssertEqual(s.returnedPhotos.map(\.data), [jpeg])
        // A photo alone: the words stay as they are.
        s.take(Event(["ev": "unsent", "key": "live:1", "text": "", "photos": [["data": .string(jpeg.base64EncodedString()), "mimeType": "image/jpeg"]]])!)
        XCTAssertEqual(s.draft, "fix the tests\n\nthen this\n\ntyped since")
        XCTAssertEqual(s.returnedPhotos.count, 2)
    }

    func testColoursAsHex() {
        XCTAssertEqual(RGBA(hex: "#5b9bf0")?.hex, "#5b9bf0")
    }
}

@MainActor
final class ReplayTests: XCTestCase {
    /// A recording as harlo-probe writes one.
    static let recording = [
        #"{"ready":{"name":"workstation","features":["pictures","limits"]}}"#,
        #"{"call":"sessions","args":{},"reply":{"sessions":[{"key":"live:1","title":"Fix the scrolling","harness":"harlo","status":"input"}]}}"#,
        #"{"call":"open","args":{"key":"live:1"},"reply":{"key":"live:1","harness":"harlo"}}"#,
        #"{"ev":{"ev":"reset","key":"live:1","rows":[{"key":"u1","kind":"user","text":"Fix the scrolling"},{"key":"t1","kind":"tool","title":"bash","label":"Run the tests","command":"cargo test"}]}}"#,
        #"{"ev":{"ev":"request","key":"live:1","request":{"id":"r1","method":"select","title":"Allow tool: bash","options":["Approve","Deny"],"approval":true}}}"#,
        #"{"scene":"approval"}"#,
        #"{"call":"answer","args":{"key":"live:1","requestId":"r1","answer":{"value":"Deny"}},"reply":{"ok":true}}"#,
        #"{"ev":{"ev":"cleared","key":"live:1","id":"r1"}}"#,
        #"{"ev":{"ev":"rows","key":"live:1","changes":[]}}"#,
        #"{"call":"files","args":{"key":"live:1","query":"no"},"reply":{"files":["notes.txt"]}}"#,
        #"{"scene":"answered"}"#,
    ].joined(separator: "\n")

    func testScenesAndAnswers() throws {
        XCTAssertEqual(Replay.scenes(in: Self.recording), ["approval", "answered"])
        XCTAssertThrowsError(try Replay(recording: Self.recording, scene: "nope"))
        let r = try Replay(recording: Self.recording, scene: "approval")
        XCTAssertEqual(r.harloName, "workstation")
        XCTAssertTrue(r.features.contains("pictures"))
        XCTAssertEqual(r.events(of: "live:1").map { $0["ev"].text }, ["reset", "request"], "only up to the scene")
        // A request made only after the scene still answers; one never made says so.
        XCTAssertEqual(r.answer("files", ["key": "live:1", "query": "other"])["files"].array?.count, 1)
        XCTAssertNotNil(r.answer("diff", [:])["error"].string)
    }

    func testItsTimesAreAsOfNow() throws {
        // Recorded on 2026-11-17: a session changed then (seconds), a request
        // asked 2 s before the recording's last moment (ms).
        let rec = [
            #"{"call":"sessions","args":{"since":1794890000000},"reply":{"sessions":[{"key":"live:1","modified":1794890000}]}}"#,
            #"{"ev":{"ev":"request","key":"live:1","request":{"id":"r1","asked":1794889998000,"tokens":18400}}}"#,
            #"{"scene":"asked"}"#,
        ].joined(separator: "\n")
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let r = try Replay(recording: rec, scene: "asked", now: now)
        let request = r.events(of: "live:1").first?["request"]
        XCTAssertEqual(request?["asked"].int, 1_799_999_998_000, "2 s before now, as it was before the recording's end")
        XCTAssertEqual(request?["tokens"].int, 18400, "numbers that aren't times stay")
        // What was asked stays as it was, so its answer is still found.
        XCTAssertEqual(r.answer("sessions", ["since": 1_794_890_000_000])["sessions"][0]["modified"].int, 1_800_000_000)
    }

    func testAWikiPageKeepsItsOwnLinks() {
        let html = #"<p>See <a href="../quickstart.md">the start</a>, <a href="repo://src/a.rs#L4-L9">a.rs</a> and <a href="javascript:x()">this</a>.</p>"#
        let links = { (blocks: [RichBlock]) -> [String] in
            guard case .paragraph(let spans)? = blocks.first else { return [] }
            return spans.compactMap(\.link)
        }
        // A reply keeps web links only; a wiki page its own too.
        XCTAssertEqual(links(RichText.parse(html)), [])
        XCTAssertEqual(links(RichText.parse(html, keepingAnyLink: true)), ["../quickstart.md", "repo://src/a.rs#L4-L9"])
    }

    func testFailedAnswerRemainsAvailableForRetry() async throws {
        let recording = Self.recording.replacingOccurrences(of: #""reply":{"ok":true}"#, with: #""reply":{"error":"Not delivered"}"#)
        let m = HarloModel.replaying(try Replay(recording: recording, scene: "approval"))
        for _ in 0..<250 where m.sessions.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
        m.open(try XCTUnwrap(m.sessions.first))
        let s = try XCTUnwrap(m.session)
        for _ in 0..<250 where s.requests.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
        let request = try XCTUnwrap(s.requests.first)
        let delivered = await m.answer(request, request.approval(false), in: s.key)
        XCTAssertFalse(delivered)
        XCTAssertEqual(s.requests.first?.id, request.id)
        XCTAssertFalse(m.answered.contains(request.id))
    }

    func testTheWebsitesThemeIsOneThePhoneTakes() throws {
        // ios/fixtures/site-theme.json: the tour's theme for the website's pictures.
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("fixtures/site-theme.json")
        let theme = try XCTUnwrap(Theme(try JSON.parse(Data(contentsOf: url))))
        XCTAssertEqual(theme.family, "Kanagawa Dragon")
        let m = HarloModel.sample(theme: theme)
        XCTAssertEqual(m.theme, theme)
        XCTAssertNil(HarloModel.sample().theme)
    }

    func testALiveActivityHarloRefusesIsNotKept() async throws {
        // harlo off the relay refuses the activity: the app is told, and
        // ends the one it started.
        let refusing = Self.recording + "\n" + #"{"call":"activity","args":{},"reply":{"error":"Live Activities go through the relay: turn it on first."}}"#
        let off = HarloModel.replaying(try Replay(recording: refusing, scene: "approval"))
        for _ in 0..<250 where off.state != .connected { try await Task.sleep(for: .milliseconds(20)) }
        XCTAssertNil(off.followsActivities, "a harlo that doesn't say is tried")
        let refused = await off.setActivityToken("ab12", for: "live:1")
        XCTAssertEqual(refused, .refused)
        XCTAssertFalse(refused.keeps(followed: true))

        let taking = Self.recording + "\n" + #"{"call":"activity","args":{},"reply":{"ok":true}}"#
        let on = HarloModel.replaying(try Replay(recording: taking, scene: "approval"))
        for _ in 0..<250 where on.state != .connected { try await Task.sleep(for: .milliseconds(20)) }
        let taken = await on.setActivityToken("ab12", for: "live:1")
        XCTAssertEqual(taken, .taken)
        XCTAssertTrue(taken.keeps(followed: false))

        // harlo couldn't be asked: one it already follows stays, a new one goes.
        XCTAssertTrue(ActivityHandOver.unreachable.keeps(followed: true))
        XCTAssertFalse(ActivityHandOver.unreachable.keeps(followed: false))
    }

    func testAHarloThatCannotReachThePhoneSaysSo() throws {
        func cannot(_ said: String) throws -> Bool {
            let recording = Self.recording.replacing(#""features":["pictures","limits"]"#, with: #""features":["pictures","limits"]"# + said, maxReplacements: 1)
            return HarloModel.replaying(try Replay(recording: recording, scene: "approval")).cannotReachPhone
        }
        XCTAssertTrue(try cannot(#","activities":false"#))
        XCTAssertFalse(try cannot(#","activities":true"#))
        XCTAssertFalse(try cannot(""), "one that doesn't say gets no warning")
    }

    func testASecondTapWhileAnAnswerIsOnItsWaySendsNothing() async throws {
        let m = HarloModel.replaying(try Replay(recording: Self.recording, scene: "approval"))
        for _ in 0..<250 where m.sessions.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
        m.open(try XCTUnwrap(m.sessions.first))
        let s = try XCTUnwrap(m.session)
        for _ in 0..<250 where s.requests.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
        let request = try XCTUnwrap(s.requests.first)
        async let first = m.answer(request, request.approval(true), in: s.key)
        async let second = m.answer(request, request.approval(false), in: s.key)
        let taken = await [first, second]
        XCTAssertEqual(taken.filter { $0 }.count, 1, "one answer goes, the other tap waits")
        XCTAssertTrue(m.answering.isEmpty)
        XCTAssertTrue(m.answered.contains(request.id))
    }

    func testTheAppShowsTheRecordingAtAScene() async throws {
        let m = HarloModel.replaying(try Replay(recording: Self.recording, scene: "approval"))
        XCTAssertTrue(m.replaying)
        for _ in 0..<250 where m.sessions.isEmpty { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(m.state, .connected)
        XCTAssertEqual(m.host?.name, "workstation")
        let summary = try XCTUnwrap(m.sessions.first)
        m.open(summary)
        let s = try XCTUnwrap(m.session)
        for _ in 0..<250 where s.rows.isEmpty || s.requests.isEmpty { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(s.rows.map(\.kind), ["user", "tool"])
        XCTAssertEqual(s.rows.last?.label, "Run the tests")
        XCTAssertEqual(s.requests.first?.id, "r1")
        // Answering it: harlo's `cleared` follows.
        await m.answer(s.requests[0], s.requests[0].approval(false))
        for _ in 0..<250 where !s.requests.isEmpty { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertTrue(s.requests.isEmpty)
        XCTAssertNil(m.alert)
        // It stays connected whatever happens to the app.
        m.suspend()
        XCTAssertEqual(m.state, .connected)
    }
}

/// The app's recording (tools/ios-record.sh) played back at each scene, as
/// the UI tests and screenshots see it.
@MainActor
final class RecordingTests: XCTestCase {
    static let text = try? String(contentsOf: URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        .appendingPathComponent("../../../fixtures/recording.jsonl").standardized, encoding: .utf8)
    static let main = "The session list jumps to the top"

    func open(_ scene: String, _ title: String = main) async throws -> (HarloModel, OpenSession) {
        let text = try XCTUnwrap(Self.text, "ios/fixtures/recording.jsonl")
        let m = HarloModel.replaying(try Replay(recording: text, scene: scene))
        for _ in 0..<100 where m.sessions.isEmpty { try await Task.sleep(nanoseconds: 20_000_000) }
        let summary = try XCTUnwrap(m.sessions.first { $0.title.hasPrefix(title) }, "\(scene): \(m.sessions.map(\.title))")
        m.open(summary)
        let s = try XCTUnwrap(m.session)
        for _ in 0..<100 where s.rows.isEmpty || s.loading { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertNil(s.error, scene)
        return (m, s)
    }

    func testEveryScene() async throws {
        let text = try XCTUnwrap(Self.text)
        XCTAssertEqual(Replay.scenes(in: text), ["session", "approval", "working", "end", "edit", "command", "background"])
        let tools = { (s: OpenSession) in s.rows.filter { $0.kind == "tool" } }

        var (m, s) = try await open("session")
        XCTAssertEqual(m.sessions.count, 3, "\(m.sessions.map(\.title))")
        XCTAssertTrue(m.sessions.allSatisfy { $0.harness == "harlo" })
        // The fix's calls gather in one box after the reply, which names the file.
        guard case .work(let work)? = s.items.last else { return XCTFail("\(s.items.map(\.id))") }
        XCTAssertEqual(work.files.map { [$0.path, String($0.added), String($0.removed)] }, [["src/sidebar.rs", "2", "2"]])
        XCTAssertEqual(work.steps.map(\.verb), ["Thought", "Read", "Searched", "Edited", "Ran"])
        XCTAssertEqual(tools(s).map { ToolName.words($0.title, running: false) }, ["Read file", "Searched", "Edited file", "Ran command"])
        XCTAssertTrue(tools(s).contains { $0.command == "./run-tests.sh" })
        XCTAssertTrue(s.rows.contains { $0.html.contains("Found it.") && $0.html.contains("src/sidebar.rs") })
        XCTAssertEqual(Int(s.info.contextUsed * 100), 9)
        let files = await m.files(matching: "")
        XCTAssertTrue(files.contains("src/sidebar.rs"), "\(files)")
        let file = await m.file("src/sidebar.rs")
        XCTAssertTrue(file?.lines.contains { $0.contains("merge_by_key") } == true)

        (m, s) = try await open("approval")
        let approval = try XCTUnwrap(s.requests.first)
        XCTAssertTrue(approval.approval && approval.title.contains("git clean"), approval.title)
        XCTAssertEqual(m.waiting.count, 1)
        // A command still running.
        (m, s) = try await open("working")
        XCTAssertTrue(tools(s).contains { $0.command == "./build.sh" && $0.state != "done" }, "\(tools(s).map { "\($0.command) \($0.state)" })")

        (m, s) = try await open("end")
        XCTAssertTrue(s.info.modelId.hasSuffix("tour-helper"), s.info.modelId)
        XCTAssertTrue(s.rows.last?.html.contains("The session list keeps its place now") == true)
        let models = await m.models()
        XCTAssertEqual(models.map(\.name), ["Tour Coder", "Tour Helper"])
        let changes = await m.changes()
        XCTAssertEqual(changes?.files.map(\.path), ["src/sidebar.rs"])
        let diff = await m.diff("src/sidebar.rs")
        XCTAssertTrue(diff?.hunks.flatMap(\.lines).contains { $0.text.contains("merge_by_key") } == true)
        let log = await m.actionLog()
        XCTAssertTrue(log?.entries.contains { $0.target.contains("run-tests.sh") } == true, "\(log?.entries.map(\.target) ?? [])")

        // After the tour's end. An edit to read before it's answered,
        // refused with what to do instead.
        (m, s) = try await open("edit")
        let edit = try XCTUnwrap(s.requests.first)
        XCTAssertEqual(edit.asks, "Wants to edit a file")
        XCTAssertEqual(edit.detail, "src/sidebar.rs")
        XCTAssertTrue(edit.diff.hasPrefix("@@") && edit.diff.contains("+pub fn refresh"), edit.diff)
        XCTAssertTrue(edit.always.hasPrefix("Allow always applies to "), edit.always)
        XCTAssertTrue(m.takesReasons && m.showsPictures)
        let refused = await m.answer(edit, edit.refusal(saying: "Keep the name"))
        XCTAssertTrue(refused && s.requests.isEmpty, m.alert ?? "")
        // A command the agent waits for can go to the background.
        (m, s) = try await open("command")
        XCTAssertFalse(s.backgroundCall.isEmpty)
        XCTAssertEqual(s.doing?.text, "Running ./build.sh")
        let sent = await m.sendToBackground()
        XCTAssertTrue(sent, m.alert ?? "")
        // There it's listed with Stop, over the goal and what it waits for.
        (m, s) = try await open("background")
        XCTAssertEqual(s.backgroundCall, "")
        XCTAssertEqual(s.jobs.map(\.title), ["Command", "Goal"])
        XCTAssertEqual(s.jobs.map(\.action), ["Stop", "Resume"])
        XCTAssertEqual(s.jobs.last?.detail, "It needs the release date.")
        XCTAssertTrue(s.rows.contains { $0.html.contains("Tagging it needs the release date") })
        XCTAssertTrue(s.commands.contains { $0.name == "goal" }, "\(s.commands.map(\.name))")
        let stopped = await m.act(on: try XCTUnwrap(s.jobs.first))
        XCTAssertTrue(stopped, m.alert ?? "")
    }
}

final class QueuedMessageTests: XCTestCase {
    /// A steer sent leaves the queue; the rows after it keep their ids, so
    /// the list doesn't hand one row's state to the next.
    func testRowsKeepTheirIdsWhenOneLeaves() {
        let before = QueuedMessage.list(steering: ["Use the other file"], followUp: ["Update the changelog", "Then run the tests"])
        XCTAssertEqual(before.map(\.text), ["Use the other file", "Update the changelog", "Then run the tests"])
        XCTAssertEqual(before.map(\.isSteering), [true, false, false])
        let after = QueuedMessage.list(steering: [], followUp: ["Update the changelog", "Then run the tests"])
        XCTAssertEqual(after.map(\.id), Array(before.map(\.id).dropFirst()))
        // Sent now: the follow-up becomes steering, and the one left waiting
        // keeps its row.
        let sent = QueuedMessage.list(steering: ["Update the changelog"], followUp: ["Then run the tests"])
        XCTAssertEqual(sent.map(\.text), ["Update the changelog", "Then run the tests"])
        XCTAssertEqual(sent.last?.id, before.last?.id)
    }

    /// The same words queued twice are two rows.
    func testTwoAlikeAreTwoRows() {
        let q = QueuedMessage.list(steering: [], followUp: ["again", "again"])
        XCTAssertEqual(Set(q.map(\.id)).count, 2)
        XCTAssertNotEqual(QueuedMessage.list(steering: ["again"], followUp: ["again"]).map(\.id).first, q.first?.id)
    }

    /// While it works a message steers, waits, or stops the run and goes
    /// instead; idle, it's a new turn whatever was asked.
    @MainActor func testHowAMessageGoes() {
        XCTAssertEqual(HarloModel.mode(busy: true, steer: false, stopping: true), .stopAndSend)
        XCTAssertEqual(HarloModel.mode(busy: true, steer: true, stopping: false), .steer)
        XCTAssertEqual(HarloModel.mode(busy: true, steer: false, stopping: false), .followUp)
        XCTAssertEqual(HarloModel.mode(busy: false, steer: true, stopping: true), .normal)
        XCTAssertEqual(SendMode.stopAndSend.rawValue, "stopAndSend", "the name harlo's phone server reads")
    }
}

/// What a session has beside its conversation, and an approval as harlo
/// on the computer words it.
final class AsideTests: XCTestCase {
    func testAnApprovalCarriesWhatItWantsItsChangeAndWhatAlwaysCovers() {
        let r = UIRequest(["id": "p1", "method": "select", "title": "Allow tool: edit\na.txt", "message": "a.txt",
                           "options": ["Allow once", "Allow always", "Deny"], "approval": true,
                           "wants": "edit a file", "detail": "a.txt", "why": "Asks because the rule says ask.",
                           "diff": "@@ -1 +1 @@\n-one\n+two", "always": "Allow always applies to every edit."])
        XCTAssertEqual(r.asks, "Wants to edit a file")
        XCTAssertEqual(r.detail, "a.txt")
        XCTAssertTrue(r.diff.contains("+two"))
        XCTAssertEqual(r.always, "Allow always applies to every edit.")
        // Refused with a reason, trimmed; without one, a plain refusal.
        XCTAssertEqual(r.refusal(saying: "  Keep it.\n"), ["value": "Deny", "reason": "Keep it."])
        XCTAssertEqual(r.refusal(saying: "  "), ["value": "Deny"])
        // An older harlo's: no words of its own.
        let old = UIRequest(["id": "p2", "method": "select", "title": "Allow tool: shell\nls", "options": ["Allow once", "Deny"], "approval": true])
        XCTAssertEqual(old.asks, "")
        XCTAssertEqual(old.diff, "")
    }

    func testAFailedCallSaysItInAWordAndKeepsWhy() {
        let row = Row(["key": "m1/tool/c1", "kind": "tool", "title": "edit", "state": "error", "result": "Declined",
                       "error": "The person declined this call and said: Keep the name"])
        XCTAssertEqual(row.result, "Declined")
        XCTAssertEqual(row.error, "The person declined this call and said: Keep the name")
        XCTAssertEqual(Row(["key": "m1/tool/c2", "kind": "tool", "title": "read", "state": "done"]).error, "")
    }

    func testJobRowsComeWithTheCommandThatCanGoToTheBackground() {
        let ev = Event(["ev": "jobs", "key": "s1", "background": "call_7", "items": [
            ["id": "job:j1", "symbol": "terminal", "title": "Command", "text": "npm run dev", "note": "In the background", "action": "Stop", "working": true],
            ["id": "goal:resume", "symbol": "scope", "title": "Goal", "text": "Ship it", "detail": "It needs a date.", "note": "Paused", "action": "Resume", "working": false],
            ["title": "No id: left out"],
        ]])
        guard case .jobs(let key, let rows, let background) = ev else { return XCTFail("a jobs event (\(String(describing: ev)))") }
        XCTAssertEqual(key, "s1")
        XCTAssertEqual(background, "call_7")
        XCTAssertEqual(rows.map(\.id), ["job:j1", "goal:resume"])
        XCTAssertEqual(rows[0].spoken, "Command, npm run dev, In the background")
        XCTAssertEqual(rows[1].spoken, "Goal, Ship it, It needs a date., Paused")
        XCTAssertTrue(rows[0].working)
        XCTAssertFalse(rows[1].working)
        XCTAssertEqual(ev?.sessionKey, "s1")
    }

    func testCurrentToolsHaveWords() {
        XCTAssertEqual(ToolName.words("execute", running: true), "Running a script")
        XCTAssertEqual(ToolName.words("execute", running: false), "Ran a script")
        XCTAssertEqual(ToolName.words("shell", running: true), "Running command")
        XCTAssertEqual(ToolName.words("goal", running: false), "Set the goal")
    }
}
