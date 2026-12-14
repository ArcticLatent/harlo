import HarloKit
import SwiftUI

/// The addresses Harlo on your computer is tried at (the last one that
/// worked first), and one more from its QR code.
struct AddressesView: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    /// The QR scanner (Settings shows it).
    @Binding var scanning: Bool

    var body: some View {
        Form {
            if let host = model.host {
                Section {
                    ForEach(host.endpoints, id: \.self) { url in
                        HStack {
                            Text(Style.endpointLabel(url))
                            Spacer()
                            if url == host.lastEndpoint {
                                Image(systemName: "checkmark")
                                    .foregroundStyle(Color(p.primary))
                                    .accessibilityLabel("Last used")
                            }
                        }
                    }
                    Button("Add an address…") { scanning = true }
                } footer: {
                    Text("Harlo is tried at each, the last one that worked first. To reach it away from home, scan its QR code again after turning on Reach Harlo from anywhere in its Settings → Phone.")
                }
                .listRowBackground(Color(p.background))
                .listRowSeparatorTint(Color(p.hairline))
            }
        }
        .screen()
        .navigationTitle("Addresses")
        .navigationBarTitleDisplayMode(.inline)
        .toolbarVisibility(.visible, for: .navigationBar)
    }
}
