import SwiftUI

/// What a session's status looks like everywhere in the app.
enum SessionKind: String, CaseIterable {
    case all, needsInput = "needs input", working, unread, archived

    var label: String {
        switch self {
        case .all: "All"
        case .needsInput: "Needs you"
        case .working: "Working"
        case .unread: "Unread"
        case .archived: "Archived"
        }
    }

    var symbol: String? {
        switch self {
        case .all: nil
        case .needsInput: "hand.raised"
        case .working: "bolt"
        case .unread: "envelope.badge"
        case .archived: "archivebox"
        }
    }

    var color: Color {
        switch self {
        case .needsInput: .orange
        case .working: Slack.presence
        case .unread: Slack.link
        case .all, .archived: Slack.muted
        }
    }
}

/// OpenCode sessions, Slack-style like the DMs tab: chips to filter, one row per session with the
/// repo, status and time, swipe to stop, tap to talk to it.
struct AgentsView: View {
    @Environment(AppModel.self) private var model
    @State private var sessions: [Session] = []
    @State private var archived: [Session] = []
    @State private var loaded = false
    @State private var error: String?
    @State private var filter = SessionKind.all
    @State private var query = ""
    @State private var opened: Session?
    @State private var starting = false

    private func count(_ k: SessionKind) -> Int {
        switch k {
        case .all: sessions.count
        case .archived: 0
        default: sessions.count { $0.status == k.rawValue }
        }
    }

    /// Sessions that need you come first, then the newest.
    private var shown: [Session] {
        (filter == .archived ? archived : sessions)
            .filter { filter == .all || filter == .archived || $0.status == filter.rawValue }
            .filter { Slackish.matches(query, $0.title, $0.directory, $0.agent, $0.model) }
            .sorted { ($0.status == "needs input" ? 1 : 0, $0.updated) > ($1.status == "needs input" ? 1 : 0, $1.updated) }
    }

    var body: some View {
        let list = shown
        List {
            chips.listRowInsets(EdgeInsets()).listRowBackground(Slack.background).listRowSeparator(.hidden)
            if let error { ErrorPill(text: error).listRowBackground(Slack.background).listRowSeparator(.hidden) }
            ForEach(list) { s in
                NavigationLink(value: s) { SessionRow(session: s) }
                    .listRowBackground(Slack.background)
                    .listRowSeparatorTint(Slack.line)
                    .listRowInsets(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
                    .swipeActions(edge: .leading) {
                        if s.status == "unread" {
                            Button("Read", systemImage: "checkmark") { Task { await mark(s, "read") } }.tint(Slack.presence)
                        } else if s.status == "idle" {
                            Button("Unread", systemImage: "envelope.badge") { Task { await mark(s, "unread") } }.tint(Slack.link)
                        }
                    }
                    .swipeActions(edge: .trailing) {
                        if s.status == "working" {
                            Button("Stop", systemImage: "stop.fill", role: .destructive) { Task { await stop(s) } }
                        } else if s.status == "archived" {
                            Button("Unarchive", systemImage: "tray.and.arrow.up") { Task { await mark(s, "unarchive") } }.tint(Slack.link)
                        } else {
                            Button("Archive", systemImage: "archivebox") { Task { await mark(s, "archive") } }.tint(.gray)
                        }
                    }
                    .contextMenu {
                        Button("Copy title", systemImage: "doc.on.doc") { UIPasteboard.general.string = s.title }
                        if s.status == "unread" { Button("Mark as read", systemImage: "checkmark") { Task { await mark(s, "read") } } }
                        if s.status == "idle" { Button("Mark as unread", systemImage: "envelope.badge") { Task { await mark(s, "unread") } } }
                        if s.status == "archived" {
                            Button("Unarchive", systemImage: "tray.and.arrow.up") { Task { await mark(s, "unarchive") } }
                        } else if s.status != "working" {
                            Button("Archive", systemImage: "archivebox") { Task { await mark(s, "archive") } }
                        }
                        if s.status == "working" { Button("Stop", systemImage: "stop.fill", role: .destructive) { Task { await stop(s) } } }
                    }
            }
            if loaded && list.isEmpty {
                ContentUnavailableView(filter == .needsInput ? "Nothing needs you" : filter == .archived ? "Nothing archived" : "No sessions",
                                       systemImage: "bolt.horizontal.circle",
                                       description: Text(filter == .all ? "Tap + to start an agent on a repo." : "Try another filter."))
                    .listRowBackground(Slack.background).listRowSeparator(.hidden)
            } else if !loaded {
                ProgressView().frame(maxWidth: .infinity).padding(30).listRowBackground(Slack.background).listRowSeparator(.hidden)
            }
            Color.clear.frame(height: 70).listRowBackground(Slack.background).listRowSeparator(.hidden)
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .slackCanvas()
        .animation(.snappy, value: list.map(\.id))
        .searchable(text: $query, prompt: "Search sessions")
        .navigationTitle("Sessions")
        .navigationSubtitle(count(.working) > 0 ? "\(count(.working)) working" : "")
        .navigationBarTitleDisplayMode(.inline)
        .navigationDestination(for: Session.self) { SessionView(session: $0) }
        .navigationDestination(item: $opened) { SessionView(session: $0) }
        .overlay(alignment: .bottomTrailing) { FloatingPlus { starting = true } }
        .sheet(isPresented: $starting) {
            NewSessionView { session in
                Task { await load() }
                opened = session
            }
        }
        .refreshable { await load() }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    private var chips: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(SessionKind.allCases, id: \.self) { k in
                    let n = count(k)
                    SlackChip(title: k != .all && n > 0 ? "\(k.label) \(n)" : k.label, symbol: k.symbol, on: filter == k) {
                        withAnimation(.snappy) { filter = k }
                        if k == .archived { Task { await load() } }
                    }
                }
            }
            .padding(.horizontal, 16)
        }
        .scrollIndicators(.hidden)
        .padding(.vertical, 10)
    }

