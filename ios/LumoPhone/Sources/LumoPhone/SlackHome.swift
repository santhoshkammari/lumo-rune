import SwiftUI

extension Channel: Conversation {}

/// Home, Slack-style: aubergine header, tiles, collapsible Unreads / Channels / Agents sections, floating "+".
struct SlackHome: View {
    @Environment(AppModel.self) private var model
    @State private var path = NavigationPath()
    @AppStorage("home.sort") private var sort = SortMode.sections
    @AppStorage("home.filter") private var filter = HomeFilter.all
    @AppStorage("home.unreadsOnTop") private var unreadsOnTop = true
    @AppStorage("home.bannerHidden") private var bannerHidden = false
    @AppStorage("home.open.unreads") private var openUnreads = true
    @AppStorage("home.open.channels") private var openChannels = true
    @State private var busy: Set<Int> = []
    @State private var creatingChannel = false
    @State private var browsingChannels = false
    @State private var channelName = ""
    @State private var channelError: String?
    @State private var preferences = false
    @State private var counts = HomeCounts()
    @State private var countsAt: Date?
    @State private var error: String?
    @State private var deleting: Channel?

    var body: some View {
        NavigationStack(path: $path) {
            ScrollView {
                VStack(spacing: 0) {
                    header
                    if !bannerHidden { banner.padding(.horizontal, 16).padding(.top, 14) }
                    tiles
                    if let error = error ?? model.boardError { ErrorPill(text: error).padding(.horizontal).padding(.bottom, 8) }
                    sections
                    Color.clear.frame(height: 90)
                }
            }
            .scrollIndicators(.hidden)
            .overlay(alignment: .top) { floatingBar }
            .slackCanvas()
            .toolbar(.hidden, for: .navigationBar)
            .slackRoutes()
            // The sidebar's Jump-to rows push here, so Back lands on Home.
            .onChange(of: model.go) { _, route in
                guard let route else { return }
                model.go = nil
                var instant = Transaction()
                instant.disablesAnimations = true
                withTransaction(instant) { path = NavigationPath([route]) }
            }
            // Slack: a right swipe anywhere on Home opens the workspace sidebar. Home is the stack's
            // root, so there is no swipe-back here to fight.
            .simultaneousGesture(DragGesture(minimumDistance: 30).onEnded { g in
                let dx = g.translation.width, dy = g.translation.height
                if dx > 70 && abs(dy) < dx * 0.5 { withAnimation(.snappy(duration: 0.25)) { model.drawer = true } }
            })
            .refreshable { await reload(force: true) }
            .task {
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(3))
                    await refreshBusy()
                }
            }
            .onChange(of: path.count) { _, _ in Task { try? await Task.sleep(for: .milliseconds(600)); await reload() } }
            .task {
                while !Task.isCancelled {
                    await reload()
                    try? await Task.sleep(for: .seconds(8))
                }
            }
            .confirmationDialog(deleting.map { deleteTitle($0) } ?? "", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting) { c in
                Button(c.dm && model.member(c.title)?.kind == "agent" ? "Remove @\(c.title)" : "Delete", role: .destructive) { Task { await confirmDelete(c) } }
                Button("Cancel", role: .cancel) {}
            } message: { c in
                Text(c.dm && model.member(c.title)?.kind == "agent" ? "The agent is hidden and its DM archived. Adding it again brings both back." : "Its messages are deleted for good.")
            }
            .sheet(isPresented: $preferences) { PreferencesView() }
            .alert("Create Channel", isPresented: $creatingChannel) {
                TextField("e.g. plan-budget", text: $channelName).textInputAutocapitalization(.never).autocorrectionDisabled()
                Button("Cancel", role: .cancel) { channelName = "" }
                Button("Create") { Task { await createChannel() } }
            } message: {
                Text("Channels are where agents and you work on a topic.")
            }
            .alert("Couldn't create the channel", isPresented: Binding(get: { channelError != nil }, set: { if !$0 { channelError = nil } })) {
                Button("OK") { channelError = nil }
            } message: { Text(channelError ?? "") }
            .sheet(isPresented: $browsingChannels) {
                NavigationStack { BrowseChannels(picked: { c in browsingChannels = false; open(c) }) }
            }
        }
    }

    // MARK: Header

    private var header: some View {
        SlackHeader {
            HStack(spacing: 14) {
                Color.clear.frame(width: 52, height: 52)
                Text(model.active?.name ?? "Lumo")
                    .font(.system(size: 30, weight: .heavy)).foregroundStyle(Slack.strong).lineLimit(1).minimumScaleFactor(0.6)
                Spacer(minLength: 120)
            }
        }
    }

    /// Logo and the filter/avatar capsule stay put when the header scrolls away.
    private var floatingBar: some View {
        HStack {
            Button { withAnimation(.snappy) { model.drawer = true } } label: { WorkspaceLogo() }
                .buttonStyle(.plain)
                .accessibilityLabel("Workspaces")
            Spacer()
            HStack(spacing: 22) {
                Menu {
                    Button("Create Channel", systemImage: "plus.bubble") { then { creatingChannel = true } }
                    Button("Browse Channels", systemImage: "number") { then { browsingChannels = true } }
                } label: {
                    Image(systemName: "plus").font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(Slack.strong.opacity(0.8)).frame(width: 30, height: 38).contentShape(.rect)
                }
                .accessibilityLabel("Add channel")
                filterMenu
                VoiceButton(active: model.dictation.active || model.voiceSending,
                            holdStart: { model.voiceHoldStart() }, holdEnd: { model.voiceHoldEnd() })
                Button { preferences = true } label: { MeAvatar(size: 32) }.buttonStyle(.plain).accessibilityLabel("You")
            }
            .padding(.leading, 20).padding(.trailing, 7).frame(height: 48)
            .glassEffect(.regular.interactive(), in: .capsule)
        }
        .padding(.horizontal, 14)
        .padding(.top, 4)
    }

    private var filterMenu: some View {
        Menu {
            Menu {
                Picker("Sort by", selection: $sort) { ForEach(SortMode.allCases, id: \.self) { Text($0.rawValue).tag($0) } }
                Toggle("Unreads on top", isOn: $unreadsOnTop)
            } label: {
                Text("Sort by")
                Text(Slackish.sortSummary(sort, unreadsOnTop: unreadsOnTop))
            }
            Menu {
                Picker("Filter", selection: $filter) { ForEach(HomeFilter.allCases, id: \.self) { Text($0.rawValue).tag($0) } }
            } label: {
                Text("Filter")
                Text(filter.rawValue)
            }
        } label: {
            Image(systemName: "line.3.horizontal.decrease").font(.system(size: 18, weight: .medium)).foregroundStyle(Slack.strong)
                .frame(width: 30, height: 40).contentShape(.rect)
        }
        .accessibilityLabel("Sort and filter")
    }

    @ViewBuilder private var banner: some View {
        if model.reachable {
            TagBanner(tag: "LUMO", text: "Connected to \(model.active?.host ?? "your laptop")") { withAnimation { bannerHidden = true } }
        } else {
            TagBanner(tag: "OFFLINE", text: "Can't reach Lumo on \(model.active?.host ?? "your laptop")",
                      link: "Check the connection", linkAction: { model.drawer = true }) { withAnimation { bannerHidden = true } }
        }
    }

    private var tiles: some View {
        let cards = [
            TileCard(route: .sessions, symbol: "bolt.horizontal.circle", title: "Agents", subtitle: counts.working.map { "\($0) working" }),
            TileCard(route: .dash, symbol: "checkmark.circle", title: "To-dos", subtitle: counts.tasks.map { Slackish.plural($0, "item") }),
            TileCard(route: .prs, symbol: "arrow.triangle.pull", title: "PRs", subtitle: counts.prs.map { "\($0) open" }),
            TileCard(route: .code, symbol: "chevron.left.forwardslash.chevron.right", title: "Code", subtitle: counts.changes.map { Slackish.plural($0, "change") }),
            TileCard(route: .usage, symbol: "gauge.with.needle", title: "Usage", subtitle: "Limits"),
            TileCard(route: .fuel, symbol: "fuelpump", title: "Fuel", subtitle: counts.fuel.map(compact)),
            TileCard(route: .skills, symbol: "bookmark", title: "Skills", subtitle: counts.skills.map { Slackish.plural($0, "skill") }),
            TileCard(route: .automations, symbol: "clock.arrow.2.circlepath", title: "Auto", subtitle: counts.automations.map { "\($0) running" }),
        ]
        return LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 10), count: 4), spacing: 10) {
            ForEach(cards) { card in
                NavigationLink(value: card.route) {
                    SlackTile(symbol: card.symbol, title: card.title, subtitle: card.subtitle ?? "—")
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 20)
    }

    // MARK: Sections

    @ViewBuilder private var sections: some View {
        let layout = Slackish.layout(model.channels, sort: sort, filter: filter, unreadsOnTop: unreadsOnTop)
        if unreadsOnTop && !layout.unreads.isEmpty {
            group(title: "Unreads", symbol: nil, expanded: $openUnreads) {
                ForEach(layout.unreads) { conversationRow($0) }
            }
        }
        group(title: "Channels", symbol: "number", expanded: $openChannels, open: { path.append(Route.browse) }) {
            ForEach(layout.channels.filter { busy.contains($0.id) } + layout.channels.filter { !busy.contains($0.id) && $0.unread > 0 } + layout.channels.filter { !busy.contains($0.id) && $0.unread == 0 }) { conversationRow($0) }
        }
    }

    private func group<Content: View>(title: String, symbol: String?, expanded: Binding<Bool>, open: (() -> Void)? = nil,
                                      @ViewBuilder content: () -> Content) -> some View {
        VStack(spacing: 0) {
            SectionHeader(title: title, symbol: symbol, expanded: expanded, open: open).padding(.top, 8)
            if expanded.wrappedValue { content() }
            Color.clear.frame(height: 12)
        }
    }

    private func conversationRow(_ c: Channel) -> some View {
        NavigationLink(value: Route.channel(c)) {
            if c.dm {
                SidebarRow(title: model.member(c.title)?.display ?? c.title, bold: c.unread > 0,
                           count: c.unread) {
                    PersonAvatar(handle: c.title, size: 26)
                }
            } else {
                SidebarRow(title: c.name, bold: c.unread > 0 || busy.contains(c.id), count: c.unread, working: busy.contains(c.id)) {
                    Image(systemName: "number").font(.system(size: 19, weight: c.unread > 0 ? .bold : .regular))
                        .foregroundStyle(c.unread > 0 ? Slack.strong : Slack.muted)
                }
            }
        }
        .buttonStyle(.plain)
        .contextMenu { menu(c) }
    }

    /// Long-press options on a channel or DM row.
    @ViewBuilder private func menu(_ c: Channel) -> some View {
        let agent = c.dm && model.member(c.title)?.kind == "agent"
        Button("Open", systemImage: "arrow.up.right") { open(c) }
        Button("Copy name", systemImage: "doc.on.doc") { UIPasteboard.general.string = c.dm ? "@\(c.title)" : "#\(c.name)" }
        Button(c.dm ? "Clear conversation" : "Clear messages", systemImage: "eraser") { Task { await act("/api/channels/\(c.id)/clear") } }
        Divider()
        Button(agent ? "Remove agent" : c.dm ? "Delete conversation" : "Delete channel", systemImage: "trash", role: .destructive) { deleting = c }
    }

    private func act(_ path: String) async {
        do {
            let _: Done = try await model.lumo.post(path)
            UINotificationFeedbackGenerator().notificationOccurred(.success)
        } catch {
            self.error = error.localizedDescription
        }
        await model.refresh()
        await model.loadChannels()
    }

    private func deleteTitle(_ c: Channel) -> String {
        c.dm && model.member(c.title)?.kind == "agent" ? "Remove @\(c.title)?" : c.dm ? "Delete this conversation?" : "Delete #\(c.name)?"
    }

    private func confirmDelete(_ c: Channel) async {
        if c.dm && model.member(c.title)?.kind == "agent" {
            await act("/api/members/\(c.title)/delete")
        } else {
            await act("/api/channels/\(c.id)/delete")
        }
    }

    // MARK: Actions

    /// Waits for the menu to close; presenting an alert or sheet while it is still dismissing does nothing.
    private func then(_ next: @escaping @MainActor () -> Void) {
        Task {
            try? await Task.sleep(for: .milliseconds(350))
            next()
        }
    }

    private func createChannel() async {
        let n = Slackish.channelName(channelName)
        channelName = ""
        guard let n else { return }
        do {
            let made: OpenedDM = try await model.lumo.post("/api/channels", ["name": n])
            await model.loadChannels()
            open(model.channels.first { $0.id == made.id } ?? Channel(id: made.id, name: n, topic: "", dm: false, unread: 0))
        } catch {
            channelError = error.localizedDescription
        }
    }

    private func open(_ c: Channel) { path.append(Route.channel(c)) }

    /// Channels are cheap and poll often; the tile counts (git status, PRs) cost more and refresh every minute.
    /// Which channels have an agent working right now: all asked at once, so it stays quick.
    private func refreshBusy() async {
        let lumo = model.lumo
        let ids = model.channels.filter { !$0.dm }.map(\.id)
        let now = await withTaskGroup(of: Int?.self) { group in
            for id in ids {
                group.addTask {
                    let w: [String]? = try? await lumo.get("/api/channels/\(id)/working")
                    return (w?.isEmpty == false) ? id : nil
                }
            }
            var out = Set<Int>()
            for await id in group { if let id { out.insert(id) } }
            return out
        }
        if now != busy { withAnimation(.snappy) { busy = now } }
    }

    private func reload(force: Bool = false) async {
        await model.loadChannels()
        await refreshBusy()
        if force || countsAt.map({ Date().timeIntervalSince($0) > 60 }) ?? true {
            countsAt = Date()
            let fresh = await HomeCounts.load(model)
            if fresh != counts { counts = fresh }
        }
    }
}

