import HarloKit
import SwiftUI

extension View {
    /// A composer button's square: the page's colour in a hairline, its
    /// glyph in the body's; lit (a setting that lets more through), the
    /// accent's tint.
    func toolButton(_ p: Palette, size: CGFloat = 34, lit: Bool = false) -> some View {
        font(.system(size: 15, weight: .medium))
            .frame(width: size, height: size)
            .background { RoundedRectangle(cornerRadius: Corner.tool).fill(Color(lit ? p.active : p.background)) }
            .overlay {
                RoundedRectangle(cornerRadius: Corner.tool)
                    .strokeBorder(Color(lit ? p.primary.mix(p.background, 0.45) : p.border), lineWidth: 1)
            }
            .foregroundStyle(Color(lit ? p.primary : p.foreground))
            .contentShape(RoundedRectangle(cornerRadius: Corner.tool))
    }
}
