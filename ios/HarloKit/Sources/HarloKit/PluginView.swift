import Foundation

/// A plugin's view, as Harlo on the computer sends it: parts in the format
/// plugins give them. Read forgivingly: a part this app doesn't know is
/// left out, and missing fields read as empty.
public indirect enum ViewPart: Equatable, Sendable {
    case stack([ViewPart])
    case row([ViewPart])
    case section(title: String, children: [ViewPart])
    case heading(String)
    case text(String, tone: ViewTone, mono: Bool)
    case markdown(String)
    case badge(String, tone: ViewTone)
    /// From 0 to 1; nil while it isn't known. A button at its end, such as
    /// one that stops it, when the part names an action.
    case progress(value: Double?, label: String, button: ViewButton? = nil)
    case image(ViewPicture)
    case gallery([ViewPicture])
    case video(ViewVideo)
    case keyValue([ViewPair])
    case table(columns: [String], rows: [[String]])
    case list([ViewItem])
    case button(label: String, action: ViewAction, tone: ViewTone)
    /// Fields, and a button that sends their values to `action` as its args.
    case form(action: String, submit: String, fields: [ViewField])
    case divider
    case empty(String)
    case log([String])

    /// The parts of a view: a list of parts, or one.
    public static func parts(_ v: JSON) -> [ViewPart] {
        switch v {
        case .array(let list): return list.compactMap(ViewPart.init)
        case .null: return []
        default: return ViewPart(v).map { [$0] } ?? []
        }
    }

    /// A part; nil for one this app doesn't know.
    public init?(_ v: JSON) {
        let children = { ViewPart.parts(v["children"]) }
        let words = v["text"].text
        let tone = ViewTone(v["tone"])
        switch v["type"].text {
        case "stack": self = .stack(children())
        case "row": self = .row(children())
        case "section": self = .section(title: v["title"].text, children: children())
        case "heading": self = .heading(words)
        case "text": self = .text(words, tone: tone, mono: v["mono"].bool ?? false)
        case "markdown": self = .markdown(words)
        case "badge": self = .badge(words, tone: tone)
        case "progress":
            let button = ViewAction(v).map { ViewButton(label: v["button"].text.isEmpty ? "Stop" : v["button"].text, action: $0) }
            self = .progress(value: v["value"].double.map { min(max($0, 0), 1) }, label: v["label"].text, button: button)
        case "image":
            guard let picture = ViewPicture(v) else { return nil }
            self = .image(picture)
        case "gallery": self = .gallery((v["images"].array ?? []).compactMap(ViewPicture.init))
        case "video":
            guard let video = ViewVideo(v) else { return nil }
            self = .video(video)
        case "keyvalue": self = .keyValue((v["items"].array ?? []).compactMap(ViewPair.init))
        case "table":
            self = .table(columns: (v["columns"].array ?? []).map(\.words),
                          rows: (v["rows"].array ?? []).compactMap { $0.array?.map(\.words) })
        case "list": self = .list((v["items"].array ?? []).compactMap(ViewItem.init))
        case "button":
            guard let action = ViewAction(v) else { return nil }
            self = .button(label: v["label"].text, action: action, tone: tone)
        case "form":
            guard let action = v["action"].string else { return nil }
            let submit = v["submit"].text
            self = .form(action: action, submit: submit.isEmpty ? "Send" : submit,
                         fields: (v["fields"].array ?? []).compactMap(ViewField.init))
        case "divider": self = .divider
        case "empty": self = .empty(words)
        case "log": self = .log((v["lines"].array ?? []).map(\.words))
        default: return nil
        }
    }

    /// Whether a view belongs in the conversation, not with its call's
    /// step: it shows pictures or a video, or has something to press.
    static func standsInChat(_ parts: [ViewPart]) -> Bool {
        parts.contains { part in
            switch part {
            case .stack(let c), .row(let c), .section(_, let c): standsInChat(c)
            case .image, .gallery, .video, .button, .form: true
            case .progress(_, _, let button): button != nil
            default: false
            }
        }
    }

    /// The videos in these parts, in order, nested ones too.
    public static func videos(_ parts: [ViewPart]) -> [ViewVideo] {
        parts.flatMap { part -> [ViewVideo] in
            switch part {
            case .stack(let c), .row(let c), .section(_, let c): return videos(c)
            case .video(let v): return [v]
            default: return []
            }
        }
    }
}