/// The numbers on Home's tiles.
struct HomeCounts: Equatable, Sendable {
    var working: Int?
    var tasks: Int?
    var prs: Int?
    var changes: Int?
    /// Last 24 hours of tokens, for the Fuel tile.
    var fuel: Int?
    var skills: Int?
    var automations: Int?

    @MainActor static func load(_ model: AppModel) async -> HomeCounts {
        let lumo = model.lumo, repo = model.repo
        async let sessions: [Session]? = try? lumo.get("/api/sessions")
        async let tasks: [DashTask]? = try? lumo.get("/api/tasks", ["archive": "0"])
        async let prs: [LocalPR]? = repo.isEmpty ? nil : try? lumo.get("/api/prs", ["repo": repo])
        async let changes: [Change]? = repo.isEmpty ? nil : try? lumo.get("/api/changes", ["repo": repo, "tree": repo])
        async let fuel: Fuel? = try? lumo.get("/api/fuel", ["hours": "24"])
        async let skills: [Skill]? = try? lumo.get("/api/skills")
        async let automations: [Automation]? = try? lumo.get("/api/automations")
        return HomeCounts(working: await sessions?.count { $0.status == "working" },
                          tasks: await tasks?.count,
                          prs: await prs?.count { $0.status == "open" },
                          changes: await changes?.count,
                          fuel: await fuel?.tokens,
                          skills: await skills?.count,
                          automations: await automations?.filter { $0.status == "active" }.count)
    }
}

