import SwiftUI

/// Code, Slack-style: the branch on top, changed files as a plain list, swipe to stage,
/// tap for the diff, and a commit box at the bottom like a message box.
struct CodeView: View {
    @Environment(AppModel.self) private var model
    @State private var trees: [Worktree] = []
    @State private var tree = ""
    @State private var changes: [Change] = []
    @State private var loaded = false
    @State private var error: String?
    @State private var toast: String?
    @State private var syncing = false
    @State private var message = ""
    @FocusState private var typing: Bool

    private var current: Worktree? { trees.first { $0.path == tree } }
    private var staged: [Change] { changes.filter(\.staged) }
    private var unstaged: [Change] { changes.filter(\.unstaged) }
    private var params: [String: String] { ["repo": model.repo, "tree": tree] }

    var body: some View {
        List {
            Section { VStack(alignment: .leading, spacing: 10) { RepoChip(); branch } }
                .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))
                .listRowBackground(Slack.background).listRowSeparator(.hidden)
            Section {
                NavigationLink(value: FileNode(name: model.repoName, path: "", dir: true)) {
                    Label("Browse files", systemImage: "folder").font(.body.weight(.semibold)).foregroundStyle(Slack.strong)
                }
                NavigationLink(value: CommitsRoute(tree: tree)) {
                    Label("Commits", systemImage: "clock.arrow.circlepath").font(.body.weight(.semibold)).foregroundStyle(Slack.strong)
                }
            }
            .listRowBackground(Slack.background)
            if let error { ErrorPill(text: error).listRowBackground(Slack.background).listRowSeparator(.hidden) }
            if !staged.isEmpty {
                Section { ForEach(staged) { row($0) } } header: {
                    header("Staged", staged.count, action: "Unstage all") { await stageAll(staged, on: false) }
                }
            }
            if !unstaged.isEmpty {
                Section { ForEach(unstaged) { row($0) } } header: {
                    header("Changes", unstaged.count, action: "Stage all") { await stageAll(unstaged, on: true) }
                }
            }
            if loaded && changes.isEmpty {
                ContentUnavailableView("All committed", systemImage: "checkmark.circle",
                                       description: Text("Nothing changed on \(current?.label ?? "this branch")."))
                    .listRowBackground(Slack.background).listRowSeparator(.hidden)
            } else if !loaded {
                ProgressView().frame(maxWidth: .infinity).padding(30).listRowBackground(Slack.background).listRowSeparator(.hidden)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.interactively)
        .slackCanvas()
        .animation(.snappy, value: staged.count)
        .navigationTitle("Code")
        .navigationSubtitle(model.repoName)
        .navigationBarTitleDisplayMode(.inline)
        .navigationDestination(for: Change.self) { ChangeDiffView(change: $0, tree: tree) }
        .navigationDestination(for: CommitsRoute.self) { CommitsView(tree: $0.tree) }
        .navigationDestination(for: Commit.self) { CommitPatchView(commit: $0, tree: tree) }
        .navigationDestination(for: FileNode.self) { node in
            if node.dir { FilesView(folder: node, tree: tree) } else { FileTextView(file: node, tree: tree) }
        }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button("Pull", systemImage: "arrow.down") { Task { await sync("/api/pull", "Pulled") } }
                    Button("Push", systemImage: "arrow.up") { Task { await sync("/api/push", "Pushed") } }
                } label: {
                    if syncing { ProgressView() } else { Label("Sync", systemImage: "arrow.triangle.2.circlepath") }
                }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 8) {
                if let toast { Toast(text: toast) { self.toast = nil } }
                if !staged.isEmpty { commitBox }
            }
        }
        .toolbar(.hidden, for: .tabBar)
        .refreshable { await loadTrees() }
        .task(id: model.repo) { await loadTrees() }
        .onChange(of: tree) { Task { await loadChanges() } }
    }

    /// The branch you're on; tap to switch worktree.
    private var branch: some View {
        Menu {
            Picker("Worktree", selection: $tree) {
                ForEach(trees) { t in Text(t.dirty > 0 ? "\(t.label) · \(t.dirty) changed" : t.label).tag(t.path) }
            }
        } label: {
            HStack(spacing: 12) {
                Image(systemName: "arrow.triangle.branch").font(.title3.weight(.semibold)).foregroundStyle(Slack.strong)
                    .frame(width: 40, height: 40).background(Slack.bubble, in: .rect(cornerRadius: 10))
                VStack(alignment: .leading, spacing: 2) {
                    Text(current?.label ?? "…").font(.body.weight(.bold)).foregroundStyle(Slack.strong).lineLimit(1)
                    Text(tree == model.repo ? "Main checkout · \(model.repoName)" : (tree as NSString).lastPathComponent)
                        .font(.subheadline).foregroundStyle(Slack.muted).lineLimit(1)
                }
                Spacer(minLength: 4)
                if !changes.isEmpty { Text("\(changes.count)").font(.subheadline.weight(.semibold)).foregroundStyle(Slack.muted) }
                Image(systemName: "chevron.up.chevron.down").font(.footnote.weight(.semibold)).foregroundStyle(Slack.muted)
            }
            .padding(12)
            .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 16))
        }
        .buttonStyle(.plain)
    }

    private func header(_ title: String, _ count: Int, action: String, run: @escaping () async -> Void) -> some View {
        HStack(spacing: 6) {
            Text(title).font(.headline.weight(.bold)).foregroundStyle(Slack.strong)
            Text("\(count)").font(.subheadline).foregroundStyle(Slack.muted)
            Spacer()
            Button(action) { Task { await run() } }.font(.subheadline.weight(.semibold)).foregroundStyle(Slack.link)
        }
        .textCase(nil)
    }

    private func row(_ change: Change) -> some View {
        NavigationLink(value: change) { CodeFileRow(change: change) }
            .listRowBackground(Slack.background)
            .listRowSeparatorTint(Slack.line)
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                if change.staged {
                    Button("Unstage", systemImage: "minus") { Task { await stage(change, on: false) } }.tint(.gray)
                } else {
                    Button("Stage", systemImage: "plus") { Task { await stage(change, on: true) } }.tint(Color(white: 0.3))
                }
            }
            .contextMenu {
                Button(change.staged ? "Unstage" : "Stage", systemImage: change.staged ? "minus" : "plus") {
                    Task { await stage(change, on: !change.staged) }
                }
                Button("Copy path", systemImage: "doc.on.doc") { UIPasteboard.general.string = change.path }
            }
    }

    /// Write the commit message like a chat message; the arrow commits the staged files.
    private var commitBox: some View {
        let ready = !message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return HStack(alignment: .bottom, spacing: 8) {
            TextField("Commit \(Slackish.plural(staged.count, "staged file"))", text: $message, axis: .vertical)
                .lineLimit(1...5).focused($typing).foregroundStyle(Slack.strong)
                .padding(.horizontal, 16).padding(.vertical, 11)
                .glassEffect(.regular, in: .rect(cornerRadius: 22))
            Button {
                let text = message.trimmingCharacters(in: .whitespacesAndNewlines)
                message = ""; typing = false
                Task { await commit(text) }
            } label: {
                Image(systemName: "arrow.up").font(.body.weight(.bold)).foregroundStyle(ready ? Slack.onSend : Slack.muted)
                    .frame(width: 44, height: 44)
                    .background(ready ? Slack.send : Slack.bubble, in: .circle)
            }
            .disabled(!ready)
            .accessibilityLabel("Commit")
        }
        .padding(.horizontal, 12).padding(.top, 6).padding(.bottom, 8)
    }

    private func loadTrees() async {
        guard !model.repo.isEmpty else { return }
        do {
            let list: [Worktree] = try await model.lumo.get("/api/worktrees", ["repo": model.repo])
            if list != trees { trees = list }
            if !trees.contains(where: { $0.path == tree }) { tree = trees.first?.path ?? model.repo }
            await loadChanges()
        } catch {
            self.error = error.localizedDescription
            loaded = true
        }
    }

    private func loadChanges() async {
        guard !model.repo.isEmpty, !tree.isEmpty else { return }
        do {
            let list: [Change] = try await model.lumo.get("/api/changes", params)
            if list != changes { changes = list }
            if error != nil { error = nil }
        } catch {
            self.error = error.localizedDescription
        }
        loaded = true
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

    private func commit(_ text: String) async {
        let n = staged.count
        await act {
            try await model.lumo.run("/api/commit", params.merging(["message": text]) { $1 })
            toast = "Committed \(Slackish.plural(n, "file"))"
        }
    }

    private func sync(_ path: String, _ done: String) async {
        syncing = true
        defer { syncing = false }
        await act {
            let out: Output = try await model.lumo.post(path, params)
            let line = out.output.split(separator: "\n").last.map(String.init) ?? ""
            toast = line.isEmpty ? done : "\(done) · \(line)"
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

/// A short glass capsule at the bottom that goes away by itself.
struct Toast: View {
    let text: String
    let done: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(Slack.strong)
            Text(text).lineLimit(2).foregroundStyle(Slack.strong)
            Spacer(minLength: 0)
        }
        .font(.subheadline)
        .padding(.horizontal, 16).padding(.vertical, 12)
        .glassEffect(.regular, in: .capsule)
        .padding(.horizontal, 16)
        .transition(.move(edge: .bottom).combined(with: .opacity))
        .task(id: text) {
            try? await Task.sleep(for: .seconds(4))
            withAnimation(reduceMotion ? nil : .snappy) { done() }
        }
    }
}

/// A changed file: a letter for what happened (M, A, D, R, U), the name, then the folder.
struct CodeFileRow: View {
    let change: Change

    private var letter: String {
        let code = change.code.trimmingCharacters(in: .whitespaces)
        return code.contains("D") ? "D" : code.contains("?") ? "U" : code.contains("A") ? "A" : code.contains("R") ? "R" : "M"
    }

    var body: some View {
        HStack(spacing: 12) {
            Text(letter).font(.footnote.monospaced().weight(.heavy)).foregroundStyle(Slack.strong)
                .frame(width: 30, height: 30).background(Slack.bubble, in: .rect(cornerRadius: 8))
            VStack(alignment: .leading, spacing: 2) {
                Text((change.path as NSString).lastPathComponent).font(.body.weight(.semibold))
                    .foregroundStyle(letter == "D" ? Slack.muted : Slack.strong).strikethrough(letter == "D").lineLimit(1)
                let folder = (change.path as NSString).deletingLastPathComponent
                if !folder.isEmpty {
                    Text(folder).font(.caption.monospaced()).foregroundStyle(Slack.muted).lineLimit(1).truncationMode(.head)
                }
            }
        }
        .padding(.vertical, 2)
    }
}

/// One file's working-tree diff.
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
        .slackCanvas()
        .toolbar(.hidden, for: .tabBar)
        .navigationTitle((change.path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
    }
}


/// Pushes the history of one worktree.
struct CommitsRoute: Hashable {
    let tree: String
}

/// The branch's history, newest first: subject, then short sha, author and age.
struct CommitsView: View {
    @Environment(AppModel.self) private var model
    let tree: String

    var body: some View {
        Loader(key: tree) {
            try await model.lumo.get("/api/commits", ["repo": model.repo, "tree": tree]) as [Commit]
        } content: { list, _ in
            List {
                ForEach(list) { c in
                    NavigationLink(value: c) {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(c.subject).font(.body.weight(.semibold)).foregroundStyle(Slack.strong).lineLimit(2)
                            Text("\(c.sha.prefix(7)) · \(c.author) · \(c.when)")
                                .font(.caption.monospaced()).foregroundStyle(Slack.muted).lineLimit(1)
                        }
                        .padding(.vertical, 2)
                    }
                    .listRowBackground(Slack.background)
                    .listRowSeparatorTint(Slack.line)
                }
                if list.isEmpty {
                    ContentUnavailableView("No commits yet", systemImage: "clock")
                        .listRowBackground(Slack.background).listRowSeparator(.hidden)
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
        }
        .slackCanvas()
        .toolbar(.hidden, for: .tabBar)
        .navigationTitle("Commits")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// What one commit changed: its files with +/− counts; tap a file for its diff.
struct CommitPatchView: View {
    @Environment(AppModel.self) private var model
    let commit: Commit
    let tree: String

    var body: some View {
        Loader(key: commit.sha) {
            let p: Patch = try await model.lumo.get("/api/commit/patch", ["repo": model.repo, "tree": tree, "sha": commit.sha])
            return FilePatch.split(p.patch)
        } content: { files, _ in
            List {
                Section {
                    Text(commit.subject).font(.headline).foregroundStyle(Slack.strong)
                    Text("\(commit.sha.prefix(10)) · \(commit.author) · \(commit.when)")
                        .font(.caption.monospaced()).foregroundStyle(Slack.muted)
                }
                .listRowBackground(Slack.background).listRowSeparator(.hidden)
                ForEach(files) { file in
                    NavigationLink { FilePatchView(file: file) } label: { CommitFileRow(file: file) }
                        .listRowBackground(Slack.background)
                        .listRowSeparatorTint(Slack.line)
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
        }
        .slackCanvas()
        .toolbar(.hidden, for: .tabBar)
        .navigationTitle(String(commit.sha.prefix(7)))
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct CommitFileRow: View {
    let file: FilePatch

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(file.name).font(.body.weight(.semibold)).foregroundStyle(Slack.strong).lineLimit(1)
                if !file.folder.isEmpty {
                    Text(file.folder).font(.caption.monospaced()).foregroundStyle(Slack.muted).lineLimit(1).truncationMode(.head)
                }
            }
            Spacer(minLength: 4)
            Text("+\(file.added)").font(.footnote.monospaced().weight(.semibold)).foregroundStyle(Diff.added)
            Text("−\(file.removed)").font(.footnote.monospaced().weight(.semibold)).foregroundStyle(Diff.removed)
        }
        .padding(.vertical, 2)
    }
}

/// A file or folder in a worktree, as `/api/files` lists it.
struct FileNode: Decodable, Hashable, Identifiable, Sendable {
    let name: String
    let path: String
    let dir: Bool
    var id: String { path }
}

struct FileText: Decodable, Sendable {
    /// The file's absolute path on the laptop (for PDFs, images and pages, opened like a link).
    var abs: String?
    let text: String
    let binary: Bool
    let truncated: Bool
    let size: Int
}

/// One folder of the repo: sub-folders, then files. Filter by name with search.
struct FilesView: View {
    @Environment(AppModel.self) private var model
    let folder: FileNode
    let tree: String
    @State private var query = ""

    var body: some View {
        Loader(key: model.repo + tree + folder.path) {
            try await model.lumo.get("/api/files", ["repo": model.repo, "tree": tree, "path": folder.path]) as [FileNode]
        } content: { nodes, reload in
            let shown = query.isEmpty ? nodes : nodes.filter { $0.name.localizedCaseInsensitiveContains(query) }
            List {
                if shown.isEmpty {
                    Text(query.isEmpty ? "Empty folder" : "No match").foregroundStyle(Slack.muted)
                        .listRowBackground(Slack.background)
                }
                ForEach(shown) { node in
                    NavigationLink(value: node) {
                        Label {
                            Text(node.name).foregroundStyle(Slack.strong).lineLimit(1).truncationMode(.middle)
                        } icon: {
                            Image(systemName: node.dir ? "folder.fill" : FilesView.icon(node.name))
                                .foregroundStyle(node.dir ? Slack.link : Slack.muted)
                        }
                    }
                    .listRowBackground(Slack.background)
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .refreshable { await reload() }
        }
        .searchable(text: $query, prompt: "Filter")
        .slackCanvas()
        .navigationTitle(folder.name)
        .navigationBarTitleDisplayMode(.inline)
    }

    static func icon(_ name: String) -> String {
        switch (name as NSString).pathExtension.lowercased() {
        case "swift", "rs", "py", "js", "ts", "tsx", "go", "c", "h", "cpp", "java", "kt", "rb", "sh": "chevron.left.forwardslash.chevron.right"
        case "md", "txt": "doc.text"
        case "json", "toml", "yml", "yaml", "plist", "lock": "gearshape"
        case "png", "jpg", "jpeg", "gif", "svg", "webp", "ico": "photo"
        default: "doc"
        }
    }
}

/// A file from the repo: code with line numbers, Markdown rendered, and PDFs, images and pages
/// shown as themselves.
struct FileTextView: View {
    @Environment(AppModel.self) private var model
    let file: FileNode
    let tree: String

    static func opensAsFile(_ name: String) -> Bool {
        ["pdf", "png", "jpg", "jpeg", "gif", "webp", "heic", "html", "htm", "svg"].contains((name as NSString).pathExtension.lowercased())
    }

    var body: some View {
        Loader(key: model.repo + tree + file.path) {
            try await model.lumo.get("/api/file", ["repo": model.repo, "tree": tree, "path": file.path]) as FileText
        } content: { f, _ in
            if let abs = f.abs, FileTextView.opensAsFile(file.name) {
                FileOpenView(path: abs)
            } else if f.binary {
                ContentUnavailableView("Binary file", systemImage: "doc.zipper",
                                       description: Text(ByteCountFormatter.string(fromByteCount: Int64(f.size), countStyle: .file)))
            } else {
                TextFileBody(text: f.text, path: file.path, truncated: f.truncated)
            }
        }
        .slackCanvas()
        .navigationTitle(file.name)
        .navigationSubtitle(file.path)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button("Copy path", systemImage: "doc.on.doc") { UIPasteboard.general.string = file.path }
                    CodeLinesOptions()
                } label: { Image(systemName: "textformat.size") }
            }
        }
    }
}
