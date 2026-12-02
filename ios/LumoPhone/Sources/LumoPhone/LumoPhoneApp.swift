import BackgroundTasks
import Combine
import SwiftUI

@main
struct LumoPhoneApp: App {
    @State private var model = AppModel()
    @AppStorage(AppTheme.key) private var theme = AppTheme.slate.rawValue
    @Environment(\.scenePhase) private var phase

    init() {
        let model = self.model
        BGTaskScheduler.shared.register(forTaskWithIdentifier: Notifier.refreshID, using: nil) { task in
            Notifier.scheduleBackground()
            let work = Task { @MainActor in
                await model.loadChannels()
                await Notifier.shared.check(model)
                task.setTaskCompleted(success: true)
            }
            task.expirationHandler = { work.cancel() }
        }
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .id(theme)
                .environment(model)
                .tint(Slack.strong)
                .preferredColorScheme(AppTheme.current.dark ? .dark : .light)
                .onChange(of: phase) { _, p in if p == .background { Notifier.scheduleBackground() } }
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
    var addingRepo = false
    /// A path or link tapped in a message, shown full screen.
    var opening: Opening?
    var agents: [Member] = [] { didSet { mascots = Mascot.assign(agents.map(\.handle)) } }
    /// Each agent's own animal; agents past the cast keep their letter avatar.
    var mascots: [String: String] = [:]
    func mascot(_ handle: String) -> String? { handle == "lumo" ? "🦉" : mascots[handle] }
    var reachable = false
    /// Slack shell: the system tab bar, shared channels and the message feed behind Activity, DMs and Search.
    /// The selected tab. The voice action is an action, not a screen, so it is never a tab.
    var tab = "home"
    /// A screen the sidebar or a notification asked for; Home pushes it and clears this.
    var go: Route?
    /// The channel on screen; no banners for it.
    var viewing: Int?
    var me: Member?
    var channels: [Channel] = []
    var feed: [Slackish.Item] = []
    var feedLoaded = false
    var boardError: String?
    /// The mic listens here; the listening bar is drawn at app root.
    var dictation = Dictation()
    var voiceSending = false
    var voiceError: String?
    private var lastHold = Date.distantPast
    /// Agents plus the human, for @mentions.
    var people: [Member] { (me.map { [$0] } ?? []) + agents }
    var meHandle: String { me?.handle ?? Theme.human }
    var meName: String { me.map { $0.display.isEmpty ? $0.handle : $0.display } ?? "You" }

    init() {
        let d = UserDefaults.standard
        var list = (d.data(forKey: "connections")).flatMap { try? JSONDecoder().decode([Connection].self, from: $0) } ?? []
        if list.isEmpty, let token = d.string(forKey: "token"), !token.isEmpty {
            list = [Connection(name: "Laptop", server: d.string(forKey: "server") ?? "http://", token: token)]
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
        channels = []
        feed = []
        feedLoaded = false
        reachable = false
        Task { await refresh() }
    }

    func refresh() async {
        guard connected else { return }
        do {
            let list: [Repo] = try await lumo.get("/api/repos")
            if list.map(\.path) != repos.map(\.path) { repos = list }
            if !reachable { reachable = true }
            if !list.contains(where: { $0.path == repo }) { repo = list.first?.path ?? "" }
            let members: [Member] = try await lumo.get("/api/members")
            let agents = members.filter { $0.kind == "agent" }
            if agents != self.agents { self.agents = agents }
            let missing = agents.filter { a in !channels.contains { $0.dm && $0.title == a.handle } }
            if !channels.isEmpty && !missing.isEmpty {
                for a in missing { let _: OpenedDM? = try? await lumo.post("/api/dms", ["handle": a.handle]) }
                await loadChannels()
            }
            let me = members.first { $0.kind == "human" }
            if me != self.me { self.me = me }
        } catch {
            if reachable { reachable = false }
        }
    }

    func loadChannels() async {
        guard connected else { return }
        do {
            let list: [Channel] = try await lumo.get("/api/channels")
            if list != channels { channels = list }
            if boardError != nil { boardError = nil }
            if !reachable { reachable = true }
        } catch {
            let message = error.localizedDescription
            if boardError != message { boardError = message }
        }
    }

    /// Every channel's messages, flattened, for Activity, DM previews and message search.
    func loadFeed() async {
        guard connected else { return }
        await loadChannels()
        let lumo = lumo, list = channels
        let items = await withTaskGroup(of: [Slackish.Item].self) { group in
            for c in list {
                group.addTask {
                    let msgs: [BoardMessage] = (try? await lumo.get("/api/channels/\(c.id)/messages")) ?? []
                    return msgs.map { m in
                        Slackish.Item(channelID: c.id, channelName: c.name, dm: c.dm, unread: c.unread > 0, messageID: m.id,
                                      author: m.author, body: m.body, at: m.at, replies: m.replies)
                    }
                }
            }
            var all: [Slackish.Item] = []
            for await part in group { all += part }
            return all
        }
        let sorted = items.sorted { ($0.at, $0.id) < ($1.at, $1.id) }
        if sorted != feed { feed = sorted }
        if !feedLoaded { feedLoaded = true }
    }

    /// Opens (creating if needed) the DM with an agent.
    func dm(with handle: String) async throws -> Channel {
        if let c = channels.first(where: { $0.dm && $0.title == handle }) { return c }
        let opened: OpenedDM = try await lumo.post("/api/dms", ["handle": handle])
        let c = Channel(id: opened.id, name: "dm-\(handle)", topic: "", dm: true, unread: 0)
        await loadChannels()
        return c
    }

    /// Home's mic: speech-to-text sent straight to Kiwi's DM, without opening the chat.
    func sendVoice(_ said: String) async throws {
        guard let body = Slackish.voiceBody(said) else { return }
        let c = try await dm(with: Slackish.voiceAgent)
        let _: Done = try await lumo.post("/api/channels/\(c.id)/messages", ["body": body])
        await refresh()
        await loadChannels()
    }

    private func finishVoice() async {
        let said = await dictation.finish()
        guard let body = Slackish.voiceBody(said), !voiceSending else { return }
        voiceSending = true
        do { try await sendVoice(body) } catch { voiceError = error.localizedDescription }
        voiceSending = false
    }

    /// A tap on the mic records, a second tap finishes and sends. A hold is guarded by lastHold
    /// so the release that follows a hold cannot finish it twice.
    func voiceTap() async {
        guard !voiceSending, Date().timeIntervalSince(lastHold) > 0.6 else { return }
        if dictation.active { await finishVoice() } else { voiceError = nil; await dictation.start() }
    }

    func voiceHoldStart() { guard !voiceSending, !dictation.active else { return }; voiceError = nil; Task { await dictation.start() } }

    func voiceHoldEnd() {
        lastHold = Date()
        if dictation.active { Task { await finishVoice() } }
    }

    func cancelVoice() { dictation.cancel(); voiceError = nil }

    func member(_ handle: String) -> Member? { people.first { $0.handle == handle } }

    private func save() {
        let d = UserDefaults.standard
        d.set(try? JSONEncoder().encode(connections), forKey: "connections")
        d.set(activeID?.uuidString, forKey: "activeConnection")
    }
}

struct RootView: View {
    @Environment(AppModel.self) private var model
    @State private var preferredColumn: NavigationSplitViewColumn = .detail

    var body: some View {
        @Bindable var model = model
        // The official split: the system sidebar (workspaces, repo, Preferences, Help) in the
        // leading column and the system TabView in the detail column. On iPhone the split is
        // compact: the detail column shows and a top-left toggle pushes the sidebar over it with
        // the system animation. The mic is a voice action, never a tab. Each tab gets its own
        // leading toggle because the detail column is a TabView of NavigationStacks: Home hides
        // its bar and carries the toggle in its floating bar; Activity and Dash carry the
        // explicit toggle in their toolbars, which is also where the system's auto-added
        // sidebarToggle is removed.
        return NavigationSplitView(preferredCompactColumn: $preferredColumn) {
            SidebarView()
        } detail: {
            TabView(selection: $model.tab) {
                Tab("Home", systemImage: "house", value: "home") { SlackHome(column: $preferredColumn) }
                Tab("Activity", systemImage: "bell", value: "activity") {
                    NavigationStack {
                        ActivityView(pushed: true)
                            .toolbar(removing: .sidebarToggle)
                            .toolbar {
                                ToolbarItem(placement: .topBarLeading) {
                                    SidebarToggleButton(column: $preferredColumn)
                                }
                                ToolbarItem(placement: .topBarTrailing) { VoiceButton() }
                            }
                            .slackRoutes()
                    }
                }
                Tab("Dash", systemImage: "checkmark.circle", value: "dash") {
                    NavigationStack {
                        DashView()
                            .toolbar(removing: .sidebarToggle)
                            .toolbar {
                                ToolbarItem(placement: .topBarLeading) {
                                    SidebarToggleButton(column: $preferredColumn)
                                }
                            }
                            .slackRoutes()
                    }
                }
            }
            .tint(Slack.tabTint)
            .overlay(alignment: .top) { VoiceBar().padding(.top, 58) }
            .background(Slack.background)
            .id(model.activeID)
            .task(id: model.activeID) {
                Notifier.shared.start(model)
                await model.refresh()
                await model.loadFeed()
                await Notifier.shared.check(model)
                // Agents made by other agents show up within seconds, here and on the desktop.
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(8))
                    await model.refresh()
                    await model.loadChannels()
                    await Notifier.shared.check(model)
                }
            }
            .sheet(isPresented: $model.addingRepo) { AddRepoSheet().opensLinks(model) }
            .fullScreenCover(item: $model.opening) { OpenerView(opening: $0) }
            .opensLinks(model)
            .sheet(isPresented: .constant(!model.connected)) {
                ConnectionEditor(connection: nil, first: true).interactiveDismissDisabled()
            }
        }
    }
}