/// One tile in Home's grid: route, symbol, title and subtitle.
private struct TileCard: Identifiable {
    let route: Route
    let symbol: String
    let title: String
    let subtitle: String?
    var id: String { title }
}

/// Every channel, searchable.
struct BrowseChannels: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    var picked: ((Channel) -> Void)?
    @State private var query = ""

    var body: some View {
        let list = model.channels.filter { !$0.dm && Slackish.matches(query, $0.name, $0.topic) }
        List(list) { c in
            row(c).listRowBackground(Slack.background)
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .slackCanvas()
        .overlay { if list.isEmpty { ContentUnavailableView.search(text: query) } }
        .searchable(text: $query, prompt: "Search channels")
        .navigationTitle("Browse Channels")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if picked != nil { ToolbarItem(placement: .cancellationAction) { Button("Close", systemImage: "xmark") { dismiss() } } }
        }
    }

    @ViewBuilder private func row(_ c: Channel) -> some View {
        let label = HStack(spacing: 12) {
            HashTile(size: 30)
            VStack(alignment: .leading, spacing: 2) {
                Text(c.name).font(.body.weight(.semibold)).foregroundStyle(Slack.strong)
                if !c.topic.isEmpty { Text(c.topic).font(.subheadline).foregroundStyle(Slack.muted).lineLimit(1) }
            }
        }
        if let picked {
            Button { picked(c) } label: { label }.buttonStyle(.plain)
        } else {
            NavigationLink(value: Route.channel(c)) { label }
        }
    }
}

