import SwiftUI

/// Everything the PR screen needs, whether the PR is local, on GitHub, or an issue.
struct PRInfo: Hashable {
    enum Kind: Hashable { case local, github, issue }

    let kind: Kind
    let number: Int
    let title: String
    let state: String
    let author: String
    let body: String
    let head: String
    let base: String
    let url: String

    init(local pr: LocalPR) {
        kind = .local; number = pr.id; title = pr.title; state = pr.status.lowercased()
        author = Theme.human; body = ""; head = pr.source; base = pr.target; url = ""
    }

    init(_ item: GitHubItem, issue: Bool) {
        kind = issue ? .issue : .github; number = item.number; title = item.title; state = item.state.lowercased()
        author = item.author; body = item.body; head = item.head; base = item.base; url = item.url
    }

    var isPR: Bool { kind != .issue }
    var talkKey: String {
        switch kind {
        case .local: "pr-\(number)"
        case .github: "gh-\(number)"
        case .issue: "issue-\(number)"
        }
    }
}

/// The state icon GitHub uses, in GitHub's colours.
struct StateIcon: View {
    let state: String
    let isPR: Bool

    var body: some View {
        Image(systemName: symbol).foregroundStyle(color).fontWeight(.semibold)
    }

    var symbol: String {
        switch (isPR, state) {
        case (true, "merged"): "arrow.triangle.merge"
        case (true, _): "arrow.triangle.pull"
        case (false, "open"): "smallcircle.filled.circle"
        default: "checkmark.circle"
        }
    }

    var color: Color {
        switch state {
        case "open": Theme.open
        case "merged": Theme.merged
        case "closed": isPR ? Theme.closed : Theme.merged
        default: .secondary
        }
    }
}

/// The filled Open / Merged / Closed capsule at the top of a PR.
struct StateBadge: View {
    let state: String
    let isPR: Bool

    var body: some View {
        let icon = StateIcon(state: state, isPR: isPR)
        Label(state.capitalized, systemImage: icon.symbol)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.primary)
            .padding(.horizontal, 12).padding(.vertical, 6)
            .glassEffect(.regular, in: .capsule)
    }
}

struct BranchChip: View {
    let name: String

    var body: some View {
        Text(name)
            .font(.caption.monospaced().weight(.medium))
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .padding(.horizontal, 8).padding(.vertical, 3)
            .background(Color(uiColor: .tertiarySystemFill), in: .rect(cornerRadius: 6))
    }
}

struct PRsView: View {
    @Environment(AppModel.self) private var model
    @State private var source = "local"
    @State private var state = "open"
    @State private var local: [LocalPR] = []
    @State private var remote: GitHubSync?
    @State private var loading = false
    @State private var error: String?
    @State private var creating = false

    private var rows: [PRInfo] {
        let all: [PRInfo] = switch source {
        case "local": local.map(PRInfo.init(local:)).reversed()
        case "github": (remote?.prs ?? []).map { PRInfo($0, issue: false) }
        default: (remote?.issues ?? []).map { PRInfo($0, issue: true) }
        }
        return all.filter { state == "all" || $0.state == state || (state == "closed" && $0.state == "merged") }
    }

