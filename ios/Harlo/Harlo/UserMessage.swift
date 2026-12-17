import HarloKit
import SwiftUI
import UIKit

/// Your message: a bubble at the right, as wide as its words, with what
/// came with it over them.
struct UserMessage: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    let row: Row

    var body: some View {
        // What came with it: photos (as pictures, from a harlo that sends
        // them; else by name) and files, and tags ("1 image").
        let pictures = model.showsPictures ? row.images : []
        let files = row.title.split(separator: "\n").map(String.init).filter { !$0.isEmpty && (pictures.isEmpty || !Self.isPhoto($0)) }
        VStack(alignment: .trailing, spacing: 8) {
            if !pictures.isEmpty {
                PictureStrip(paths: pictures, trailing: true)
            }
            if !files.isEmpty || !row.subtitle.isEmpty {
                Flow(spacing: 6, trailing: true) {
                    ForEach(files, id: \.self) { attachment($0) }
                    if !row.subtitle.isEmpty {
                        Text(row.subtitle)
                            .scaledFont(12.5, .medium)
                            .foregroundStyle(Color(p.muted))
                    }
                }
            }
            if !row.text.isEmpty {
                Text(row.text)
                    .scaledFont(16.5)
                    .foregroundStyle(Color(p.foreground))
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .padding(.horizontal, 15)
                    .padding(.vertical, 10)
                    .background(Color(p.message), in: .rect(cornerRadius: Corner.bubble))
            }
        }
        // (Room at the left, so it's seen to be yours.)
        .padding(.leading, 44)
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.top, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("You")
    }

    /// An attachment: a photo (as the phone names them, or an image file)
    /// or a file, by its name.
    static func isPhoto(_ path: String) -> Bool {
        let name = path.split(separator: "/").last.map(String.init) ?? path
        return name.hasPrefix("Photo ") || PictureNames.isPicture(name)
    }

    func attachment(_ path: String) -> some View {
        let name = path.split(separator: "/").last.map(String.init) ?? path
        let photo = Self.isPhoto(path)
        return HStack(spacing: 5) {
            Image(systemName: photo ? "photo" : "doc").scaledFont(12, .semibold)
            Text(name).scaledFont(13, .medium).lineLimit(1).truncationMode(.middle)
        }
        .padding(.horizontal, 9)
        .frame(minHeight: 26)
        .background { RoundedRectangle(cornerRadius: Corner.small).fill(Color(p.message)) }
    }
}
