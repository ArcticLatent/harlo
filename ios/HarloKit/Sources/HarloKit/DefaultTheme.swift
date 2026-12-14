import Foundation

/// Harlo's own theme, Harlo Dark and Harlo Light (the desktop's default,
/// crates/harlo-core/themes/native), until Harlo sends the one chosen there.
extension Theme {
    public static let standard: Theme = {
        do {
            guard let theme = Theme(try JSON.parse(##"{"dark":{"chat":{"divider":"#343840","userMessageBackground":"#26292f"},"markdown":{"inlineCode":"#a6dab4","inlineCodeBackground":"#15171b","link":"#a7c5ea"},"primary":{"base":"#ccc0fc"},"status":{"error":"#f0a8b0","info":"#a7c5ea","success":"#a6dab4","warning":"#f3cc85"},"surface":{"background":"#191b20","elevated":"#26292f","foreground":"#d4d7df","muted":"#15171b","mutedForeground":"#a4aab8","subtle":"#15171b"},"syntax":{"base":{"background":"#15171b","comment":"#979eac","function":"#a7c5ea","keyword":"#ccc0fc","number":"#efb893","operator":"#d4d7df","string":"#a6dab4","type":"#f3cc85","variable":"#f0a8b0"},"highlights":{"diffAdded":"#a6dab4","diffModified":"#f3cc85","diffRemoved":"#f0a8b0"}}},"family":"harlo","light":{"chat":{"divider":"#d9d6e1","userMessageBackground":"#ffffff"},"markdown":{"inlineCode":"#296447","inlineCodeBackground":"#f1f0f5","link":"#325f8c"},"primary":{"base":"#65479c"},"status":{"error":"#9b4151","info":"#325f8c","success":"#296447","warning":"#805518"},"surface":{"background":"#fbfafd","elevated":"#ffffff","foreground":"#423d4f","muted":"#f1f0f5","mutedForeground":"#5d586b","subtle":"#f1f0f5"},"syntax":{"base":{"background":"#f1f0f5","comment":"#696375","function":"#325f8c","keyword":"#65479c","number":"#8b492a","operator":"#423d4f","string":"#296447","type":"#805518","variable":"#9b4151"},"highlights":{"diffAdded":"#296447","diffModified":"#805518","diffRemoved":"#9b4151"}}},"mode":"system"}"##)) else { fatalError("Harlo's own theme reads as a theme") }
            return theme
        } catch { fatalError("Harlo's own theme is valid JSON: \(error)") }
    }()
}
