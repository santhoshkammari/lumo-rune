import SwiftUI

/// Everything the PR screens need, whether the PR is local, on GitHub, or an issue.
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

    /// GitHub's state symbols, drawn in the app's neutral greys.
    var symbol: String {
        switch (isPR, state) {
        case (true, "merged"): "arrow.triangle.merge"
        case (true, "closed"): "xmark.circle"
        case (true, _): "arrow.triangle.pull"
        case (false, "open"): "smallcircle.filled.circle"
        default: "checkmark.circle"
        }
    }

    var open: Bool { state == "open" }
}

/// Pull requests, Slack-style: a plain list like DMs, with source, state and search at the bottom.
struct PRsView: View {
    @Environment(AppModel.self) private var model
    @State private var source = "local"
    @State private var state = "open"
    @State private var query = ""
    @State private var local: [LocalPR] = []
    @State private var remote: GitHubSync?
    @State private var loaded = false
    @State private var error: String?
    @State private var creating = false
    @FocusState private var searching: Bool

    static let sources = [("local", "Local", "laptopcomputer"), ("github", "GitHub", "arrow.triangle.pull"), ("issues", "Issues", "smallcircle.filled.circle")]
    static let states = [("open", "Open"), ("closed", "Closed"), ("all", "All")]

    private var all: [PRInfo] {
        switch source {
        case "local": local.map(PRInfo.init(local:)).reversed()
        case "github": (remote?.prs ?? []).map { PRInfo($0, issue: false) }
        default: (remote?.issues ?? []).map { PRInfo($0, issue: true) }
        }
    }

    private var shown: [PRInfo] {
        all.filter {
            (state == "all" || $0.state == state || (state == "closed" && $0.state == "merged"))
                && Slackish.matches(query, $0.title, "#\($0.number)", $0.head, $0.author)
        }
    }