    private func load() async {
        guard model.connected else { return }
        do {
            let fresh: [Session] = try await model.lumo.get("/api/sessions")
            if fresh != sessions { sessions = fresh }
            if filter == .archived {
                let old: [Session] = try await model.lumo.get("/api/sessions", ["archived": "1"])
                if old != archived { archived = old }
            }
            loaded = true
            if error != nil { error = nil }
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// read / unread / archive / unarchive, all kept by OpenCode (and Lumo's shared unread flag),
    /// so the desktop shows the same state.
    private func mark(_ s: Session, _ op: String) async {
        do { try await model.lumo.run("/api/sessions/\(s.id)/\(op)") } catch { self.error = error.localizedDescription }
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        await load()
        if op == "unarchive" || filter == .archived {
            archived = (try? await model.lumo.get("/api/sessions", ["archived": "1"])) ?? archived
        }
    }

    private func stop(_ s: Session) async {
        do { try await model.lumo.run("/api/sessions/\(s.id)/stop") } catch { self.error = error.localizedDescription }
        await load()
    }
}

/// A session like a DM row: repo avatar with a status dot, bold title when it needs you, time, then
/// "repo · agent · model" and what it is doing.
struct SessionRow: View {
    let session: Session

    var body: some View {
        let repo = (session.directory as NSString).lastPathComponent
        let kind = SessionKind(rawValue: session.status).flatMap { $0 == .archived ? nil : $0 }
        HStack(alignment: .top, spacing: 12) {
            Avatar(name: repo, size: 44)
                .overlay(alignment: .bottomTrailing) {
                    if let kind {
                        Circle().fill(kind.color).frame(width: 14, height: 14)
                            .overlay(Circle().stroke(Slack.background, lineWidth: 2.5))
                            .offset(x: 3, y: 3)
                    }
                }
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    Text(session.title.isEmpty ? "New session" : session.title)
                        .font(.body.weight(kind == nil ? .semibold : .heavy)).foregroundStyle(Slack.strong).lineLimit(1)
                    Spacer(minLength: 4)
                    Text(Slackish.shortStamp(session.updated)).font(.subheadline).foregroundStyle(Slack.muted)
                }
                Text([repo, session.agent, session.model].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.subheadline).foregroundStyle(Slack.muted).lineLimit(1)
                if let kind {
                    HStack(spacing: 5) {
                        if let symbol = kind.symbol {
                            Image(systemName: symbol).symbolEffect(.pulse, isActive: kind == .working)
                        }
                        Text(kind == .needsInput ? "Waiting for your answer" : kind == .working ? "Working…" : "New reply")
                    }
                    .font(.footnote.weight(.semibold)).foregroundStyle(kind.color)
                } else if session.status == "idle" {
                    Label("Done · read", systemImage: "checkmark")
                        .font(.footnote).foregroundStyle(Slack.muted)
                }
            }
        }
        .contentShape(.rect)
    }
}

/// A session as a Slack conversation: the agent's replies and tool steps as messages, your prompts
/// as yours, "build is working" while it runs, and the same composer as channels.
struct SessionView: View {
    @Environment(AppModel.self) private var model
    let session: Session
    @State private var messages: [BoardMessage] = []
    @State private var loaded = false
    @State private var working = false
    @State private var error: String?
    @State private var draft = ""
    @State private var reported = false
    @FocusState private var focused: Bool
    @Environment(\.scenePhase) private var phase