/// "+" and "Start a new message": pick a channel or an agent to write to.
struct NewMessageSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let opened: (Channel) -> Void
    @State private var query = ""
    @State private var error: String?

    var body: some View {
        NavigationStack {
            List {
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
                let agents = model.agents.filter { Slackish.matches(query, $0.handle, $0.display) }
                if !agents.isEmpty {
                    Section("Agents") {
                        ForEach(agents) { a in
                            Button { Task { await pick(a.handle) } } label: {
                                SidebarRow(title: a.display.isEmpty ? a.handle : a.display, bold: true) { Avatar(name: a.handle, size: 26) }
                            }
                            .buttonStyle(.plain)
                            .listRowInsets(EdgeInsets())
                        }
                    }
                }
                let channels = model.channels.filter { !$0.dm && Slackish.matches(query, $0.name) }
                if !channels.isEmpty {
                    Section("Channels") {
                        ForEach(channels) { c in
                            Button { dismiss(); opened(c) } label: {
                                SidebarRow(title: c.name, bold: true) { Image(systemName: "number").foregroundStyle(Slack.muted) }
                            }
                            .buttonStyle(.plain)
                            .listRowInsets(EdgeInsets())
                        }
                    }
                }
            }
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "To: an agent or #channel")
            .navigationTitle("New Message")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } } }
        }
    }

    private func pick(_ handle: String) async {
        do {
            let c = try await model.dm(with: handle)
            dismiss()
            opened(c)
        } catch {
            self.error = error.localizedDescription
        }
    }
}
