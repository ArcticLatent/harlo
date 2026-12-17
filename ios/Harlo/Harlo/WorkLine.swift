import HarloKit
import SwiftUI

/// The hairline between the parts of a turn's box.
struct WorkLine: View {
    @Environment(\.palette) private var p

    var body: some View {
        Rectangle().fill(Color(p.hairline)).frame(height: 1)
    }
}
