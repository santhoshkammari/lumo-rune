import SwiftUI

/// What a session's status looks like everywhere in the app.
enum SessionKind: String, CaseIterable {
    case needsInput = "needs input", working, unread, idle

    var label: String {
        switch self {
        case .needsInput: "Needs you"
        case .working: "Working"
        case .unread: "Unread"
        case .idle: "All"
        }
    }

    var symbol: String {
        switch self {
        case .needsInput: "hand.raised.fill"
        case .working: "bolt.fill"
        case .unread: "envelope.badge.fill"
        case .idle: "tray.full.fill"
        }
    }

    var color: Color {
        switch self {
        case .needsInput: .primary
        case .working: Color(uiColor: .systemGray)
        case .unread: .secondary
        case .idle: .gray
        }
    }
}

/// OpenCode sessions on the laptop: Reminders-style smart tiles on top, then the sessions.
struct AgentsView: View {
    @Environment(AppModel.self) private var model
    @State private var sessions: [Session] = []
    @State private var error: String?
    @State private var filter: SessionKind = .idle
    @State private var query = ""
    @State private var path = NavigationPath()
    @State private var starting = false

    private var shown: [Session] {
        sessions
            .filter { filter == .idle || $0.status == filter.rawValue }
            .filter { query.isEmpty || $0.title.localizedCaseInsensitiveContains(query) || $0.directory.localizedCaseInsensitiveContains(query) }
            .sorted { $0.updated > $1.updated }
    }

    var body: some View {
        NavigationStack(path: $path) {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    Grid(horizontalSpacing: 12, verticalSpacing: 12) {
                        ForEach([[SessionKind.needsInput, .working], [.unread, .idle]], id: \.self) { pair in
                            GridRow {
                                ForEach(pair, id: \.self) { kind in
                                    SmartTile(kind: kind, count: kind == .idle ? sessions.count : sessions.count { $0.status == kind.rawValue },
                                              selected: filter == kind) {
                                        withAnimation(.snappy) { filter = kind }
                                    }
                                }
                            }
                        }
                    }
                    if let error { ErrorPill(text: error) }
                    VStack(alignment: .leading, spacing: 8) {
                        Text(filter == .idle ? "Recent" : filter.label)
                            .font(.title3.weight(.bold))
                            .padding(.leading, 4)
                        VStack(spacing: 0) {
                            if shown.isEmpty {
                                Text(filter == .needsInput ? "Nothing is waiting on you." : "No sessions.")
                                    .foregroundStyle(.secondary)
                                    .frame(maxWidth: .infinity).padding(.vertical, 28)
                            }
                            ForEach(Array(shown.enumerated()), id: \.element.id) { i, s in
                                NavigationLink(value: s) {
                                    HStack {
                                        SessionRow(session: s)
                                        Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                                    }
                                    .padding(.horizontal, 14).padding(.vertical, 10)
                                    .contentShape(.rect)
                                }
                                .buttonStyle(.plain)
                                if i < shown.count - 1 { Divider().padding(.leading, 66) }
                            }
                        }
                        .background(Theme.card, in: .rect(cornerRadius: 22, style: .continuous))
                    }
                }
                .padding(.horizontal)
                .padding(.bottom, 20)
            }
            .background(Color(uiColor: .systemGroupedBackground))
            .canvas()
            .navigationTitle("Agents")
            .searchable(text: $query, prompt: "Sessions")
            .navigationDestination(for: Session.self) { SessionView(session: $0) }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("New session", systemImage: "square.and.pencil") { starting = true }
                }
            }
            .sheet(isPresented: $starting) {
                NewSessionView { session in
                    Task { await load() }
                    path.append(session)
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
    }

    private func load() async {
        guard model.connected else { return }
        do {
            sessions = try await model.lumo.get("/api/sessions")
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct SmartTile: View {
    let kind: SessionKind
    let count: Int
    let selected: Bool
    let tap: () -> Void

    var body: some View {
        Button(action: tap) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .top) {
                    Image(systemName: kind.symbol).font(.system(size: 15, weight: .semibold)).foregroundStyle(.primary)
                        .frame(width: 32, height: 32)
                        .glassEffect(.regular, in: .circle)
                    Spacer()
                    Text("\(count)").font(.system(.title, design: .rounded).weight(.bold)).contentTransition(.numericText())
                }
                Text(kind.label).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .contentShape(.rect(cornerRadius: 16))
            .background(Theme.card, in: .rect(cornerRadius: 16, style: .continuous))
            .overlay {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .stroke(selected ? kind.color : .clear, lineWidth: 2)
            }
        }
        .buttonStyle(.plain)
        .sensoryFeedback(.selection, trigger: selected)
    }
}

struct SessionRow: View {
    @Environment(\.accent) private var accent
    let session: Session

    var body: some View {
        let repo = (session.directory as NSString).lastPathComponent
        let kind = SessionKind(rawValue: session.status) ?? .idle
        HStack(spacing: 12) {
            Avatar(name: repo, size: 40, circle: true)
                .overlay(alignment: .bottomTrailing) {
                    if kind != .idle {
                        Circle().fill(kind.color)
                            .frame(width: 13, height: 13)
                            .overlay(Circle().stroke(Theme.card, lineWidth: 2.5))
                            .symbolEffect(.pulse, isActive: kind == .working)
                    }
                }
            VStack(alignment: .leading, spacing: 3) {
                HStack {
                    Text(session.title.isEmpty ? "New session" : session.title)
                        .font(.body.weight(kind == .unread || kind == .needsInput ? .bold : .regular))
                        .lineLimit(1)
                    Spacer()
                    Text(ago(session.updated)).font(.caption).foregroundStyle(.secondary)
                }
                HStack(spacing: 4) {
                    Text(repo)
                    if !session.model.isEmpty { Text("·"); Text(session.model) }
                    if kind == .needsInput { Spacer(); Chip(text: "Needs you", color: accent) }
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            }
        }
        .padding(.vertical, 2)
    }
}

struct SessionView: View {
    @Environment(AppModel.self) private var model
    let session: Session
    @State private var working = false

    var body: some View {
        let lumo = model.lumo
        let agent = session.agent.isEmpty ? "build" : session.agent
        ConversationView(
            placeholder: "Message \(agent)",
            style: .bubbles,
            load: {
                let t: Transcript = try await lumo.get("/api/sessions/\(session.id)/messages")
                working = t.working
                return t.messages.map { m in
                    ChatLine(id: m.id, author: m.role == "user" ? Theme.human : m.role == "shell" ? "shell" : agent,
                             body: m.text, at: 0, tools: m.tools)
                }
            },
            send: { text in try await lumo.run("/api/sessions/\(session.id)/prompt", ["text": text]) },
            busy: working
        )
        .canvas()
        .navigationTitle(session.title.isEmpty ? "Session" : session.title)
        .navigationSubtitle("\((session.directory as NSString).lastPathComponent) · \(agent)")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if working {
                Button("Stop", systemImage: "stop.fill") {
                    Task { try? await lumo.run("/api/sessions/\(session.id)/stop") }
                }
                .tint(.red)
            }
        }
    }
}

private struct NewSession: Decodable, Sendable {
    let id: String
    let title: String
    let directory: String
}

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
            .canvas()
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
