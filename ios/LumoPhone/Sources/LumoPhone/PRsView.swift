import SwiftUI

enum PRRoute: Hashable {
    case local(LocalPR)
    case github(GitHubItem)
    case issue(GitHubItem)
}

struct PRsView: View {
    @Environment(AppModel.self) private var model
    @State private var source = "local"
    @State private var local: [LocalPR] = []
    @State private var remote: GitHubSync?
    @State private var loadingRemote = false
    @State private var error: String?
    @State private var creating = false
    @State private var filter = "open"

    var body: some View {
        NavigationStack {
            List {
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
                Section {
                    Picker("Show", selection: $filter) {
                        Text("Open").tag("open")
                        Text("All").tag("all")
                    }
                    .pickerStyle(.segmented)
                    .listRowBackground(Color.clear)
                }
                switch source {
                case "local":
                    ForEach(local.filter { filter == "all" || $0.status == "open" }) { pr in
                        NavigationLink(value: PRRoute.local(pr)) {
                            PRRow(number: pr.id, title: pr.title, subtitle: "\(pr.source) → \(pr.target)", state: pr.status)
                        }
                    }
                default:
                    if loadingRemote && remote == nil { ProgressView() }
                    if let error = remote?.error { Text(error).font(.caption).foregroundStyle(.secondary) }
                    let items = (source == "github" ? remote?.prs : remote?.issues) ?? []
                    ForEach(items.filter { filter == "all" || $0.state == "open" }) { item in
                        NavigationLink(value: source == "github" ? PRRoute.github(item) : PRRoute.issue(item)) {
                            PRRow(number: item.number, title: item.title, subtitle: source == "github" ? "\(item.head) → \(item.base) · \(item.author)" : item.author, state: item.state)
                        }
                    }
                }
            }
            .navigationTitle("Pull requests")
            .safeAreaInset(edge: .top) {
                Picker("Source", selection: $source) {
                    Text("Local").tag("local")
                    Text("GitHub").tag("github")
                    Text("Issues").tag("issues")
                }
                .pickerStyle(.segmented)
                .padding(.horizontal).padding(.vertical, 6)
                .glassEffect(.regular, in: .capsule)
                .padding(.horizontal)
            }
            .navigationDestination(for: PRRoute.self) { route in
                switch route {
                case .local(let pr): LocalPRView(pr: pr)
                case .github(let item): GitHubItemView(item: item, kind: "pr")
                case .issue(let item): GitHubItemView(item: item, kind: "issue")
                }
            }
            .navigationDestination(for: FilePatch.self) { FilePatchView(file: $0) }
            .toolbar {
                ToolbarItem(placement: .topBarLeading) { RepoMenu() }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("New PR", systemImage: "plus") { creating = true }
                }
            }
            .sheet(isPresented: $creating) {
                NewPRView { Task { await load() } }
            }
            .refreshable { await load(force: true) }
            .task(id: model.repo) { remote = nil; await load() }
            .onChange(of: source) { Task { await load() } }
        }
    }

    private func load(force: Bool = false) async {
        guard !model.repo.isEmpty else { return }
        do {
            if source == "local" {
                local = try await model.lumo.get("/api/prs", ["repo": model.repo])
            } else if remote == nil || force {
                loadingRemote = true
                defer { loadingRemote = false }
                remote = try await model.lumo.get("/api/github", ["repo": model.repo])
            }
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct PRRow: View {
    let number: Int
    let title: String
    let subtitle: String
    let state: String

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                Text("#\(number)").font(.caption.monospaced()).foregroundStyle(.secondary)
                Text(title).font(.callout.weight(.semibold)).lineLimit(2)
                Spacer()
                StatusChip(text: state)
            }
            Text(subtitle).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1)
        }
    }
}

/// Talk (the conversation where you @ agents) or Files (the diff), for any kind of PR.
struct PRTabs<Talk: View>: View {
    let loadPatch: @MainActor () async throws -> Patch
    @ViewBuilder let talk: () -> Talk
    @State private var pane = "talk"

    var body: some View {
        Group {
            if pane == "talk" {
                talk()
            } else {
                Loader(key: "files") { try await loadPatch() } content: { patch, _ in
                    List {
                        if let stat = patch.stat, !stat.isEmpty {
                            Text(stat).font(.caption2.monospaced()).foregroundStyle(.secondary)
                        }
                        PatchFilesList(files: FilePatch.split(patch.patch))
                    }
                }
            }
        }
        .safeAreaInset(edge: .top) {
            Picker("Pane", selection: $pane) {
                Label("Talk", systemImage: "bubble.left.and.bubble.right").tag("talk")
                Label("Files", systemImage: "doc.on.doc").tag("files")
            }
            .pickerStyle(.segmented)
            .frame(width: 220)
            .padding(6)
            .glassEffect(.regular, in: .capsule)
        }
    }
}