/// A plain sidebar toggle for the detail column: system glyph, top-left, pushes the split's
/// leading column over the detail. The system back chevron pops it.
struct SidebarToggleButton: View {
    @Binding var column: NavigationSplitViewColumn

    var body: some View {
        Button { column = .sidebar } label: {
            Image(systemName: "sidebar.left")
                .font(.system(size: 18, weight: .regular))
        }
        .buttonStyle(.plain)
        .foregroundStyle(Slack.strong)
        .accessibilityLabel("Open sidebar")
    }
}

/// The listening bar at app root: Kiwi's mascot, the waves, and ✕ to drop the recording.
struct VoiceBar: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if model.dictation.active || model.voiceSending {
            HStack(spacing: 10) {
                Text(model.mascot(Slackish.voiceAgent) ?? "🥝").font(.title3)
                if model.voiceSending {
                    ProgressView()
                } else if case .failed(let message) = model.dictation.phase {
                    Text(message).font(.footnote).foregroundStyle(Slack.muted).lineLimit(2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    DotWave(history: model.dictation.history, phase: model.dictation.phase, color: Slack.strong)
                        .frame(maxWidth: .infinity).frame(height: 28)
                }
                Button { model.cancelVoice() } label: {
                    Image(systemName: "xmark").font(.system(size: 15, weight: .bold)).foregroundStyle(Slack.strong)
                        .frame(width: 36, height: 36).background(Slack.line, in: .circle)
                }
                .buttonStyle(.plain).accessibilityLabel("Cancel voice message")
            }
            .padding(.horizontal, 12).padding(.vertical, 6)
            .glassEffect(.regular, in: .capsule)
            .padding(.horizontal, 16)
        }
    }
}