    private var agent: String { session.agent.isEmpty ? "build" : session.agent }
    private var repo: String { (session.directory as NSString).lastPathComponent }

    var body: some View {
        SlackThread(messages: messages, loaded: loaded, waiting: working ? agent : nil, placeholder: "Message \(agent)",
                    error: error, draft: $draft, focused: $focused) { text in
            Task { await send(text) }
        } header: {
            VStack(alignment: .leading, spacing: 10) {
                Avatar(name: repo, size: 64)
                Text(session.title.isEmpty ? "New session" : session.title).font(.title2.weight(.heavy)).foregroundStyle(Slack.strong)
                Text("An OpenCode session in \(repo)\(session.model.isEmpty ? "" : " on \(session.model)"). Messages here go straight to the agent.")
                    .font(.body).foregroundStyle(Slack.muted)
            }
            .padding(.horizontal, 16).padding(.top, 20).padding(.bottom, 8)
        }
        .toolbar(.hidden, for: .tabBar)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                NavCapsule(title: session.title.isEmpty ? "Session" : session.title,
                           subtitle: working ? "Working…" : "\(repo) · \(agent)", tap: {}) { Avatar(name: repo, size: 26) }
            }
            if working {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Stop", systemImage: "stop.fill") { Task { await stop() } }.tint(.red)
                }
            }
        }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(working ? 2 : 6))
            }
        }
    }

    /// Transcript lines have no times, so each shows the session's last update.
    private func load() async {
        do {
            let t: Transcript = try await model.lumo.get("/api/sessions/\(session.id)/messages")
            let at = session.updated
            let fresh = t.messages.enumerated().map { i, m in
                let steps = m.tools.map { "› `\($0.name)` \($0.title)" }
                let body = ([m.text.trimmingCharacters(in: .whitespacesAndNewlines)].filter { !$0.isEmpty } + steps).joined(separator: "\n")
                return BoardMessage(id: i + 1, author: m.role == "user" ? model.meHandle : m.role == "shell" ? "shell" : agent,
                                    body: body.isEmpty ? "…" : body, at: at, replies: 0)
            }
            if fresh != messages { messages = fresh }
            // Seen, as OpenCode Desktop counts it: opened, and again each time a turn finishes
            // while this screen is up and the app is in front.
            if !t.working && (!reported || working) && phase == .active {
                reported = (try? await model.lumo.run("/api/sessions/\(session.id)/read")) != nil
            }
            if working != t.working { working = t.working }
            loaded = true
            if error != nil { error = nil }
        } catch {
            self.error = error.localizedDescription
            loaded = true
        }
    }

    private func send(_ text: String) async {
        messages.append(BoardMessage(id: -(messages.count + 1), author: model.meHandle, body: text, at: Date().timeIntervalSince1970, replies: 0))
        working = true
        do {
            try await model.lumo.run("/api/sessions/\(session.id)/prompt", ["text": text])
        } catch {
            self.error = error.localizedDescription
        }
        await load()
    }

    private func stop() async {
        try? await model.lumo.run("/api/sessions/\(session.id)/stop")
        await load()
    }
}

private struct NewSession: Decodable, Sendable {
    let id: String
    let title: String
    let directory: String
}

/// Start an agent on a repo, optionally with its first message.
struct NewSessionView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let started: (Session) -> Void
    @State private var directory = ""
    @State private var prompt = ""
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Picker(selection: $directory) {
                    ForEach(model.repos) { Text($0.name).tag($0.path) }
                } label: {
                    Label("Repo", systemImage: "folder")
                }
                Section("First message") {
                    TextField("What should the agent do?", text: $prompt, axis: .vertical)
                        .lineLimit(3...8)
                }
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
            }
            .navigationTitle("New session")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Start", systemImage: "arrow.up") { Task { await start() } }
                        .disabled(directory.isEmpty || busy)
                }
            }
            .onAppear { directory = model.repo.isEmpty ? model.repos.first?.path ?? "" : model.repo }
        }
        .presentationDetents([.medium, .large])
    }

    private func start() async {
        busy = true
        defer { busy = false }
        do {
            let s: NewSession = try await model.lumo.post("/api/sessions", ["directory": directory])
            let text = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty {
                try await model.lumo.run("/api/sessions/\(s.id)/prompt", ["text": text])
            }
            dismiss()
            started(Session(id: s.id, title: s.title, directory: s.directory, updated: Date().timeIntervalSince1970,
                            status: text.isEmpty ? "idle" : "working", model: "", agent: ""))
        } catch {
            self.error = error.localizedDescription
        }
    }
}
