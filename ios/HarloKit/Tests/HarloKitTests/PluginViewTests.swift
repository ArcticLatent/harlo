import Foundation
import XCTest

@testable import HarloKit

final class PluginViewTests: XCTestCase {
    /// A view as Harlo on the computer sends it: parts it knows, parts it
    /// doesn't (left out), and missing fields read as empty.
    func testAViewIsReadForgivingly() throws {
        let parts = ViewPart.parts(try JSON.parse(#"""
        [{ "type": "stack", "children": [
            { "type": "heading", "text": "Queue" },
            { "type": "audio", "src": "x.wav" },
            { "type": "keyvalue", "items": [{ "key": "VRAM", "value": 12, "tone": "good" }, { "value": "no key" }] },
            { "type": "progress", "value": 1.4, "label": "Done" },
            { "type": "button", "label": "Cancel", "action": "cancel", "args": { "id": 3 }, "tone": "bad" },
            { "type": "button", "label": "Does nothing" },
            { "type": "video", "src": "out/clip.mp4", "autoplay": true, "loop": true },
            { "type": "gallery", "images": [{ "src": "a.png", "alt": "A", "action": "harlo.open", "args": "a.png" }, { "alt": "no src" }] },
            { "type": "form", "action": "run", "fields": [
                { "key": "steps", "type": "slider", "min": 1, "max": 50 },
                { "key": "size", "type": "select", "options": ["512", { "value": 1024, "label": "Large" }] },
                { "key": "prompt" }
            ] }
        ] }]
        """#))
        guard case .stack(let c) = parts.first else { return XCTFail("a stack: \(parts)") }
        XCTAssertEqual(c.count, 7)
        XCTAssertEqual(c[0], .heading("Queue"))
        guard case .keyValue(let pairs) = c[1] else { return XCTFail("key-values") }
        XCTAssertEqual(pairs.map(\.value), ["12"])
        XCTAssertEqual(pairs.first?.tone, .good)
        XCTAssertEqual(c[2], .progress(value: 1, label: "Done"))
        let stop = ViewPart.parts(try JSON.parse(#"{ "type": "progress", "label": "a.bin", "action": "stop", "args": { "id": 2 } }"#))
        XCTAssertEqual(stop, [.progress(value: nil, label: "a.bin", button: ViewButton(label: "Stop", action: ViewAction(name: "stop", args: ["id": 2])))])
        XCTAssertEqual(c[3], .button(label: "Cancel", action: ViewAction(name: "cancel", args: ["id": 3]), tone: .bad))
        guard case .video(let video) = c[4] else { return XCTFail("a video") }
        XCTAssertTrue(video.autoplay && video.looping && video.muted)
        XCTAssertEqual(ViewPart.videos(parts).map(\.src), ["out/clip.mp4"])
        guard case .gallery(let pictures) = c[5] else { return XCTFail("a gallery") }
        XCTAssertEqual(pictures.count, 1)
        XCTAssertEqual(pictures.first?.action?.isBuiltIn, true)
        XCTAssertEqual(pictures.first?.action?.subject, "a.png")
        guard case .form(let action, let submit, let fields) = c[6] else { return XCTFail("a form") }
        XCTAssertEqual(action, "run")
        XCTAssertEqual(submit, "Send")
        XCTAssertEqual(fields.map(\.kind), [.slider, .select, .text])
        XCTAssertEqual(fields[0].start, .double(1))
        XCTAssertEqual(fields[1].options.map(\.label), ["512", "Large"])
        XCTAssertEqual(fields[1].start, "512")
        XCTAssertEqual(fields[2].label, "prompt")
    }

    /// A tool row carries the views plugins drew for what its script called.
    func testAToolRowCarriesItsViews() throws {
        let row = Row(try JSON.parse(#"""
        { "key": "m1/tool/c1", "kind": "tool", "title": "execute",
          "views": [{ "plugin": "studio", "view": [{ "type": "text", "text": "Rendered", "tone": "good" }] },
                    { "plugin": "studio", "view": [{ "type": "audio" }] },
                    { "view": [{ "type": "divider" }] }] }
        """#))
        XCTAssertEqual(row.views.count, 1)
        XCTAssertEqual(row.views.first?.plugin, "studio")
        XCTAssertEqual(row.views.first?.parts, [.text("Rendered", tone: .good, mono: false)])
        XCTAssertTrue(Row(["key": "k", "kind": "tool"]).views.isEmpty)
    }

    /// A picture that carries its own bytes needs nothing from the computer.
    func testADataPictureCarriesItsBytes() throws {
        let part = ViewPart(["type": "image", "src": "data:image/png;base64,AQID"])
        guard case .image(let picture) = part else { return XCTFail("a picture") }
        XCTAssertEqual(picture.inline, Data([1, 2, 3]))
        guard case .image(let file) = ViewPart(["type": "image", "src": "/tmp/a.png"]) else { return XCTFail("a picture") }
        XCTAssertNil(file.inline)
    }

    /// A panel is listed by its plugin and name, its title read as given.
    func testPanelsAreListed() throws {
        let panel = PluginPanel(["plugin": "studio", "name": "outputs", "title": "Renders", "icon": "images", "refresh": 5])
        XCTAssertEqual(panel, PluginPanel(plugin: "studio", name: "outputs", title: "Renders", icon: "images", refresh: 5))
        XCTAssertEqual(panel?.id, "studio/outputs")
        XCTAssertEqual(PluginPanel(["plugin": "studio", "name": "q"])?.title, "q")
        XCTAssertNil(PluginPanel(["name": "q"]))
    }

    /// The UI tests' recording has a plugin's panel, and its button's
    /// answer, as the phone reads them.
    func testTheRecordingDrawsAPluginsPanel() throws {
        let file = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().appendingPathComponent("../../../fixtures/recording.jsonl")
        let replay = try Replay(recording: String(contentsOf: file, encoding: .utf8), scene: "end")
        XCTAssertTrue(replay.features.contains("views"))
        let panels = (replay.answer("panels", [:])["panels"].array ?? []).compactMap(PluginPanel.init)
        XCTAssertEqual(panels.map(\.title), ["Renders"])
        let parts = ViewPart.parts(replay.answer("panel", [:])["view"])
        guard case .stack(let c) = parts.first else { return XCTFail("a stack: \(parts)") }
        XCTAssertEqual(c.first, .heading("Latest render"))
        XCTAssertTrue(c.contains { if case .button(let label, _, _) = $0 { label == "Run again" } else { false } })
        let answer = ViewPart.parts(replay.answer("viewAction", [:])["view"])
        XCTAssertEqual(answer, [.text("Queued with seed 8.", tone: .good, mono: false)])
    }

    /// A video is kept under its own extension, apart for each session.
    func testAVideoIsKeptByItsSource() {
        let a = HarloModel.videoFile(.plugin("studio", src: "/x/out/Clip.MOV"), session: "s1")
        XCTAssertEqual(a.pathExtension, "mov")
        XCTAssertEqual(a, HarloModel.videoFile(.plugin("studio", src: "/x/out/Clip.MOV"), session: "s1"))
        XCTAssertNotEqual(a, HarloModel.videoFile(.plugin("studio", src: "/x/out/Clip.MOV"), session: "s2"))
        XCTAssertEqual(HarloModel.videoFile(.file("render"), session: "s1").pathExtension, "mp4")
    }
}