/// A part's colour, as the palette names its kinds.
public enum ViewTone: String, Equatable, Sendable {
    case plain, muted, good, bad, warning, accent

    init(_ v: JSON) {
        switch v.text {
        case "primary": self = .accent
        default: self = ViewTone(rawValue: v.text) ?? .plain
        }
    }
}

/// A button that belongs to another part, such as a progress bar's Stop.
public struct ViewButton: Equatable, Sendable {
    public var label: String
    public var action: ViewAction

    public init(label: String, action: ViewAction) {
        self.label = label
        self.action = action
    }
}

/// What pressing a part does: the plugin's action `name` with `args`, or
/// one of Harlo's own (`harlo.copy`, `harlo.open`, `harlo.insert`).
public struct ViewAction: Equatable, Sendable {
    public var name: String
    public var args: JSON

    public init(name: String, args: JSON = .null) {
        self.name = name
        self.args = args
    }

    init?(_ part: JSON) {
        guard let name = part["action"].string, !name.isEmpty else { return nil }
        self.init(name: name, args: part["args"])
    }

    /// One of Harlo's own, done on the phone.
    public var isBuiltIn: Bool { name.hasPrefix("harlo.") }

    /// The words or address a built-in action is given: its args, or their
    /// `text`, `url` or `path`.
    public var subject: String {
        if let s = args.string { return s }
        for key in ["text", "url", "path"] where !args[key].text.isEmpty { return args[key].text }
        return args.words
    }
}

/// A picture in a view: a file on the computer, an address, or a `data:`
/// URL; what it shows, for those who can't see it; and what a tap does.
public struct ViewPicture: Equatable, Sendable {
    public var src: String
    public var alt: String
    public var action: ViewAction?

    init?(_ v: JSON) {
        guard let src = v["src"].string, !src.isEmpty else { return nil }
        self.src = src
        alt = v["alt"].text
        action = ViewAction(v)
    }

    /// The picture's bytes when it carries them itself (a `data:` URL).
    public var inline: Data? { ViewPicture.dataURL(src) }

    /// The bytes of a base64 `data:` URL.
    static func dataURL(_ src: String) -> Data? {
        guard src.hasPrefix("data:"), let comma = src.firstIndex(of: ","),
              src[..<comma].hasSuffix(";base64") else { return nil }
        return Data(base64Encoded: String(src[src.index(after: comma)...]))
    }
}

/// A video in a view, with how it starts.
public struct ViewVideo: Equatable, Sendable {
    public var src: String
    public var caption: String
    public var autoplay: Bool
    public var looping: Bool
    public var muted: Bool

    init?(_ v: JSON) {
        guard let src = v["src"].string, !src.isEmpty else { return nil }
        self.src = src
        caption = v["caption"].text
        autoplay = v["autoplay"].bool ?? false
        looping = v["loop"].bool ?? false
        // (Playing by itself, it starts without sound.)
        muted = (v["muted"].bool ?? false) || autoplay
    }
}

/// A name and its value, in a key-value part.
public struct ViewPair: Equatable, Sendable {
    public var key: String
    public var value: String
    public var tone: ViewTone

    init?(_ v: JSON) {
        guard !v["key"].isNull else { return nil }
        key = v["key"].words
        value = v["value"].words
        tone = ViewTone(v["tone"])
    }
}

/// An item of a list part.
public struct ViewItem: Equatable, Sendable {
    public var text: String
    public var detail: String
    public var badge: String
    public var tone: ViewTone
    public var action: ViewAction?

    init?(_ v: JSON) {
        guard !v["text"].isNull else { return nil }
        text = v["text"].words
        detail = v["detail"].text
        badge = v["badge"].text
        tone = ViewTone(v["tone"])
        action = ViewAction(v)
    }
}

/// A field of a form part.
public struct ViewField: Equatable, Sendable {
    public enum Kind: String, Equatable, Sendable { case text, number, select, toggle, slider }

    public var key: String
    public var label: String
    public var kind: Kind
    /// Its choices: the value sent, and the words shown.
    public var options: [(value: String, label: String)]
    public var value: JSON
    public var min: Double
    public var max: Double
    public var step: Double
    public var placeholder: String

