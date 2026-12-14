import SwiftUI

/// "Good evening, Robin", over New Session's title.
struct Greeting: View {
    @Environment(\.palette) private var p
    /// Your name, for the greeting (Settings).
    @AppStorage("yourName") private var name = ""

    var body: some View {
        let first = name.trimmingCharacters(in: .whitespaces)
        Text(first.isEmpty ? Style.greeting() : "\(Style.greeting()), \(first)")
            .scaledFont(15)
            .foregroundStyle(Color(p.muted))
            .fixedSize(horizontal: false, vertical: true)
    }
}
