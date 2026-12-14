import Foundation

/// A project picked for a new session elsewhere (a project's + in the
/// Sessions list): by its name and the machine it's on ("" harlo's
/// computer), which the New Session tab finds among its projects.
struct ProjectPick: Equatable {
    var name: String
    var host: String
}