    var body: some View {
        NavigationStack {
            List {
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
                if source != "local", let message = remote?.error {
                    Label(message, systemImage: "info.circle").font(.caption).foregroundStyle(.secondary)
                }
                ForEach(rows, id: \.self) { info in
                    NavigationLink(value: info) { PRRow(info: info, repo: model.repoName) }
                }
            }
            .listStyle(.plain)
            .overlay {
                if loading && rows.isEmpty {
                    ProgressView()
                } else if !loading && rows.isEmpty && error == nil {
                    ContentUnavailableView(source == "issues" ? "No issues" : "No pull requests",
                                           systemImage: source == "issues" ? "smallcircle.filled.circle" : "arrow.triangle.pull",
                                           description: Text(state == "open" ? "Nothing open in \(model.repoName)." : model.repoName))
                }
            }
            .canvas()
            .navigationTitle(source == "issues" ? "Issues" : "Pull Requests")
            .navigationSubtitle(model.repoName)
            .safeAreaInset(edge: .top, spacing: 0) { filters }
            .navigationDestination(for: PRInfo.self) { PRDetailView(info: $0) }
            .navigationDestination(for: PRFiles.self) { PatchFilesView(title: $0.title, files: $0.files) }
            .navigationDestination(for: FilePatch.self) { FilePatchView(file: $0) }
            .toolbar {
                if source == "local" {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("New PR", systemImage: "plus") { creating = true }
                    }
                }
            }
            .sheet(isPresented: $creating) {
                NewPRView { Task { await load(force: true) } }
            }
            .refreshable { await load(force: true) }
            .task(id: model.repo) { remote = nil; await load() }
            .onChange(of: source) { Task { await load() } }
        }
    }

    private var filters: some View {
        VStack(spacing: 8) {
            Picker("Source", selection: $source) {
                Text("Local").tag("local")
                Text("GitHub").tag("github")
                Text("Issues").tag("issues")
            }
            .pickerStyle(.segmented)
            ScrollView(.horizontal) {
                HStack(spacing: 8) {
                    Menu {
                        Picker("State", selection: $state) {
                            Label("Open", systemImage: "circle").tag("open")
                            Label("Closed", systemImage: "checkmark.circle").tag("closed")
                            Label("All", systemImage: "tray.full").tag("all")
                        }
                    } label: {
                        FilterChip(text: state.capitalized, active: state != "all")
                    }
                    RepoMenu { FilterChip(text: model.repoName, active: false, symbol: "folder") }
                    if let gh = remote?.github, source != "local" {
                        Text(gh).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            .scrollIndicators(.hidden)
        }
        .padding(.horizontal)
        .padding(.vertical, 8)
    }

    private func load(force: Bool = false) async {
        guard !model.repo.isEmpty else { return }
        loading = true
        defer { loading = false }
        do {
            if source == "local" {
                local = try await model.lumo.get("/api/prs", ["repo": model.repo])
            } else if remote == nil || force {
                remote = try await model.lumo.get("/api/github", ["repo": model.repo])
            }
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct FilterChip: View {
    @Environment(\.accent) private var accent
    let text: String
    let active: Bool
    var symbol = ""

    var body: some View {
        HStack(spacing: 4) {
            if !symbol.isEmpty { Image(systemName: symbol) }
            Text(text)
            Image(systemName: "chevron.down").font(.caption2.weight(.bold))
        }
        .font(.subheadline.weight(.medium))
        .foregroundStyle(active ? accent : .primary)
        .padding(.horizontal, 12).padding(.vertical, 7)
        .glassEffect(.regular.tint(active ? accent.opacity(0.18) : .clear).interactive(), in: .capsule)
    }
}

struct PRRow: View {
    let info: PRInfo
    let repo: String

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            StateIcon(state: info.state, isPR: info.isPR)
                .font(.body)
                .frame(width: 22)
                .padding(.top, 18)
            VStack(alignment: .leading, spacing: 4) {
                Text("\(repo) #\(info.number)").font(.caption).foregroundStyle(.secondary)
                Text(info.title).font(.body.weight(.semibold)).lineLimit(3)
                HStack(spacing: 6) {
                    if info.isPR {
                        Text(info.head).font(.caption.monospaced()).lineLimit(1)
                        Image(systemName: "arrow.right").font(.caption2)
                        Text(info.base).font(.caption.monospaced()).lineLimit(1)
                    }
                    if info.kind != .local {
                        Text(info.isPR ? "· \(info.author)" : info.author).font(.caption)
                    }
                }
                .foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 4)
    }
}

struct PRFiles: Hashable {
    let title: String
    let files: [FilePatch]
}

/// A PR or issue the way GitHub mobile shows it: header, description, files changed, then
/// the conversation, where an @agent mention gets the agent working on it.
struct PRDetailView: View {
    @Environment(AppModel.self) private var model
    let info: PRInfo
    @State private var state: String
    @State private var files: [FilePatch]?
    @State private var error: String?
    @State private var confirmMerge = false

    init(info: PRInfo) {
        self.info = info
        _state = State(initialValue: info.state)
    }

    var body: some View {
        let (lumo, repo, info) = (model.lumo, model.repo, info)
        ConversationView(
            placeholder: info.kind == .local ? "Comment · @agent to hand it over" : "Comment on GitHub · @agent",
            style: .timeline,
            load: {
                let notes: [Note] = info.kind == .local
                    ? try await lumo.get("/api/talk", ["repo": repo, "key": info.talkKey])
                    : try await lumo.get("/api/github/\(info.isPR ? "pr" : "issue")/\(info.number)/comments", ["repo": repo])
                return notes.enumerated().map { ChatLine(id: "\($0.offset)", author: $0.element.author, body: $0.element.body, at: $0.element.at ?? 0) }
            },
            send: { text in
                var body = ["repo": repo, "key": info.talkKey, "body": text]
                if info.kind != .local {
                    body.merge(["title": info.title, "url": info.url, "head": info.head, "base": info.base, "description": info.body]) { $1 }
                }
                let _: [Note] = try await lumo.post("/api/talk", body)
            }
        ) {
            header
        }
        .canvas()
        .navigationTitle("#\(info.number)")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if info.kind == .local {
                Menu("Actions", systemImage: "ellipsis") {
                    if state == "open" {
                        Button("Merge into \(info.base)", systemImage: "arrow.triangle.merge") { confirmMerge = true }
                        Button("Close", systemImage: "xmark.circle", role: .destructive) { Task { await act("status", ["status": "closed"], then: "closed") } }
                    } else if state == "closed" {
                        Button("Reopen", systemImage: "arrow.uturn.backward") { Task { await act("status", ["status": "open"], then: "open") } }
                    }
                }
            } else if let url = URL(string: info.url) {
                ShareLink(item: url)
                Link(destination: url) { Image(systemName: "safari") }
            }
        }
        .confirmationDialog("Merge \(info.head) into \(info.base)?", isPresented: $confirmMerge, titleVisibility: .visible) {
            Button("Merge") { Task { await act("merge", [:], then: "merged") } }
        }
        .task {
            guard info.isPR else { return }
            let path = info.kind == .local ? "/api/prs/\(info.number)/diff" : "/api/github/pr/\(info.number)/diff"
            if let patch: Patch = try? await lumo.get(path, ["repo": repo]) {
                files = FilePatch.split(patch.patch)
            }
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("\(model.repoName) #\(info.number)").font(.subheadline).foregroundStyle(.secondary)
            Text(info.title).font(.title2.weight(.bold)).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 10) {
                StateBadge(state: state, isPR: info.isPR)
                if info.kind != .local {
                    Avatar(name: info.author, size: 22, circle: true)
                    Text(info.author).font(.subheadline.weight(.semibold))
                }
            }
            if info.isPR {
                HStack(spacing: 6) {
                    Text(state == "merged" ? "Merged into" : "Wants to merge into").font(.subheadline).foregroundStyle(.secondary)
                    BranchChip(name: info.base)
                    Text("from").font(.subheadline).foregroundStyle(.secondary)
                    BranchChip(name: info.head)
                }
                .lineLimit(1)
                .minimumScaleFactor(0.8)
            }
            if let error { ErrorPill(text: error) }
            if !info.body.isEmpty {
                Text(markdown(info.body))
                    .font(.callout)
                    .textSelection(.enabled)
                    .padding(14)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Theme.card, in: .rect(cornerRadius: 16, style: .continuous))
            }
            if info.isPR { filesCard }
            if info.kind == .local && state == "open" {
                Button { confirmMerge = true } label: {
                    Label("Merge pull request", systemImage: "arrow.triangle.merge")
                        .font(.body.weight(.semibold))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 6)
                }
                .buttonStyle(.glassProminent)
                .tint(Theme.open)
            }
            Text("Conversation").font(.headline).padding(.top, 6)
        }
        .padding(.horizontal)
        .padding(.top, 8)
    }

    private var filesCard: some View {
        let added = files?.reduce(0) { $0 + $1.added } ?? 0
        let removed = files?.reduce(0) { $0 + $1.removed } ?? 0
        return NavigationLink(value: PRFiles(title: "Files changed", files: files ?? [])) {
            HStack(spacing: 12) {
                IconTile(symbol: "doc.on.doc.fill")
                VStack(alignment: .leading, spacing: 2) {
                    Text("Files changed").font(.body.weight(.medium)).foregroundStyle(.primary)
                    if let files {
                        Text("\(files.count) files").font(.caption).foregroundStyle(.secondary)
                    } else {
                        Text("Loading…").font(.caption).foregroundStyle(.secondary)
                    }
                }
                Spacer()
                if files != nil {
                    Text("+\(added)").font(.caption.monospaced().weight(.semibold)).foregroundStyle(Theme.open)
                    Text("−\(removed)").font(.caption.monospaced().weight(.semibold)).foregroundStyle(Theme.closed)
                }
                Image(systemName: "chevron.right").font(.caption.weight(.bold)).foregroundStyle(.tertiary)
            }
            .padding(14)
            .background(Theme.card, in: .rect(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(.plain)
        .disabled(files == nil)
    }

    private func act(_ action: String, _ body: [String: String], then next: String) async {
        do {
            try await model.lumo.run("/api/prs/\(info.number)/\(action)", body.merging(["repo": model.repo]) { $1 })
            withAnimation { state = next }
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct NewPRView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let created: () -> Void
    @State private var branches: [String] = []
    @State private var base = ""
    @State private var head = ""
    @State private var title = ""
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker(selection: $base) { ForEach(branches, id: \.self) { Text($0).tag($0) } } label: {
                        Label("Base", systemImage: "arrow.triangle.branch")
                    }
                    Picker(selection: $head) { ForEach(branches, id: \.self) { Text($0).tag($0) } } label: {
                        Label("Compare", systemImage: "arrow.triangle.pull")
                    }
                } footer: {
                    Text("Merges \(head.isEmpty ? "…" : head) into \(base.isEmpty ? "…" : base) in \(model.repoName).")
                }
                Section {
                    TextField("Title (defaults to the branch)", text: $title, axis: .vertical)
                }
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
            }
            .canvas()
            .navigationTitle("New pull request")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Create", systemImage: "checkmark") { Task { await create() } }
                        .disabled(base.isEmpty || head.isEmpty || base == head)
                }
            }
            .task {
                branches = (try? await model.lumo.get("/api/branches", ["repo": model.repo])) ?? []
                base = branches.first { $0 == "main" || $0 == "master" } ?? branches.first ?? ""
                head = branches.first { $0 != base } ?? ""
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func create() async {
        do {
            let _: LocalPR = try await model.lumo.post("/api/prs", ["repo": model.repo, "source": head, "target": base, "title": title])
            created()
            dismiss()
        } catch {
            self.error = error.localizedDescription
        }
    }
}