/// The voice action: a glass circle that records speech to Kiwi's DM and sends it on the second
/// tap or hold-release. It is a control, not a destination, so it lives in the toolbar or the
/// floating header capsule — never in the tab bar.
struct VoiceButton: View {
    @Environment(AppModel.self) private var model
    /// Glass circle drawn on its own, or plain when it sits inside another glass shape (Home's capsule).
    var glass = true

    private var micOn: Bool { model.dictation.active || model.voiceSending }

    var body: some View {
        Button { Task { await model.voiceTap() } } label: {
            Image(systemName: micOn ? "mic.fill" : "mic")
                .font(.system(size: 18, weight: micOn ? .semibold : .regular))
                .foregroundStyle(micOn ? Slack.strong : Slack.muted)
                .frame(width: 40, height: 40)
                .contentShape(.circle)
        }
        .buttonStyle(.plain)
        .simultaneousGesture(
            LongPressGesture(minimumDuration: 0.35)
                .onEnded { _ in model.voiceHoldStart() }
                .sequenced(before: DragGesture(minimumDistance: 0))
                .onEnded { value in
                    if case .second(true, _) = value { model.voiceHoldEnd() }
                }
        )
        .accessibilityLabel(micOn ? "Done recording" : "Talk to Kiwi")
        .modifier(VoiceSurface(glass: glass))
    }
}

/// Liquid Glass ring when the button stands alone; nothing when it sits inside another glass shape.
struct VoiceSurface: ViewModifier {
    let glass: Bool

    func body(content: Content) -> some View {
        if glass { content.glassEffect(.regular.interactive(), in: .circle) } else { content }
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
                    TextField("https://lumo-….opentunnel… or http://laptop-ip:7744", text: $server)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                    SecureField("Token", text: $token)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                } footer: {
                    Text("Paste the URL `lumo-rune serve --remote` prints, and the token from ~/.config/lumo/serve.token on the laptop.")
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
                        .disabled(server.count < 10 || token.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            .onAppear {
                if let connection {
                    name = connection.name; server = connection.server; token = connection.token
                } else if name.isEmpty {
                    name = model.connections.isEmpty ? "Laptop" : "Laptop \(model.connections.count + 1)"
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
