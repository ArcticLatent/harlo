import HarloKit
import SwiftUI

/// The files the session's repository has changed, read-only, each with
/// its diff: the ones this session edited, or all that aren't committed.
struct ChangesView: View {
    @Environment(HarloModel.self) private var model
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    @State private var changes: Changes?
    @State private var loading = true
    /// Only the files this session edited (when it edited any still changed).
    @State private var mine = true

    /// The paths the session's edits named.
    var edited: Set<String> {
        Set((model.session?.rows ?? []).filter { $0.kind == "tool" && !$0.diff.isEmpty && !$0.subtitle.isEmpty }.map(\.subtitle))
    }

    /// The repository's changed files this session edited (its edits name
    /// them from the session's folder, or in full).
    func sessionFiles(_ files: [Changes.File]) -> [Changes.File] {
        let paths = edited
        return files.filter { f in paths.contains { $0 == f.path || $0.hasSuffix("/" + f.path) || f.path.hasSuffix("/" + $0) } }
    }

    func row(_ f: Changes.File) -> some View {
        NavigationLink {
            DiffView(file: f) { dismiss() }
        } label: {
            FileRow(file: f)
        }
        .listRowBackground(Color(p.background))
        .listRowSeparatorTint(Color(p.hairline))
    }

    var body: some View {
        NavigationStack {
            List {
                if let c = changes, !c.repos.isEmpty {
                    // A folder of repositories: one section each.
                    ForEach(c.repos.filter { $0.changes > 0 }) { repo in
                        Section {
                            ForEach(c.files(in: repo)) { f in row(f) }
                        } header: {
                            HStack(spacing: 6) {
                                Image(systemName: "shippingbox")
                                Text(repo.name)
                                Text(repo.branch).foregroundStyle(Color(p.muted))
                                if repo.ahead > 0 { Text("↑\(repo.ahead)") }
                                Spacer()
                                Text(repo.changes == 1 ? "1 file" : "\(repo.changes) files")
                            }
                            .font(Style.mono(11.5, .semibold))
                            .foregroundStyle(Color(p.muted))
                            .textCase(nil)
                        }
                    }
                    let clean = c.repos.filter { $0.changes == 0 }
                    if !clean.isEmpty {
                        Section {
                        } footer: {
                            Text((clean.count == 1 ? "1 more repository" : "\(clean.count) more repositories") + " without changes: " + clean.map(\.name).joined(separator: ", "))
                        }
                    }
                } else if let c = changes {
                    let own = sessionFiles(c.files)
                    let shown = mine && !own.isEmpty ? own : c.files
                    if !own.isEmpty {
                        Picker("Files", selection: $mine) {
                            Text("This session \(own.count)").tag(true)
                            Text("Uncommitted \(c.files.count)").tag(false)
                        }
                        .pickerStyle(.segmented)
                        .listRowBackground(Color.clear)
                        .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    }
                    Section {
                        ForEach(shown) { f in row(f) }
                    } header: {
                        HStack(spacing: 6) {
                            Image(systemName: "arrow.triangle.branch")
                            Text(c.branch.isEmpty ? "detached" : c.branch)
                            if c.ahead > 0 { Text("↑\(c.ahead)") }
                            if c.behind > 0 { Text("↓\(c.behind)") }
                            Spacer()
                            Text(shown.count == 1 ? "1 file" : "\(shown.count) files")
                        }
                        .font(Style.mono(11.5, .semibold))
                        .foregroundStyle(Color(p.muted))
                        .textCase(nil)
                    }
                }
            }
            .overlay {
                if loading {
                    ProgressView()
                } else if changes == nil {
                    ContentUnavailableView("No repository", systemImage: "folder.badge.questionmark",
                                           description: Text("This session's folder isn't a git repository."))
                } else if changes?.files.isEmpty == true {
                    ContentUnavailableView("No changes", systemImage: "checkmark.circle",
                                           description: Text("Nothing has changed since the last commit."))
                }
            }
            .refreshable { await load() }
            .screen()
            .navigationTitle("Changes")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() } }
                ToolbarItem(placement: .primaryAction) {
                    Button("Refresh", systemImage: "arrow.clockwise") { Task { await load() } }
                }
            }
        }
        .task { await load() }
    }

    func load() async {
        let c = await model.changes()
        // (No repository: the alert said why; the list says it too.)
        if c == nil { model.alert = nil }
        changes = c
        loading = false
    }
}
