import SwiftUI

/// OpenCode sessions on the laptop, grouped by status like the desktop's Agents space.
struct AgentsView: View {
    @Environment(AppModel.self) private var model
    @State private var sessions: [Session] = []
    @State private var error: String?
    @State private var opened: Session?

    private let order = ["needs input", "working", "unread", "idle"]

    var body: some View {
        NavigationStack {
            List {
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
                ForEach(order, id: \.self) { status in
                    let group = sessions.filter { $0.status == status }
                    if !group.isEmpty {
                        Section(status.capitalized) {
                            ForEach(group) { s in
                                NavigationLink(value: s) { SessionRow(session: s) }
                            }
                        }
                    }
                }
            }
            .navigationTitle("Agents")
            .navigationDestination(for: Session.self) { SessionView(session: $0) }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu("New session", systemImage: "plus") {
                        ForEach(model.repos) { repo in
                            Button(repo.name) { Task { await create(in: repo.path) } }
                        }
                    }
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

    private func create(in directory: String) async {
        do {
            let _: Done = try await model.lumo.post("/api/sessions", ["directory": directory])
            await load()
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct SessionRow: View {
    let session: Session

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: session.status == "working" ? "circle.dotted" : session.status == "needs input" ? "hand.raised.fill" : "sparkles")
                .foregroundStyle(session.status == "idle" ? Color.secondary : Theme.accent)
                .symbolEffect(.rotate, isActive: session.status == "working")
                .frame(width: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text(session.title.isEmpty ? "Untitled" : session.title)
                    .font(.callout.weight(session.status == "unread" ? .bold : .medium))
                    .lineLimit(1)
                Text("\((session.directory as NSString).lastPathComponent) · \(session.model) · \(timeLabel(session.updated))")
                    .font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
    }
}

struct SessionView: View {
    @Environment(AppModel.self) private var model
    let session: Session
    @State private var working = false

    var body: some View {
        let lumo = model.lumo
        ConversationView(
            placeholder: "Ask \(session.agent.isEmpty ? "build" : session.agent)…",
            load: {
                let t: Transcript = try await lumo.get("/api/sessions/\(session.id)/messages")
                working = t.working
                return t.messages.map { m in
                    let tools = m.tools.map { "\($0.status == "error" ? "✗" : $0.status == "done" ? "✓" : "…") \($0.name) \($0.title)" }
                    return ChatLine(id: m.id, author: m.role == "user" ? Theme.human : m.role == "shell" ? "shell" : (session.agent.isEmpty ? "build" : session.agent),
                                    body: m.text.isEmpty ? "_(tools only)_" : m.text, at: 0,
                                    detail: tools.suffix(6).joined(separator: "\n"))
                }
            },
            send: { text in try await lumo.run("/api/sessions/\(session.id)/prompt", ["text": text]) },
            busy: working
        )
        .navigationTitle(session.title.isEmpty ? "Session" : session.title)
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
