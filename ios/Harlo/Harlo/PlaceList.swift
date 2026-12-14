import HarloKit
import SwiftUI

/// Where a new session starts, as a list: this computer's projects and its
/// home folder, then each other machine's (connected first when picked).
struct PlaceList: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    let choices: NewSessionChoices
    @Binding var place: SessionPlace
    /// The machine being connected to.
    let connecting: String?

    var body: some View {
        let c = choices
        VStack(alignment: .leading, spacing: 8) {
            ForEach(c.machines, id: \.host) { m in
                Text(title(m.host))
                    .scaledFont(13.5, .semibold)
                    .foregroundStyle(Color(p.primary))
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, m.host.isEmpty ? 0 : 10)
                VStack(spacing: 2) {
                    ForEach(m.projects) { pr in
                        row(.project(pr.id), symbol: "folder", name: pr.name, path: pr.location)
                    }
                    if m.host.isEmpty || (c.machine(m.host) != nil && model.canConnect) {
                        let home = m.host.isEmpty ? "~" : c.machine(m.host)?.home ?? ""
                        row(.home(m.host), symbol: "house", name: "Home folder", path: home)
                    }
                }
                .padding(4)
                .card(p, radius: Corner.large, fill: p.panel)
            }
        }
        .disabled(connecting != nil)
    }

    /// A place: its glyph, its name and folder; the one picked is tinted
    /// and ticked (a spinner while its machine connects).
    func row(_ here: SessionPlace, symbol: String, name: String, path: String) -> some View {
        let picked = here == place
        return Button {
            place = here
        } label: {
            HStack(spacing: 12) {
                Image(systemName: symbol)
                    .scaledFont(15, .medium)
                    .foregroundStyle(Color(picked ? p.primary : p.muted))
                    .frame(width: 22)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(name)
                        .scaledFont(16, .semibold)
                        .foregroundStyle(Color(p.strong))
                        .lineLimit(1)
                    if !path.isEmpty {
                        Text(path)
                            .font(Style.mono(12))
                            .foregroundStyle(Color(p.muted))
                            .lineLimit(1)
                            .truncationMode(.head)
                    }
                }
                Spacer(minLength: 4)
                if picked && connecting != nil {
                    ProgressView().controlSize(.small)
                } else if picked {
                    Image(systemName: "checkmark")
                        .scaledFont(14, .semibold)
                        .foregroundStyle(Color(p.primary))
                }
            }
            .padding(.horizontal, 10)
            .frame(minHeight: 52)
            .background { RoundedRectangle(cornerRadius: Corner.card).fill(picked ? Color(p.active) : Color.clear) }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(path.isEmpty ? name : "\(name), \(path)")
        .accessibilityAddTraits(picked ? .isSelected : [])
    }

    /// A machine's heading.
    func title(_ host: String) -> String {
        if host.isEmpty { return "Project" }
        return choices.machine(host)?.connected == false ? "\(host) · connects first" : host
    }
}