    var body: some View {
        let list = shown
        List {
            if let error { ErrorPill(text: error).listRowBackground(Slack.background).listRowSeparator(.hidden) }
            if source != "local", let note = remote?.error {
                Label(note, systemImage: "info.circle").font(.footnote).foregroundStyle(Slack.muted)
                    .listRowBackground(Slack.background).listRowSeparator(.hidden)
            }
            ForEach(list, id: \.self) { info in
                NavigationLink(value: info) { PRRow(info: info) }
                    .listRowBackground(Slack.background)
                    .listRowSeparatorTint(Slack.line)
                    .listRowInsets(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
                    .contextMenu {
                        if let url = URL(string: info.url), !info.url.isEmpty {
                            Link(destination: url) { Label("Open on GitHub", systemImage: "safari") }
                        }
                        Button("Copy title", systemImage: "doc.on.doc") { UIPasteboard.general.string = info.title }
                    }
            }
            if loaded && list.isEmpty && error == nil {
                ContentUnavailableView(source == "issues" ? "No issues" : "No pull requests",
                                       systemImage: source == "issues" ? "smallcircle.filled.circle" : "arrow.triangle.pull",
                                       description: Text(state == "open" ? "Nothing open in \(model.repoName)." : model.repoName))
                    .listRowBackground(Slack.background).listRowSeparator(.hidden)
            } else if !loaded {
                ProgressView().frame(maxWidth: .infinity).padding(30).listRowBackground(Slack.background).listRowSeparator(.hidden)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .scrollDismissesKeyboard(.interactively)
        .slackCanvas()
        .animation(.snappy, value: list.map(\.number))
        .navigationTitle(source == "issues" ? "Issues" : "Pull requests")
        .navigationSubtitle(remote?.github.flatMap { source == "local" ? nil : $0 } ?? model.repoName)
        .navigationBarTitleDisplayMode(.inline)
        .navigationDestination(for: PRInfo.self) { PRDetailView(info: $0) }
        .navigationDestination(for: PRFiles.self) { PatchFilesView(title: $0.title, files: $0.files) }
        .navigationDestination(for: FilePatch.self) { FilePatchView(file: $0) }
        .safeAreaInset(edge: .bottom, spacing: 0) { bottomBar }
        .toolbar(.hidden, for: .tabBar)
        .sheet(isPresented: $creating) { NewPRView { Task { await load(force: true) } } }
        .refreshable { await load(force: true) }
        .task(id: model.repo) { remote = nil; loaded = false; await load() }
        .onChange(of: source) { loaded = false; Task { await load() } }
    }

    /// Like Dash: two drop-downs, then search and + where the message box sits.
    private var bottomBar: some View {
        VStack(spacing: 8) {
            if !searching {
                HStack(spacing: 8) {
                    let s = Self.sources.first { $0.0 == source } ?? Self.sources[0]
                    DropChip(title: s.1, symbol: s.2, on: true) {
                        Picker("Source", selection: $source) {
                            ForEach(Self.sources, id: \.0) { k, t, sym in Label(t, systemImage: sym).tag(k) }
                        }
                    }
                    DropChip(title: Self.states.first { $0.0 == state }?.1 ?? "Open", symbol: "line.3.horizontal.decrease", on: state != "all") {
                        Picker("State", selection: $state) {
                            ForEach(Self.states, id: \.0) { k, t in Text(t).tag(k) }
                        }
                    }
                    Spacer(minLength: 0)
                }
                .transition(.opacity)
            }
            HStack(spacing: 8) {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass").foregroundStyle(Slack.muted)
                    TextField(source == "issues" ? "Search issues" : "Search pull requests", text: $query)
                        .submitLabel(.search).foregroundStyle(Slack.strong).focused($searching)
                    if !query.isEmpty {
                        Button("Clear", systemImage: "xmark.circle.fill") { query = "" }
                            .labelStyle(.iconOnly).foregroundStyle(Slack.muted)
                    }
                }
                .padding(.horizontal, 14).frame(height: 44)
                .glassEffect(.regular, in: .capsule)
                if source == "local" {
                    Button("New pull request", systemImage: "plus") { creating = true }
                        .labelStyle(.iconOnly).font(.title3.weight(.semibold)).foregroundStyle(Slack.strong)
                        .frame(width: 44, height: 44)
                        .glassEffect(.regular.interactive(), in: .circle)
                }
            }
        }
        .padding(.horizontal, 12).padding(.top, 6).padding(.bottom, 8)
        .animation(.snappy, value: searching)
    }

    private func load(force: Bool = false) async {
        guard !model.repo.isEmpty else { return }
        do {
            if source == "local" {
                let list: [LocalPR] = try await model.lumo.get("/api/prs", ["repo": model.repo])
                if list != local { local = list }
            } else if remote == nil || force {
                remote = try await model.lumo.get("/api/github", ["repo": model.repo])
            }
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
        loaded = true
    }
}

/// A glass drop-down chip, shared by the bottom filter bars.
struct DropChip<Content: View>: View {
    let title: String
    let symbol: String
    let on: Bool
    @ViewBuilder let content: () -> Content

    var body: some View {
        Menu { content() } label: {
            HStack(spacing: 5) {
                Image(systemName: symbol).font(.footnote.weight(.semibold))
                Text(title).font(.subheadline.weight(.semibold))
                Image(systemName: "chevron.down").font(.caption2.weight(.bold))
            }
            .foregroundStyle(on ? Slack.strong : Slack.muted)
            .padding(.horizontal, 12).frame(height: 34)
            .glassEffect(on ? .regular.tint(Slack.chipOn) : .regular, in: .capsule)
        }
    }
}

/// A PR row shaped like a DM: state tile, title, then number, branches and author.
struct PRRow: View {
    let info: PRInfo

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: info.symbol).font(.body.weight(.semibold))
                .foregroundStyle(info.open ? Slack.strong : Slack.muted)
                .frame(width: 38, height: 38).background(Slack.bubble, in: .rect(cornerRadius: 9))
            VStack(alignment: .leading, spacing: 3) {
                Text(info.title).font(.body.weight(.semibold)).foregroundStyle(info.open ? Slack.strong : Slack.muted).lineLimit(2)
                HStack(spacing: 5) {
                    Text("#\(info.number)")
                    if info.isPR && !info.head.isEmpty {
                        Text("·")
                        Text(info.head).font(.caption.monospaced()).lineLimit(1).truncationMode(.middle)
                        Image(systemName: "arrow.right").font(.caption2)
                        Text(info.base).font(.caption.monospaced()).lineLimit(1)
                    }
                    if info.kind != .local { Text("· \(info.author)").lineLimit(1) }
                }
                .font(.footnote).foregroundStyle(Slack.muted)
            }
            Spacer(minLength: 0)
            if !info.open {
                Text(info.state.capitalized).font(.caption.weight(.semibold)).foregroundStyle(Slack.muted).padding(.top, 2)
            }
        }
    }
}

struct PRFiles: Hashable {
    let title: String
    let files: [FilePatch]
}

