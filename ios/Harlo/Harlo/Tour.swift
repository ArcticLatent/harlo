import HarloKit
import SwiftUI
import UIKit

/// Screenshots without a Mac: launched with `-tour` (CI does, in the iOS
/// simulator), the app shows each screen with sample content, in dark and
/// light, and saves a picture of each to Documents/tour (then `done`).
/// `-tour-theme <JSON>` dresses it in a theme as a desktop sends it (the
/// website's pictures: ios/fixtures/site-theme.json); else Harlo's own.
enum Tour {
    static let enabled = ProcessInfo.processInfo.arguments.contains("-tour")

    static var theme: Theme? {
        let args = ProcessInfo.processInfo.arguments
        guard let at = args.firstIndex(of: "-tour-theme"), at + 1 < args.count,
              let v = try? JSON.parse(args[at + 1]) else { return nil }
        return Theme(v)
    }

    enum Step: String, CaseIterable {
        case splash, pair, demo, widget, dashboard, session, approval, newSession, approvals, models, changes, diff, file, branches, activity, settings
        case chatTurns, chatFiles, chatSteps, chatDecisions, chatPictures

        /// The sample conversation it shows.
        var chat: SampleChat? {
            switch self {
            case .chatTurns: .turns
            case .chatFiles: .files
            case .chatSteps: .steps
            case .chatDecisions: .decisions
            case .chatPictures: .pictures
            default: nil
            }
        }
    }

    /// The steps to picture: all, or those `-tour-only` names (`chatTurns,session`).
    static var steps: [Step] {
        let args = ProcessInfo.processInfo.arguments
        guard let at = args.firstIndex(of: "-tour-only"), at + 1 < args.count else { return Step.allCases }
        return args[at + 1].split(separator: ",").compactMap { Step(rawValue: String($0)) }
    }

    /// A picture for the samples: a sky over water.
    @MainActor
    static func picture(sky: UIColor, water: UIColor, size: CGSize) -> Picture {
        let image = UIGraphicsImageRenderer(size: size).image { context in
            sky.setFill()
            context.fill(CGRect(origin: .zero, size: size))
            UIColor.white.withAlphaComponent(0.85).setFill()
            let sun = size.height * 0.16
            context.cgContext.fillEllipse(in: CGRect(x: size.width * 0.62, y: size.height * 0.34, width: sun, height: sun))
            water.setFill()
            context.fill(CGRect(x: 0, y: size.height * 0.62, width: size.width, height: size.height * 0.38))
        }
        return Picture(data: image.pngData() ?? Data(), type: "image/png", width: size.width, height: size.height)
    }

    static var folder: URL {
        FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0].appendingPathComponent("tour")
    }

    /// The app's window as it looks now.
    @MainActor
    static func snapshot(_ name: String) {
        guard let window = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).flatMap(\.windows).first(where: \.isKeyWindow)
        else { return }
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
        }
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try? image.pngData()?.write(to: folder.appendingPathComponent(name + ".png"))
    }

    @MainActor
    static func setStyle(_ style: UIUserInterfaceStyle) {
        for scene in UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }) {
            for w in scene.windows { w.overrideUserInterfaceStyle = style }
        }
    }
}