    init?(_ v: JSON) {
        guard let key = v["key"].string, !key.isEmpty else { return nil }
        self.key = key
        let label = v["label"].text
        self.label = label.isEmpty ? key : label
        kind = Kind(rawValue: v["type"].text) ?? .text
        options = (v["options"].array ?? []).compactMap { o in
            if let s = o.string { return (s, s) }
            guard !o["value"].isNull else { return nil }
            let value = o["value"].words
            let label = o["label"].text
            return (value, label.isEmpty ? value : label)
        }
        value = v["value"]
        min = v["min"].double ?? 0
        max = v["max"].double ?? 100
        step = v["step"].double ?? 1
        placeholder = v["placeholder"].text
    }

    public static func == (a: ViewField, b: ViewField) -> Bool {
        a.key == b.key && a.label == b.label && a.kind == b.kind && a.value == b.value
            && a.options.map(\.value) == b.options.map(\.value) && a.options.map(\.label) == b.options.map(\.label)
            && a.min == b.min && a.max == b.max && a.step == b.step && a.placeholder == b.placeholder
    }

    /// The value it starts with: its own, or the first choice, the least,
    /// off or nothing.
    public var start: JSON {
        if !value.isNull { return value }
        switch kind {
        case .select: return options.first.map { .string($0.value) } ?? ""
        case .slider, .number: return .double(min)
        case .toggle: return false
        case .text: return ""
        }
    }
}

/// A view a plugin drew for a tool call, under its row.
public struct CallView: Equatable, Sendable, Identifiable {
    public var plugin: String
    public var parts: [ViewPart]
    /// Its place among its row's views.
    public var id: Int

    init?(_ v: JSON, at: Int) {
        guard let plugin = v["plugin"].string, !plugin.isEmpty else { return nil }
        self.plugin = plugin
        parts = ViewPart.parts(v["view"])
        id = at
        if parts.isEmpty { return nil }
    }

    /// The views of a row: its `views`.
    static func all(_ v: JSON) -> [CallView] {
        (v.array ?? []).enumerated().compactMap { CallView($1, at: $0) }
    }
}

/// A panel a plugin in use offers, which draws a view for the session's
/// folder.
public struct PluginPanel: Equatable, Sendable, Identifiable, Hashable {
    public var plugin: String
    public var name: String
    public var title: String
    /// Its icon, by its Lucide name ("" none).
    public var icon: String
    /// Seconds between drawings while it's open (0: only when asked).
    public var refresh: Int

    public var id: String { plugin + "/" + name }

    public init(plugin: String, name: String, title: String, icon: String = "", refresh: Int = 0) {
        self.plugin = plugin
        self.name = name
        self.title = title
        self.icon = icon
        self.refresh = refresh
    }

    init?(_ v: JSON) {
        guard let plugin = v["plugin"].string, let name = v["name"].string else { return nil }
        let title = v["title"].text
        self.init(plugin: plugin, name: name, title: title.isEmpty ? name : title,
                  icon: v["icon"].text, refresh: Int(v["refresh"].int ?? 0))
    }
}

/// Some of a video's bytes, as Harlo on the computer sends them a piece at
/// a time.
public struct MediaPiece: Equatable, Sendable {
    public var data: Data
    /// Where these bytes start.
    public var from: Int64
    /// How many bytes it has in all (nil: Harlo doesn't know).
    public var total: Int64?
    /// Its media type ("" unknown).
    public var type: String
}

/// Where a video comes from: a plugin's view, or a file in the session's
/// folder.
public enum MediaSource: Equatable, Sendable, Hashable {
    case plugin(String, src: String)
    case file(String)

    var request: JSON {
        switch self {
        case .plugin(let plugin, let src): return ["plugin": .string(plugin), "src": .string(src)]
        case .file(let path): return ["path": .string(path)]
        }
    }

    /// The file's name, as a video's cache keeps its kind.
    public var name: String {
        switch self {
        case .plugin(_, let src): return (src as NSString).lastPathComponent
        case .file(let path): return (path as NSString).lastPathComponent
        }
    }
}

extension JSON {
    /// A string, number or boolean as words ("" for anything else).
    public var words: String {
        switch self {
        case .string(let s): return s
        case .int(let i): return String(i)
        case .double(let d): return d.rounded() == d && abs(d) < 1e15 ? String(Int64(d)) : String(d)
        case .bool(let b): return b ? "true" : "false"
        default: return ""
        }
    }
}
