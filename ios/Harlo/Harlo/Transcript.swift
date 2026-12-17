import HarloKit
import SwiftUI
import UIKit

/// The transcript's measures.
enum Transcript {
    /// Harlo's mark on its message to the agent.
    static let tile: CGFloat = 28
    /// The icon at the start of a line.
    static let mark: CGFloat = 18
    /// The room at the sides inside a turn's box.
    static let inset: CGFloat = 14
    /// A step's line that nothing is under: it isn't pressed, so it may be
    /// lower than a finger.
    static let line: CGFloat = 36
    /// A finger's height: the least something pressed may have.
    static let touch: CGFloat = 44
}
