import SwiftUI

/// A worktree's changes: stage, read the diff, commit, pull and push.
struct CodeView: View {
    @Environment(\.accent) private var accent
    @Environment(AppModel.self) private var model
    @State private var trees: [Worktree] = []
    @State private var tree = ""
    @State private var changes: [Change] = []
    @State private var error: String?
    @State private var output: String?
    @State private var syncing = false

    private var current: Worktree? { trees.first { $0.path == tree } }
    private var staged: [Change] { changes.filter(\.staged) }
    private var unstaged: [Change] { changes.filter(\.unstaged) }

    var body: some View {
        Group {
            List {
                Section { branchCard }
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(Color.clear)
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
                if changes.isEmpty {
                    ContentUnavailableView("Working tree clean", systemImage: "checkmark.seal", description: Text("Nothing to commit on \(current?.label ?? "this branch")."))
                        .listRowBackground(Color.clear)
                }
                if !staged.isEmpty {
                    Section {
                        rows(staged)
                    } header: {
                        sectionHeader("Staged", count: staged.count, action: "Unstage all") { await stageAll(staged, on: false) }
                    }
                }
                if !unstaged.isEmpty {
                    Section {
                        rows(unstaged)
                    } header: {
                        sectionHeader("Changes", count: unstaged.count, action: "Stage all") { await stageAll(unstaged, on: true) }
                    }
                }
            }
            .canvas()
            .navigationTitle("Code")
            .navigationSubtitle(model.repoName)
            .navigationDestination(for: Change.self) { ChangeDiffView(change: $0, tree: tree) }
            .safeAreaInset(edge: .bottom) {
                if !staged.isEmpty {
                    Composer(placeholder: "Commit \(staged.count) staged file\(staged.count == 1 ? "" : "s")", symbol: "checkmark") { message in
                        Task { await act { try await model.lumo.run("/api/commit", params.merging(["message": message]) { $1 }) } }
                    }
                }
            }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    RepoMenu { Image(systemName: "folder") }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        Button("Pull", systemImage: "arrow.down.circle") { Task { await sync("/api/pull") } }
                        Button("Push", systemImage: "arrow.up.circle") { Task { await sync("/api/push") } }
                    } label: {
                        if syncing { ProgressView() } else { Image(systemName: "arrow.triangle.2.circlepath") }
                    }
                }
            }
            .alert("Git", isPresented: .constant(output != nil)) {
                Button("OK") { output = nil }
            } message: {
                Text(output ?? "")
            }
            .refreshable { await loadTrees() }
            .task(id: model.repo) { await loadTrees() }
            .onChange(of: tree) { Task { await loadChanges() } }
        }
    }

    private var branchCard: some View {
        Menu {
            Picker("Worktree", selection: $tree) {
                ForEach(trees) { t in
                    Text(t.dirty > 0 ? "\(t.label) · \(t.dirty) changed" : t.label).tag(t.path)
                }
            }
        } label: {
            HStack(spacing: 12) {
                IconTile(symbol: "arrow.triangle.branch")
                VStack(alignment: .leading, spacing: 2) {
                    Text(current?.label ?? "…").font(.headline).foregroundStyle(.primary)
                    Text(tree == model.repo ? "Main checkout" : (tree as NSString).lastPathComponent)
                        .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                if !changes.isEmpty { Chip(text: "\(changes.count) changed", color: accent) }
                Image(systemName: "chevron.up.chevron.down").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            }
            .padding(14)
            .background(Theme.card, in: .rect(cornerRadius: 18, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    private func sectionHeader(_ title: String, count: Int, action: String, run: @escaping () async -> Void) -> some View {
        HStack {
            Text("\(title) · \(count)")
            Spacer()
            Button(action) { Task { await run() } }.font(.caption.weight(.semibold)).textCase(nil)
        }
    }

    private func rows(_ list: [Change]) -> some View {
        ForEach(list) { change in
            NavigationLink(value: change) { ChangeRow(change: change) }
                .swipeActions(edge: .trailing) {
                    if change.staged {
                        Button("Unstage", systemImage: "minus.circle") { Task { await stage(change, on: false) } }.tint(.gray)
                    } else {
                        Button("Stage", systemImage: "plus.circle") { Task { await stage(change, on: true) } }.tint(Theme.open)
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
            let list: [Change] = try await model.lumo.get("/api/changes", params)
            withAnimation(.snappy) { changes = list }
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func stage(_ change: Change, on: Bool) async {
        await act { try await model.lumo.run(on ? "/api/stage" : "/api/unstage", params.merging(["path": change.path]) { $1 }) }
    }

    private func stageAll(_ list: [Change], on: Bool) async {
        await act {
            for change in list {
                try await model.lumo.run(on ? "/api/stage" : "/api/unstage", params.merging(["path": change.path]) { $1 })
            }
        }
    }

    private func sync(_ path: String) async {
        syncing = true
        defer { syncing = false }
        await act {
            let out: Output = try await model.lumo.post(path, params)
            output = out.output.isEmpty ? "Done" : out.output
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

/// A file with a GitHub-style status square: M modified, A added, D deleted, U untracked.
struct ChangeRow: View {
    @Environment(\.accent) private var accent
    let change: Change

    var body: some View {
        let code = change.code.trimmingCharacters(in: .whitespaces)
        let (letter, color): (String, Color) =
            code.contains("D") ? ("D", Theme.closed)
            : code.contains("?") ? ("U", Theme.open)
            : code.contains("A") ? ("A", Theme.open)
            : code.contains("R") ? ("R", accent)
            : ("M", accent)
        HStack(spacing: 12) {
            Text(letter)
                .font(.caption.monospaced().weight(.heavy))
                .foregroundStyle(color)
                .frame(width: 24, height: 24)
                .background(color.opacity(0.15), in: .rect(cornerRadius: 6, style: .continuous))
            VStack(alignment: .leading, spacing: 2) {
                Text((change.path as NSString).lastPathComponent).font(.callout.weight(.medium)).lineLimit(1)
                let folder = (change.path as NSString).deletingLastPathComponent
                if !folder.isEmpty {
                    Text(folder).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1).truncationMode(.head)
                }
            }
        }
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
        .canvas()
        .navigationTitle((change.path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
    }
}