struct LocalPRView: View {
    @Environment(AppModel.self) private var model
    let pr: LocalPR
    @State private var status: String
    @State private var error: String?

    init(pr: LocalPR) {
        self.pr = pr
        _status = State(initialValue: pr.status)
    }

    var body: some View {
        let (lumo, repo) = (model.lumo, model.repo)
        PRTabs(loadPatch: { try await lumo.get("/api/prs/\(pr.id)/diff", ["repo": repo]) }) {
            ConversationView(
                placeholder: "Comment · @ an agent to work on it",
                load: {
                    let notes: [Note] = try await lumo.get("/api/talk", ["repo": repo, "key": "pr-\(pr.id)"])
                    return notes.enumerated().map { ChatLine(id: "\($0.offset)", author: $0.element.author, body: $0.element.body, at: $0.element.at ?? 0) }
                },
                send: { text in
                    let _: [Note] = try await lumo.post("/api/talk", ["repo": repo, "key": "pr-\(pr.id)", "body": text])
                }
            ) {
                VStack(alignment: .leading, spacing: 6) {
                    HStack { StatusChip(text: status); Text("\(pr.source) → \(pr.target)").font(.caption.monospaced()).foregroundStyle(.secondary) }
                    if let error { ErrorPill(text: error) }
                }
                .padding(.horizontal).padding(.top, 8)
            }
        }
        .navigationTitle("#\(pr.id) \(pr.title)")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if status == "open" {
                Menu("Actions", systemImage: "ellipsis") {
                    Button("Merge into \(pr.target)", systemImage: "arrow.triangle.merge") { Task { await act("merge", then: "merged") } }
                    Button("Close", systemImage: "xmark.circle", role: .destructive) { Task { await act("status", body: ["status": "closed"], then: "closed") } }
                }
            } else if status == "closed" {
                Button("Reopen") { Task { await act("status", body: ["status": "open"], then: "open") } }
            }
        }
    }

    private func act(_ action: String, body: [String: String] = [:], then next: String) async {
        do {
            try await model.lumo.run("/api/prs/\(pr.id)/\(action)", body.merging(["repo": model.repo]) { $1 })
            status = next
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// A GitHub PR or issue: its comments (where agent replies land too) and, for PRs, the diff.
struct GitHubItemView: View {
    @Environment(AppModel.self) private var model
    let item: GitHubItem
    let kind: String

    var body: some View {
        let (lumo, repo) = (model.lumo, model.repo)
        let talkKey = (kind == "pr" ? "gh-" : "issue-") + "\(item.number)"
        let context = ["title": item.title, "url": item.url, "head": item.head, "base": item.base, "description": item.body]
        let conversation = ConversationView(
            placeholder: "Comment on GitHub · @ an agent",
            load: {
                let list: [Note] = try await lumo.get("/api/github/\(kind)/\(item.number)/comments", ["repo": repo])
                return list.enumerated().map { ChatLine(id: "\($0.offset)", author: $0.element.author, body: $0.element.body, at: 0) }
            },
            send: { text in
                let body = context.merging(["repo": repo, "key": talkKey, "body": text]) { $1 }
                let _: [Note] = try await lumo.post("/api/talk", body)
            }
        ) {
            VStack(alignment: .leading, spacing: 8) {
                HStack { StatusChip(text: item.state); Text(item.author).font(.caption).foregroundStyle(.secondary) }
                if !item.body.isEmpty {
                    Text(markdown(item.body))
                        .font(.callout)
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .glassEffect(.regular, in: .rect(cornerRadius: 14))
                }
            }
            .padding(.horizontal).padding(.top, 8)
        }
        Group {
            if kind == "pr" {
                PRTabs(loadPatch: { try await lumo.get("/api/github/pr/\(item.number)/diff", ["repo": repo]) }) { conversation }
            } else {
                conversation
            }
        }
        .navigationTitle("#\(item.number) \(item.title)")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if let url = URL(string: item.url) {
                Link(destination: url) { Image(systemName: "safari") }
            }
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
                Picker("Into (base)", selection: $base) { ForEach(branches, id: \.self) { Text($0).tag($0) } }
                Picker("From (compare)", selection: $head) { ForEach(branches, id: \.self) { Text($0).tag($0) } }
                TextField("Title (defaults to the branch)", text: $title)
                if let error { ErrorPill(text: error) }
            }
            .navigationTitle("New local PR")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Open PR") { Task { await create() } }
                        .buttonStyle(.glassProminent)
                        .disabled(base.isEmpty || head.isEmpty || base == head)
                }
            }
            .task {
                branches = (try? await model.lumo.get("/api/branches", ["repo": model.repo])) ?? []
                base = branches.first { $0 == "main" || $0 == "master" } ?? branches.first ?? ""
                head = branches.first { $0 != base } ?? ""
            }
        }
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
