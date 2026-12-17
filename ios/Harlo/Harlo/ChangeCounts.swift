import HarloKit
import SwiftUI

/// Lines added and removed, in the diff's colours ("+21 −2").
struct ChangeCounts: View {
    @Environment(\.palette) private var p
    let added: Int
    let removed: Int

    var body: some View {
        HStack(spacing: 5) {
            if added > 0 || removed == 0 {
                Text("+\(added)").foregroundStyle(Color(p.token(9) ?? p.success))
            }
            if removed > 0 {
                Text("−\(removed)").foregroundStyle(Color(p.token(10) ?? p.error))
            }
        }
        .scaledFont(14)
        .monospacedDigit()
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(added) added, \(removed) removed")
    }
}
