import SwiftUI

/// A worktree's changes: stage, read the diff, commit, pull and push.
struct CodeView: View {
    @Environment(AppModel.self) private var model
    @State private var trees: [Worktree] = []
    @State private var tree = ""
    @State private var changes: [Change] = []
    @State private var message = ""
    @State private var error: String?
    @State private var note: String?

    var body: some View {
        NavigationStack {
            List {
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
                if let note {
                    Text(note).font(.caption.monospaced()).foregroundStyle(.secondary)
                }
                Section("Worktree") {
                    Picker("Branch", selection: $tree) {
                        ForEach(trees) { t in
                            Text(t.dirty > 0 ? "\(t.label)  ·  \(t.dirty)" : t.label).tag(t.path)
                        }
                    }
                }
                Section("Staged") { rows(changes.filter(\.staged)) }
                Section("Changes") { rows(changes.filter(\.unstaged)) }
                Section("Commit") {
                    TextField("Message", text: $message, axis: .vertical)
                    Button("Commit staged") { Task { await commit() } }
                        .buttonStyle(.glassProminent)
                        .disabled(message.trimmingCharacters(in: .whitespaces).isEmpty || !changes.contains(where: \.staged))
                }
            }
            .navigationTitle("Code")
            .navigationDestination(for: Change.self) { ChangeDiffView(change: $0, tree: tree) }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { RepoMenu() }
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button("Pull", systemImage: "arrow.down") { Task { await sync("/api/pull") } }
                    Button("Push", systemImage: "arrow.up") { Task { await sync("/api/push") } }
                }
            }
            .refreshable { await loadChanges() }
            .task(id: model.repo) { await loadTrees() }
            .onChange(of: tree) { Task { await loadChanges() } }
        }
    }

    @ViewBuilder
    private func rows(_ list: [Change]) -> some View {
        if list.isEmpty {
            Text("Nothing").foregroundStyle(.tertiary)
        }
        ForEach(list) { change in
            NavigationLink(value: change) {
                HStack {
                    Text(change.code.trimmingCharacters(in: .whitespaces))
                        .font(.caption.monospaced().weight(.bold))
                        .foregroundStyle(change.code.contains("D") ? .red : change.code.contains("?") ? .green : Theme.accent)
                        .frame(width: 22)
                    Text(change.path).font(.callout.monospaced()).lineLimit(1).truncationMode(.head)
                }
            }
            .swipeActions {
                if change.staged {
                    Button("Unstage") { Task { await stage(change, on: false) } }.tint(.gray)
                } else {
                    Button("Stage") { Task { await stage(change, on: true) } }.tint(.green)
                }
            }
        }
    }

    private var params: [String: String] { ["repo": model.repo, "tree": tree] }

    private func loadTrees() async {
        guard !model.repo.isEmpty else { return }
        do {
            trees = try await model.lumo.get("/api/worktrees", ["repo": model.repo])
            if !trees.contains(where: { $0.path == tree }) { tree = trees.first?.path ?? model.repo }
            await loadChanges()
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func loadChanges() async {
        guard !model.repo.isEmpty, !tree.isEmpty else { return }
        do {
            changes = try await model.lumo.get("/api/changes", params)
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func stage(_ change: Change, on: Bool) async {
        await act { try await model.lumo.run(on ? "/api/stage" : "/api/unstage", params.merging(["path": change.path]) { $1 }) }
    }

    private func commit() async {
        let text = message
        await act {
            try await model.lumo.run("/api/commit", params.merging(["message": text]) { $1 })
            message = ""
        }
    }

    private func sync(_ path: String) async {
        await act {
            let out: Output = try await model.lumo.post(path, params)
            note = out.output.isEmpty ? "Done" : out.output
        }
    }

    private func act(_ work: () async throws -> Void) async {
        do {
            try await work()
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
        await loadChanges()
    }
}

struct ChangeDiffView: View {
    @Environment(AppModel.self) private var model
    let change: Change
    let tree: String

    var body: some View {
        Loader(key: change.path) {
            let p: Patch = try await model.lumo.get("/api/diff", ["repo": model.repo, "tree": tree, "path": change.path])
            return p.patch
        } content: { patch, _ in
            DiffText(lines: patch.components(separatedBy: "\n"))
        }
        .navigationTitle((change.path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
    }
}