/// A PR or issue as a Slack thread: the PR on top, then the conversation, where @agent hands it over.
struct PRDetailView: View {
    @Environment(AppModel.self) private var model
    let info: PRInfo
    @State private var state: String
    @State private var files: [FilePatch]?
    @State private var messages: [BoardMessage] = []
    @State private var loaded = false
    @State private var error: String?
    @State private var draft = ""
    @State private var confirmMerge = false
    @FocusState private var focused: Bool

    init(info: PRInfo) {
        self.info = info
        _state = State(initialValue: info.state)
    }

    var body: some View {
        SlackThread(messages: messages, loaded: loaded,
                    placeholder: info.kind == .local ? "Comment · @agent to hand it over" : "Comment on GitHub · @agent",
                    error: error, draft: $draft, focused: $focused) { text in
            Task { await send(text) }
        } header: {
            header
        }
        .toolbar(.hidden, for: .tabBar)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                NavCapsule(title: info.title, subtitle: "#\(info.number) · \(state.capitalized)", tap: {}) {
                    Image(systemName: info.symbol).font(.subheadline.weight(.semibold)).foregroundStyle(Slack.strong)
                        .frame(width: 26, height: 26).background(Slack.bubble, in: .rect(cornerRadius: 7))
                }
            }
            ToolbarItem(placement: .topBarTrailing) { actions }
        }
        .confirmationDialog("Merge \(info.head) into \(info.base)?", isPresented: $confirmMerge, titleVisibility: .visible) {
            Button("Merge") { Task { await act("merge", [:], then: "merged") } }
        }
        .task {
            guard info.isPR else { return }
            let path = info.kind == .local ? "/api/prs/\(info.number)/diff" : "/api/github/pr/\(info.number)/diff"
            if let patch: Patch = try? await model.lumo.get(path, ["repo": model.repo]) {
                files = FilePatch.split(patch.patch)
            }
        }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(8))
            }
        }
    }

    @ViewBuilder private var actions: some View {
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
            Menu("Actions", systemImage: "ellipsis") {
                Link(destination: url) { Label("Open on GitHub", systemImage: "safari") }
                ShareLink(item: url)
            }
        }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(info.title).font(.title2.weight(.heavy)).foregroundStyle(Slack.strong).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Label(state.capitalized, systemImage: PRInfo(info, state: state).symbol)
                    .font(.subheadline.weight(.semibold)).foregroundStyle(Slack.strong)
                    .padding(.horizontal, 12).frame(height: 30)
                    .glassEffect(.regular, in: .capsule)
                Text(info.kind == .local ? "Local · #\(info.number)" : "\(info.author) · #\(info.number)")
                    .font(.subheadline).foregroundStyle(Slack.muted).lineLimit(1)
            }
            if info.isPR && !info.head.isEmpty {
                HStack(spacing: 6) {
                    branch(info.head)
                    Image(systemName: "arrow.right").font(.caption.weight(.bold)).foregroundStyle(Slack.muted)
                    branch(info.base)
                }
            }
            if !info.body.isEmpty { MarkdownText(text: info.body).foregroundStyle(Slack.text).padding(.top, 4) }
            if info.isPR { filesRow }
            if info.kind == .local && state == "open" {
                Button { confirmMerge = true } label: {
                    Label("Merge into \(info.base)", systemImage: "arrow.triangle.merge")
                        .font(.body.weight(.semibold)).foregroundStyle(Slack.onSend)
                        .frame(maxWidth: .infinity).frame(height: 46)
                        .background(Slack.send, in: .capsule)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 16).padding(.top, 16).padding(.bottom, 8)
    }

    private func branch(_ name: String) -> some View {
        Text(name).font(.caption.monospaced().weight(.medium)).foregroundStyle(Slack.text).lineLimit(1).truncationMode(.middle)
            .padding(.horizontal, 8).padding(.vertical, 4).background(Slack.bubble, in: .rect(cornerRadius: 6))
    }

    private var filesRow: some View {
        let added = files?.reduce(0) { $0 + $1.added } ?? 0
        let removed = files?.reduce(0) { $0 + $1.removed } ?? 0
        return NavigationLink(value: PRFiles(title: "Files changed", files: files ?? [])) {
            HStack(spacing: 12) {
                Image(systemName: "doc.on.doc").font(.body.weight(.semibold)).foregroundStyle(Slack.strong)
                    .frame(width: 38, height: 38).background(Slack.bubble, in: .rect(cornerRadius: 9))
                VStack(alignment: .leading, spacing: 2) {
                    Text("Files changed").font(.body.weight(.semibold)).foregroundStyle(Slack.strong)
                    Text(files.map { Slackish.plural($0.count, "file") } ?? "Loading…").font(.footnote).foregroundStyle(Slack.muted)
                }
                Spacer()
                if files != nil {
                    Text("+\(added)").font(.footnote.monospaced().weight(.semibold)).foregroundStyle(Diff.added)
                    Text("−\(removed)").font(.footnote.monospaced().weight(.semibold)).foregroundStyle(Diff.removed)
                }
                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(Slack.muted)
            }
            .padding(12)
            .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 16))
        }
        .buttonStyle(.plain)
        .disabled(files == nil)
    }

    private func load() async {
        do {
            let notes: [Note] = info.kind == .local
                ? try await model.lumo.get("/api/talk", ["repo": model.repo, "key": info.talkKey])
                : try await model.lumo.get("/api/github/\(info.isPR ? "pr" : "issue")/\(info.number)/comments", ["repo": model.repo])
            let fresh = notes.enumerated().map { i, n in
                BoardMessage(id: i + 1, author: n.author, body: n.body, at: n.at ?? 0, replies: 0)
            }
            if fresh != messages { messages = fresh }
            if error != nil { error = nil }
        } catch {
            self.error = error.localizedDescription
        }
        loaded = true
    }

    private func send(_ text: String) async {
        messages.append(BoardMessage(id: -(messages.count + 1), author: model.meHandle, body: text, at: Date().timeIntervalSince1970, replies: 0))
        var body = ["repo": model.repo, "key": info.talkKey, "body": text]
        if info.kind != .local {
            body.merge(["title": info.title, "url": info.url, "head": info.head, "base": info.base, "description": info.body]) { $1 }
        }
        do {
            let _: [Note] = try await model.lumo.post("/api/talk", body)
        } catch {
            self.error = error.localizedDescription
        }
        await load()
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

private extension PRInfo {
    /// The same PR with a new state, for the header's live symbol.
    init(_ other: PRInfo, state: String) {
        kind = other.kind; number = other.number; title = other.title; self.state = state
        author = other.author; body = other.body; head = other.head; base = other.base; url = other.url
    }
}

/// Open a local PR: pick the branch to merge and where it goes.
struct NewPRView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let created: () -> Void
    @State private var branches: [String] = []
    @State private var base = ""
    @State private var head = ""
    @State private var title = ""
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 16) {
                TextField("Title (defaults to the branch)", text: $title, axis: .vertical)
                    .font(.title3.weight(.semibold)).foregroundStyle(Slack.strong).lineLimit(1...3)
                    .padding(.horizontal, 16).padding(.vertical, 12)
                    .glassEffect(.regular, in: .rect(cornerRadius: 18))
                HStack(spacing: 8) {
                    pick("Merge", $head)
                    Image(systemName: "arrow.right").font(.footnote.weight(.bold)).foregroundStyle(Slack.muted)
                    pick("Into", $base)
                }
                Text("Merges \(head.isEmpty ? "…" : head) into \(base.isEmpty ? "…" : base) in \(model.repoName).")
                    .font(.footnote).foregroundStyle(Slack.muted)
                if let error { ErrorPill(text: error) }
                Spacer()
            }
            .padding(16)
            .slackCanvas()
            .navigationTitle("New pull request")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Create", systemImage: "checkmark") { Task { await create() } }
                        .disabled(base.isEmpty || head.isEmpty || base == head || busy)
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

    private func pick(_ label: String, _ value: Binding<String>) -> some View {
        Menu {
            Picker(label, selection: value) { ForEach(branches, id: \.self) { Text($0).tag($0) } }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(label).font(.caption).foregroundStyle(Slack.muted)
                Text(value.wrappedValue.isEmpty ? "Pick" : value.wrappedValue)
                    .font(.subheadline.monospaced().weight(.semibold)).foregroundStyle(Slack.strong).lineLimit(1).truncationMode(.middle)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 14).padding(.vertical, 10)
            .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 14))
        }
    }

    private func create() async {
        busy = true
        defer { busy = false }
        do {
            let _: LocalPR = try await model.lumo.post("/api/prs", ["repo": model.repo, "source": head, "target": base, "title": title])
            created()
            dismiss()
        } catch {
            self.error = error.localizedDescription
        }
    }
}
