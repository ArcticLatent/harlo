import HarloKit
import SwiftUI
import UIKit

/// A picture in a plugin's view: square at `side`, or the view's width
/// (nil), fitted. A tap does its action, or opens it full screen.
struct ViewPictureTile: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    @Environment(\.viewAct) private var act
    @Environment(\.viewPlugin) private var plugin
    let picture: ViewPicture
    let side: CGFloat?
    @State private var image: UIImage?
    @State private var why = ""
    @State private var zoomed = false

    var body: some View {
        Button {
            if let action = picture.action {
                act?(action)
            } else if image != nil {
                zoomed = true
            }
        } label: {
            ZStack {
                Rectangle().fill(Color(p.codeBackground))
                if let image {
                    if side == nil {
                        Image(uiImage: image)
                            .resizable()
                            .interpolation(.high)
                            .scaledToFit()
                    } else {
                        Image(uiImage: image)
                            .resizable()
                            .interpolation(.high)
                            .scaledToFill()
                    }
                } else if !why.isEmpty {
                    VStack(spacing: 4) {
                        Image(systemName: "photo")
                            .font(.system(size: 18, weight: .medium))
                        Text("Can't show")
                            .font(.caption2.weight(.medium))
                    }
                    .foregroundStyle(Color(p.muted))
                } else {
                    ProgressView()
                }
            }
            .frame(width: side, height: side ?? height)
            .frame(maxWidth: side == nil ? CGFloat.infinity : nil)
            .clipShape(RoundedRectangle(cornerRadius: Corner.small, style: .continuous))
            .overlay { RoundedRectangle(cornerRadius: Corner.small, style: .continuous).strokeBorder(Color(p.hairline), lineWidth: 1) }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(picture.alt.isEmpty ? "Picture" : picture.alt)
        .accessibilityHint(why.isEmpty ? (picture.action == nil ? "Opens it" : "") : why)
        .task(id: picture.src) {
            if let data = picture.inline {
                image = UIImage(data: data)
            } else {
                let r = await model.viewPicture(picture.src, plugin: plugin, thumb: side != nil)
                image = r.picture.flatMap { UIImage(data: $0.data) }
                why = image == nil ? (r.why.isEmpty ? "Harlo couldn't read that picture." : r.why) : ""
            }
        }
        .fullScreenCover(isPresented: $zoomed) {
            if let image {
                ZoomedViewPicture(image: image, title: picture.alt)
                    .presentationBackground(.clear)
            }
        }
    }

    /// A wide picture's height: its own shape at the view's width, at most
    /// a tall phone picture's.
    var height: CGFloat? {
        guard side == nil else { return nil }
        guard let image, image.size.width > 0 else { return 180 }
        return min(420, 340 * image.size.height / image.size.width)
    }
}

/// A view's picture full screen: pinch or double-tap to zoom, swipe down
/// or Done to close.
struct ZoomedViewPicture: View {
    @Environment(\.dismiss) private var dismiss
    let image: UIImage
    let title: String
    @State private var pulled: CGFloat = 0
    @State private var bars = true

    var body: some View {
        ZStack(alignment: .top) {
            Color.black.opacity(1 - Double(pulled) * 0.7).ignoresSafeArea()
            ZoomableImage(image: image, pulled: $pulled, tapped: {
                withAnimation(.easeOut(duration: 0.15)) { bars.toggle() }
            }, close: { dismiss() })
            .ignoresSafeArea()
            if bars {
                HStack {
                    Text(title)
                        .lineLimit(1)
                        .foregroundStyle(.white)
                    Spacer()
                    Button("Done") { dismiss() }
                        .foregroundStyle(.white)
                        .fontWeight(.semibold)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .background(.black.opacity(0.4))
            }
        }
    }
}
