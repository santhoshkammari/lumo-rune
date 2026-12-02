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
    /// Slack shell: workspace drawer, shared channels and the message feed behind Activity, DMs and Search.
    var drawer = false
    /// A keyboard is on screen: the bottom bar steps aside and the room reserved for it collapses.
    var typing = false
    /// The selected tab, and the last screen tab (the bottom mic is an action, not a screen).
    var tab = "home" { didSet { if tab != "search" && tab != "voice" { lastTab = tab } } }
    var lastTab = "home"
    /// A screen the sidebar or a notification asked for; Home pushes it and clears this.
    var go: Route?
    /// The channel on screen; no banners for it.
    var viewing: Int?
    var me: Member?
    var channels: [Channel] = []
    var feed: [Slackish.Item] = []
    var feedLoaded = false
    var boardError: String?
    /// The bottom-bar mic listens here; the listening bar is drawn at app root.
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

    /// A tap on the mic tab records, a second tap finishes and sends. A hold is guarded by
    /// lastHold so the tab selection that follows a release cannot finish it twice.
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

    var body: some View {
        @Bindable var model = model
        // The drawer's close drag lives on the drawer and the dimmed app only. A drag on the whole
        // app would fight the system swipe-back and every horizontal scroll.
        let close = DragGesture(minimumDistance: 20).onEnded { g in
            if g.translation.width < -50 { withAnimation(.snappy(duration: 0.25)) { model.drawer = false } }
        }
        ZStack(alignment: .leading) {
            // The system tab bar cannot be resized, so every tab hides it and the app draws
            // BottomTabBar as the tab root's bottom inset instead. Home puts its own bar inside
            // SlackHome's NavigationStack, where its stack is created.
            TabView(selection: $model.tab) {
                Tab("Home", systemImage: "house", value: "home") { SlackHome() }
                Tab("Activity", systemImage: "bell", value: "activity") {
                    NavigationStack {
                        ActivityView(pushed: true, tabBar: true)
                            .bottomBar()
                            .toolbar(.hidden, for: .tabBar)
                            .slackRoutes()
                    }
                }
                Tab("Dash", systemImage: "checkmark.circle", value: "dash") {
                    // Dash has its own bottom bar, so it places the tab bar itself (below the filters).
                    NavigationStack { DashView().slackRoutes() }
                }
            }
            .tint(Slack.tabTint)
            .offset(x: model.drawer ? Slack.drawerWidth * 0.86 : 0)
            .overlay {
                if model.drawer {
                    Color.black.opacity(0.45).ignoresSafeArea()
                        .offset(x: Slack.drawerWidth * 0.86)
                        .onTapGesture { withAnimation(.snappy(duration: 0.25)) { model.drawer = false } }
                        .gesture(close)
                        .transition(.opacity)
                }
            }
            if model.drawer {
                WorkspaceDrawer()
                    .frame(width: Slack.drawerWidth)
                    .gesture(close)
                    .transition(.move(edge: .leading))
                    .zIndex(1)
            }
        }
        .overlay(alignment: .top) { VoiceBar().padding(.top, 58) }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in model.typing = true }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in model.typing = false }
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

/// The app's own bottom bar: Home, Activity, Dash and the mic in a glass capsule. There is no
/// public way to resize the system tab bar, so the tab contents hide it and this takes its place.
/// It sits as a bottom safe-area inset on each tab's root, so a pushed screen covers it just like
/// the system bar, and the drawer's offset carries it with the tab content.
struct BottomTabBar: View {
    /// Share of the screen the bar spans. The four destinations split it evenly.
    static let widthFraction: CGFloat = 0.80
    /// The capsule's shape, taken from its own width: 19% of it (59pt at 80% of a 390pt screen),
    /// held between 52 and 64pt so small and large phones stay sane, then grown by Dynamic Type.
    private static let heightFraction: CGFloat = 0.19
    private static let minHeight: CGFloat = 52
    private static let maxHeight: CGFloat = 64
    /// The gap the capsule keeps above the bottom safe area, and the room a screen reserves for it.
    static let gap: CGFloat = 8
    static func room(scale: CGFloat) -> CGFloat { maxHeight * scale + gap }
    private static let tabs = [
        BarTab(id: "home", title: "Home", symbol: "house", solid: "house.fill"),
        BarTab(id: "activity", title: "Activity", symbol: "bell", solid: "bell.fill"),
        BarTab(id: "dash", title: "Dash", symbol: "checkmark.circle", solid: "checkmark.circle.fill"),
    ]

