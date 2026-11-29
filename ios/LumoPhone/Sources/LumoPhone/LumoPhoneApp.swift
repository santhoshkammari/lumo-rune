import SwiftUI

@main
struct LumoPhoneApp: App {
    @State private var model = AppModel()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .tint(Theme.accent)
        }
    }
}

/// A laptop running `lumo-rune serve`.
struct Connection: Codable, Identifiable, Hashable, Sendable {
    var id = UUID()
    var name: String
    var server: String
    var token: String

    var host: String { server.replacingOccurrences(of: "http://", with: "").replacingOccurrences(of: "https://", with: "") }
}

/// Saved connections, the active one, and the repo the Code and PR tabs show.
@MainActor @Observable
final class AppModel {
    var connections: [Connection] { didSet { save() } }
    var activeID: UUID? { didSet { save() } }
    var repo: String { didSet { UserDefaults.standard.set(repo, forKey: "repo") } }
    var repos: [Repo] = []
    var agents: [Member] = []
    var reachable = false

    init() {
        let d = UserDefaults.standard
        var list = (d.data(forKey: "connections")).flatMap { try? JSONDecoder().decode([Connection].self, from: $0) } ?? []
        if list.isEmpty, let token = d.string(forKey: "token"), !token.isEmpty {
            list = [Connection(name: "Laptop", server: d.string(forKey: "server") ?? "http://192.168.1.52:7744", token: token)]
        }
        connections = list
        activeID = d.string(forKey: "activeConnection").flatMap(UUID.init) ?? list.first?.id
        repo = d.string(forKey: "repo") ?? ""
    }

    var active: Connection? { connections.first { $0.id == activeID } ?? connections.first }
    var lumo: Lumo { Lumo(server: active?.server ?? "", token: active?.token ?? "") }
    var connected: Bool { active != nil }
    var repoName: String { repos.first { $0.path == repo }?.name ?? "Pick a repo" }

    func use(_ connection: Connection) {
        activeID = connection.id
        repos = []
        agents = []
        reachable = false
        Task { await refresh() }
    }

    func refresh() async {
        guard connected else { return }
        do {
            let list: [Repo] = try await lumo.get("/api/repos")
            repos = list
            reachable = true
            if !list.contains(where: { $0.path == repo }) { repo = list.first?.path ?? "" }
            let members: [Member] = try await lumo.get("/api/members")
            agents = members.filter { $0.kind == "agent" }
        } catch {
            reachable = false
        }
    }

    private func save() {
        let d = UserDefaults.standard
        d.set(try? JSONEncoder().encode(connections), forKey: "connections")
        d.set(activeID?.uuidString, forKey: "activeConnection")
    }
}

struct RootView: View {
    static let colors = ["home": Theme.lavender, "dash": Theme.rose, "prs": Theme.mint, "agents": Theme.orchid, "more": Theme.mauve]
    @Environment(AppModel.self) private var model
    @State private var tab = "home"

    var body: some View {
        TabView(selection: $tab) {
            Tab("Home", systemImage: "house", value: "home") { HomeView().accent(Theme.lavender) }
            Tab("Dash", systemImage: "checklist", value: "dash") { NavigationStack { DashView() }.accent(Theme.rose) }
            Tab("PRs", systemImage: "arrow.triangle.pull", value: "prs") { PRsView().accent(Theme.mint) }
            Tab("Agents", systemImage: "cpu", value: "agents") { AgentsView().accent(Theme.orchid) }
            Tab("More", systemImage: "ellipsis", value: "more") { MoreView().accent(Theme.mauve) }
        }
        .tint(Self.colors[tab] ?? Theme.lavender)
        .animation(.easeInOut(duration: 0.25), value: tab)
        .tabBarMinimizeBehavior(.onScrollDown)
        .id(model.activeID)
        .task(id: model.activeID) { await model.refresh() }
        .sheet(isPresented: .constant(!model.connected)) {
            ConnectionEditor(connection: nil, first: true).interactiveDismissDisabled()
        }
    }
}

/// Add or edit a connection. The first one is shown as a welcome screen.
struct ConnectionEditor: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let connection: Connection?
    var first = false
    @State private var name = ""
    @State private var server = "http://"
    @State private var token = ""

    var body: some View {
        NavigationStack {
            Form {
                if first {
                    Section {
                        VStack(spacing: 12) {
                            LumoMark(size: 88)
                            Text("Welcome to Lumo").font(.title2.weight(.bold))
                            Text("Connect to Lumo on your laptop over Wi-Fi.")
                                .font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                    }
                    .listRowBackground(Color.clear)
                }
                Section {
                    TextField("Name", text: $name)
                    TextField("http://192.168.1.52:7744", text: $server)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                    SecureField("Token", text: $token)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                } footer: {
                    Text("Run `lumo-rune serve` on the laptop. The token is in ~/.config/lumo/serve.token.")
                }
            }
            .navigationTitle(first ? "" : connection == nil ? "New Connection" : "Edit Connection")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if !first {
                    ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(first ? "Connect" : "Save", systemImage: "checkmark") { save() }
                        .disabled(token.isEmpty || server.count < 10)
                }
            }
            .onAppear {
                if let connection {
                    name = connection.name; server = connection.server; token = connection.token
                } else if name.isEmpty {
                    name = model.connections.isEmpty ? "Laptop" : "Laptop \(model.connections.count + 1)"
                    server = "http://192.168.1.52:7744"
                }
            }
        }
    }

    private func save() {
        let clean = Connection(id: connection?.id ?? UUID(), name: name.isEmpty ? "Laptop" : name,
                               server: server.trimmingCharacters(in: .whitespaces),
                               token: token.trimmingCharacters(in: .whitespacesAndNewlines))
        if let i = model.connections.firstIndex(where: { $0.id == clean.id }) {
            model.connections[i] = clean
        } else {
            model.connections.append(clean)
        }
        model.use(clean)
        dismiss()
    }
}
