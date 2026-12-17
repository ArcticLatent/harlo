/// One line of what an edit changed.
public struct ChangedLine: Equatable, Sendable {
    public enum Kind: Equatable, Sendable {
        case kept, added, removed
        /// Lines left out between two changed places.
        case gap
    }

    public var kind: Kind
    /// Its number in the file as it became, or for a removed line as it
    /// was (nil: not known).
    public var number: Int?
    public var text: String

    public init(_ kind: Kind, _ number: Int? = nil, _ text: String = "") {
        self.kind = kind
        self.number = number
        self.text = text
    }
}