    @Environment(AppModel.self) private var model
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    /// Dynamic Type multiplier for the capsule; the room reserved for it grows with the text.
    @ScaledMetric(relativeTo: .caption2) private var textScale: CGFloat = 1

    private var micOn: Bool { model.dictation.active || model.voiceSending }

    var body: some View {
        Group {
            if model.typing {
                Color.clear.frame(height: 0)
            } else {
                GeometryReader { proxy in
                    let width = proxy.size.width * Self.widthFraction
                    // One container keeps the tab bar's own glass shapes sampling together.
                    GlassEffectContainer {
                        HStack(spacing: 0) {
                            ForEach(Self.tabs) { tab in
                                let on = model.tab == tab.id
                                Button { model.tab = tab.id } label: {
                                    BarLabel(title: tab.title, symbol: on ? tab.solid : tab.symbol, on: on)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel(tab.title)
                                .accessibilityAddTraits(on ? .isSelected : [])
                            }
                            mic
                        }
                        .frame(width: width, height: height(for: width))
                        .modifier(BarSurface(reduced: reduceTransparency))
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                }
                .frame(height: Self.maxHeight * textScale)
                .padding(.bottom, Self.gap)
            }
        }
    }

    /// The capsule's height comes from its own width, never a fixed pt value, so it keeps the
    /// phone's proportions; the clamped result is then grown by Dynamic Type.
    private func height(for width: CGFloat) -> CGFloat {
        min(max(width * Self.heightFraction, Self.minHeight), Self.maxHeight) * textScale
    }

    /// A tap records and a second tap sends; holding records from 0.35 s and releasing sends.
    /// The model's lastHold guard keeps a hold's release from being counted as a tap too.
    private var mic: some View {
        Button { Task { await model.voiceTap() } } label: {
            BarLabel(title: micOn ? "Done" : "Voice", symbol: micOn ? "mic.fill" : "mic", on: micOn)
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
    }
}

/// A destination in the bar: the value it selects and the symbol for each state.
private struct BarTab: Identifiable {
    let id: String
    let title: String
    let symbol: String
    let solid: String
}

/// One destination: symbol over its caption, tinted while it is the screen on show.
private struct BarLabel: View {
    let title: String
    let symbol: String
    let on: Bool

    var body: some View {
        VStack(spacing: 2) {
            Image(systemName: symbol)
                .font(.system(size: 18, weight: on ? .semibold : .regular))
                .frame(height: 20)
            Text(title)
                .font(.caption2.weight(on ? .semibold : .regular))
                .lineLimit(1).minimumScaleFactor(0.6)
        }
        .foregroundStyle(on ? Slack.tabTint : Slack.muted)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(.rect)
    }
}

/// Liquid Glass, or a solid card for anyone who turned transparency down.
private struct BarSurface: ViewModifier {
    let reduced: Bool

    func body(content: Content) -> some View {
        if reduced {
            // Fewer transparency: an opaque plane that still reads as chrome above the content.
            content
                .background(Slack.raised, in: .capsule)
                .overlay(Capsule().strokeBorder(
                    LinearGradient(colors: [.white.opacity(0.16), .white.opacity(0.03)],
                                   startPoint: .top, endPoint: .bottom), lineWidth: 1))
                .shadow(color: .black.opacity(0.35), radius: 10, y: 3)
        } else {
            content.glassEffect(.regular.interactive(), in: .capsule)
        }
    }
}

extension View {
    /// Floats the app's bottom bar over this screen. Only the scroll content's bottom margin moves,
    /// so the screen keeps its full frame and rows scroll *under* the glass, which is what the
    /// material samples. A safe area inset would reserve an empty strip instead, and the glass
    /// would sample nothing but the flat app background.
    func bottomBar() -> some View { modifier(BottomBarHost()) }
}

private struct BottomBarHost: ViewModifier {
    @Environment(AppModel.self) private var model
    @ScaledMetric(relativeTo: .caption2) private var textScale: CGFloat = 1

    func body(content: Content) -> some View {
        content
            .contentMargins(.bottom, model.typing ? 0 : BottomTabBar.room(scale: textScale), for: .scrollContent)
            .overlay(alignment: .bottom) { BottomTabBar() }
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
