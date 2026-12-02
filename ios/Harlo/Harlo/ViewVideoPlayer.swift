import AVKit
import Combine
import HarloKit
import SwiftUI

/// A video in a plugin's view: fetched from the computer a piece at a time
/// (at once when it plays by itself, else when its play button is
/// tapped), then played by the phone's own player, which decodes on its
/// hardware. Its caption under it.
struct ViewVideoPlayer: View {
    @Environment(\.palette) private var p
    @Environment(\.viewPlugin) private var plugin
    let video: ViewVideo

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            // (A panel drawn again may put another video where this one was:
            // that one gets its own player.)
            VideoScreen(source: .plugin(plugin, src: video.src), autoplay: video.autoplay,
                        looping: video.looping, muted: video.muted, label: video.caption)
                .id(video.src)
            if !video.caption.isEmpty {
                Text(video.caption)
                    .scaledFont(13)
                    .foregroundStyle(Color(p.muted))
            }
        }
    }
}

/// A video file of the session's folder, opened on its own.
struct VideoSheet: View {
    @Environment(\.dismiss) private var dismiss
    let source: MediaSource
    let title: String

    var body: some View {
        NavigationStack {
            VideoScreen(source: source, autoplay: true, looping: false, muted: false, label: title)
                .padding(16)
                .frame(maxHeight: .infinity, alignment: .top)
                .screen()
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                }
        }
    }
}

/// A video from the computer and its player, in its own shape.
struct VideoScreen: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    let source: MediaSource
    let autoplay: Bool
    let looping: Bool
    let muted: Bool
    let label: String
    @State private var player: AVPlayer?
    /// Fetching it: how far it's come, from 0 to 1 (nil: not fetching).
    @State private var fetched: Double?
    @State private var why = ""
    /// Its height over its width (16:9 until it's known).
    @State private var aspect: CGFloat = 9.0 / 16.0

    var body: some View {
        ZStack {
            Rectangle().fill(Color.black)
            if let player {
                VideoPlayer(player: player)
                    .onReceive(NotificationCenter.default.publisher(for: AVPlayerItem.didPlayToEndTimeNotification, object: player.currentItem)) { _ in
                        guard looping else { return }
                        player.seek(to: .zero)
                        player.play()
                    }
            } else if !why.isEmpty {
                Label(why, systemImage: "film")
                    .scaledFont(14)
                    .foregroundStyle(.white.opacity(0.8))
                    .multilineTextAlignment(.center)
                    .padding(16)
            } else if let fetched {
                VStack(spacing: 8) {
                    ProgressView(value: fetched)
                        .tint(.white)
                        .frame(maxWidth: 180)
                    Text("Getting the video from your computer…")
                        .scaledFont(13)
                        .foregroundStyle(.white.opacity(0.8))
                }
            } else {
                Button {
                    Task { await load() }
                } label: {
                    Image(systemName: "play.fill")
                        .font(.system(size: 22, weight: .semibold))
                        .foregroundStyle(Color(p.background))
                        .frame(width: 56, height: 56)
                        .background(Circle().fill(Color(p.primary)))
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Play " + (label.isEmpty ? "the video" : label))
            }
        }
        .aspectRatio(1 / aspect, contentMode: .fit)
        .frame(maxWidth: .infinity)
        .clipShape(RoundedRectangle(cornerRadius: Corner.small, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pluginVideo")
        .task(id: source) {
            if autoplay { await load() }
        }
        .onDisappear { player?.pause() }
    }

    /// Fetches the video (unless the phone has it already), and plays it.
    func load() async {
        guard player == nil, fetched == nil else { return }
        fetched = 0
        do {
            let file = try await model.video(source) { fetched = $0 }
            let asset = AVURLAsset(url: file)
            // Its shape as it's shown: a phone's upright video is turned.
            if let track = try? await asset.loadTracks(withMediaType: .video).first,
               let shape = try? await track.load(.naturalSize, .preferredTransform)
            {
                let shown = shape.0.applying(shape.1)
                if abs(shown.width) > 0 { aspect = abs(shown.height) / abs(shown.width) }
            }
            let item = AVPlayerItem(asset: asset)
            let made = AVPlayer(playerItem: item)
            made.isMuted = muted
            player = made
            made.play()
        } catch is CancellationError {
            fetched = nil
        } catch {
            why = HarloModel.describe(error)
        }
    }
}
