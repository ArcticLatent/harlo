import HarloKit
import SwiftUI
import UIKit

extension View {
    func screen(sidebar: Bool = false) -> some View { modifier(Screen(sidebar: sidebar)) }

    /// A text field in a card: the page's colour (not the system's, which
    /// is black in dark mode) inside a hairline.
    func answerField(_ p: Palette) -> some View {
        textFieldStyle(.plain)
            .padding(.horizontal, 10)
            .padding(.vertical, 10)
            .frame(minHeight: 44)
            .background { RoundedRectangle(cornerRadius: Corner.small).fill(Color(p.background)) }
            .overlay { RoundedRectangle(cornerRadius: Corner.small).strokeBorder(Color(p.border), lineWidth: 1) }
    }

    /// A card: the theme's raised surface with a hairline.
    func card(_ p: Palette, radius: CGFloat = Corner.card, fill: RGBA? = nil) -> some View {
        background { RoundedRectangle(cornerRadius: radius).fill(Color(fill ?? p.raised)) }
            .overlay { RoundedRectangle(cornerRadius: radius).strokeBorder(Color(p.hairline), lineWidth: 1) }
    }
}

extension View {
    /// A question's choice: a row on the sidebar's colour (the accent's
    /// tint when picked), a finger's height.
    func choice(_ p: Palette, on: Bool = false) -> some View {
        padding(.horizontal, 12)
            .padding(.vertical, 8)
            .frame(minHeight: 44)
            .background { RoundedRectangle(cornerRadius: Corner.small).fill(Color(on ? p.active : p.sidebar)) }
            .contentShape(RoundedRectangle(cornerRadius: Corner.small))
    }

    /// An answer's button: filled with the accent, or outlined.
    func answerButton(_ p: Palette, filled: Bool = false) -> some View {
        scaledFont(16, filled ? .semibold : .medium)
            .lineLimit(1)
            .minimumScaleFactor(0.8)
            .frame(maxWidth: .infinity)
            .frame(minHeight: 46)
            .foregroundStyle(Color(filled ? p.onPrimary : p.strong))
            .background { RoundedRectangle(cornerRadius: Corner.card).fill(Color(filled ? p.primary : p.card)) }
            .overlay { RoundedRectangle(cornerRadius: Corner.card).strokeBorder(Color(filled ? p.primary : p.border), lineWidth: 1) }
            .contentShape(RoundedRectangle(cornerRadius: Corner.card))
    }
}
