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

/// The connection to the laptop and the repo the Code and PR tabs show, kept across launches.
@MainActor @Observable
final class AppModel {
    var server: String { didSet { UserDefaults.standard.set(server, forKey: "server") } }
    var token: String { didSet { UserDefaults.standard.set(token, forKey: "token") } }
    var repo: String { didSet { UserDefaults.standard.set(repo, forKey: "repo") } }
    var repos: [Repo] = []

    init() {
        let d = UserDefaults.standard
        server = d.string(forKey: "server") ?? "http://192.168.1.52:7744"
        token = d.string(forKey: "token") ?? ""
        repo = d.string(forKey: "repo") ?? ""
    }

    var lumo: Lumo { Lumo(server: server, token: token) }
    var connected: Bool { !token.isEmpty }
    var repoName: String { repos.first { $0.path == repo }?.name ?? "Pick a repo" }

    func loadRepos() async {
        guard connected, let list: [Repo] = try? await lumo.get("/api/repos") else { return }
        repos = list
        if !list.contains(where: { $0.path == repo }) {
            repo = list.first?.path ?? ""
        }
    }
}

struct RootView: View {
    @Environment(AppModel.self) private var model
    @State private var tab = "channels"

    var body: some View {
        TabView(selection: $tab) {
            Tab("Channels", systemImage: "bubble.left.and.bubble.right", value: "channels") { ChannelsView() }
            Tab("Code", systemImage: "chevron.left.forwardslash.chevron.right", value: "code") { CodeView() }
            Tab("PRs", systemImage: "arrow.triangle.pull", value: "prs") { PRsView() }
            Tab("Agents", systemImage: "cpu", value: "agents") { AgentsView() }
            Tab("More", systemImage: "ellipsis.circle", value: "more") { MoreView() }
        }
        .tabBarMinimizeBehavior(.onScrollDown)
        .task { await model.loadRepos() }
        .sheet(isPresented: .constant(!model.connected)) {
            ConnectView().interactiveDismissDisabled()
        }
    }
}

struct ConnectView: View {
    @Environment(AppModel.self) private var model
    @State private var server = ""
    @State private var token = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("http://192.168.1.52:7744", text: $server)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                    TextField("Token", text: $token)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .fontDesign(.monospaced)
                } header: {
                    Text("Laptop")
                } footer: {
                    Text("Run `lumo-rune serve` on the laptop; the token is in ~/.config/lumo/serve.token.")
                }
            }
            .navigationTitle("Connect to Lumo")
            .toolbar {
                Button("Connect") {
                    model.server = server
                    model.token = token.trimmingCharacters(in: .whitespacesAndNewlines)
                    Task { await model.loadRepos() }
                }
                .buttonStyle(.glassProminent)
                .disabled(token.isEmpty)
            }
            .onAppear {
                server = model.server
                token = model.token
            }
        }
    }
}
