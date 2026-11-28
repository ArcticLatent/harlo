import Foundation

/// Harlo's own theme (the desktop's default, crates/harlo/src/theme.rs),
/// until Harlo sends the one chosen there.
extension Theme {
    public static let standard: Theme = {
        do {
            guard let theme = Theme(try JSON.parse(##"{"family":"harlo","mode":"system","dark":{"chat":{"divider":"#393244","userMessageBackground":"#2a2534"},"markdown":{"inlineCode":"#9ac7a7","inlineCodeBackground":"#2a2534","link":"#9cb9f0"},"primary":{"base":"#9cb9f0"},"status":{"error":"#e4a0a1","info":"#93c7c5","success":"#9ac7a7","warning":"#e6ca89"},"surface":{"background":"#201c29","elevated":"#2a2534","foreground":"#e2d8da","muted":"#1d1925","mutedForeground":"#b6a8bb","subtle":"#2a2534"},"syntax":{"base":{"background":"#2a2534","comment":"#9c8da6","function":"#9cb9f0","keyword":"#c9a6e6","number":"#e7b18d","operator":"#e2d8da","string":"#9ac7a7","type":"#e6ca89","variable":"#e4a0a1"},"highlights":{"diffAdded":"#9ac7a7","diffModified":"#e6ca89","diffRemoved":"#e4a0a1"}}},"light":{"chat":{"divider":"#e6d9d5","userMessageBackground":"#f2e9e0"},"markdown":{"inlineCode":"#296a45","inlineCodeBackground":"#f2e9e0","link":"#405b9d"},"primary":{"base":"#405b9d"},"status":{"error":"#9b4148","info":"#29635f","success":"#296a45","warning":"#77551a"},"surface":{"background":"#faf5ef","elevated":"#f2e9e0","foreground":"#3f3543","muted":"#fefdfc","mutedForeground":"#635667","subtle":"#f2e9e0"},"syntax":{"base":{"background":"#f2e9e0","comment":"#716373","function":"#405b9d","keyword":"#704a92","number":"#8b492a","operator":"#3f3543","string":"#296a45","type":"#77551a","variable":"#9b4148"},"highlights":{"diffAdded":"#296a45","diffModified":"#77551a","diffRemoved":"#9b4148"}}}}"##)) else { fatalError("harlo's own theme reads as a theme") }
            return theme
        } catch { fatalError("harlo's own theme is valid JSON: \(error)") }
    }()
}
