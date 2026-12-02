import SwiftUI

extension Channel: Conversation {}

/// Home, Slack-style: aubergine header, tiles, collapsible Unreads / Channels / DMs / Agents, floating "+".
struct SlackHome: View {
    @Environment(AppModel.self) private var model
    @State private var path = NavigationPath()
    @AppStorage("home.sort") private var sort = SortMode.sections
    @AppStorage("home.filter") private var filter = HomeFilter.all
    @AppStorage("home.unreadsOnTop") private var unreadsOnTop = true
    @AppStorage("home.bannerHidden") private var bannerHidden = false
    @AppStorage("home.open.unreads") private var openUnreads = true
    @AppStorage("home.open.channels") private var openChannels = true
    @AppStorage("home.open.dms") private var openDMs = true
    @State private var searching = false
    @State private var composing = false
    @State private var addingAgent = false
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
                    await reload()
                    try? await Task.sleep(for: .seconds(8))
                }
            }
            .sheet(isPresented: $composing) { NewMessageSheet { open($0) } }
            .sheet(isPresented: $searching) { SearchView() }
            .confirmationDialog(deleting.map { deleteTitle($0) } ?? "", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting) { c in
                Button(c.dm && model.member(c.title)?.kind == "agent" ? "Remove @\(c.title)" : "Delete", role: .destructive) { Task { await confirmDelete(c) } }
                Button("Cancel", role: .cancel) {}
            } message: { c in
                Text(c.dm && model.member(c.title)?.kind == "agent" ? "The agent is hidden and its DM archived. Adding it again brings both back." : "Its messages are deleted for good.")
            }
            .sheet(isPresented: $addingAgent) { AgentEditor(member: nil) }
            .sheet(isPresented: $preferences) { PreferencesView() }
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
                Button { searching = true } label: {
                    Image(systemName: "magnifyingglass").font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(Slack.strong.opacity(0.8)).frame(width: 30, height: 38)
                }
                .buttonStyle(.plain).accessibilityLabel("Search")
                filterMenu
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
        ScrollView(.horizontal) {
            HStack(spacing: 10) {
                tile(.sessions, "bolt.horizontal.circle", "Agents", counts.working.map { "\($0) working" })
                tile(.dash, "checkmark.circle", "To-dos", counts.tasks.map { Slackish.plural($0, "item") })
                tile(.prs, "arrow.triangle.pull", "PRs", counts.prs.map { "\($0) open" })
                tile(.code, "chevron.left.forwardslash.chevron.right", "Code", counts.changes.map { Slackish.plural($0, "change") })
                tile(.usage, "gauge.with.needle", "Usage", "Limits")
                tile(.fuel, "fuelpump", "Fuel", "Today")
                tile(.skills, "bookmark", "Skills", "Library")
            }
            .padding(.horizontal, 16).padding(.vertical, 2)
        }
        .scrollIndicators(.hidden)
        .padding(.vertical, 18)
        .overlay(alignment: .bottom) { Rectangle().fill(Slack.line).frame(height: 1) }
    }

    private func tile(_ route: Route, _ symbol: String, _ title: String, _ subtitle: String?) -> some View {
        NavigationLink(value: route) { SlackTile(symbol: symbol, title: title, subtitle: subtitle ?? "—") }
            .buttonStyle(.plain)
    }

    // MARK: Sections

    @ViewBuilder private var sections: some View {
        let layout = Slackish.layout(model.channels, sort: sort, filter: filter, unreadsOnTop: unreadsOnTop)
        if unreadsOnTop && !layout.unreads.isEmpty {
            group(title: "Unreads", symbol: nil, expanded: $openUnreads) {
                ForEach(layout.unreads) { conversationRow($0) }
            }
        }
        if filter != .dms {
            group(title: "Channels", symbol: "number", expanded: $openChannels, open: { path.append(Route.browse) }) {
                ForEach(layout.channels) { conversationRow($0) }
                AddChannelRow { open($0) }
            }
        }
        if filter != .channels {
            group(title: "Direct Messages", symbol: "bubble.left.and.bubble.right", expanded: $openDMs, open: { composing = true }) {
                if filter == .all {
                    NavigationLink(value: Route.dash) {
                        SidebarRow(title: "\(model.meName) (you)") { MeAvatar(size: 26) }
                    }
                    .buttonStyle(.plain)
                }
                ForEach(layout.dms) { conversationRow($0) }
                AddRow(title: "Start a new message") { composing = true }
            }
        }
        AddRow(title: "Add teammates") { addingAgent = true }.padding(.top, 6)
    }

    private func group<Content: View>(title: String, symbol: String?, expanded: Binding<Bool>, open: (() -> Void)? = nil,
                                      @ViewBuilder content: () -> Content) -> some View {
        VStack(spacing: 0) {
            SectionHeader(title: title, symbol: symbol, expanded: expanded, open: open).padding(.top, 8)
            if expanded.wrappedValue { content() }
            Rectangle().fill(Slack.line).frame(height: 1).padding(.top, 8)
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
                SidebarRow(title: c.name, bold: c.unread > 0, count: c.unread) {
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

    private func open(_ c: Channel) { path.append(Route.channel(c)) }

    /// Channels are cheap and poll often; the tile counts (git status, PRs) cost more and refresh every minute.
    private func reload(force: Bool = false) async {
        await model.loadChannels()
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

    @MainActor static func load(_ model: AppModel) async -> HomeCounts {
        let lumo = model.lumo, repo = model.repo
        async let sessions: [Session]? = try? lumo.get("/api/sessions")
        async let tasks: [DashTask]? = try? lumo.get("/api/tasks", ["archive": "0"])
        async let prs: [LocalPR]? = repo.isEmpty ? nil : try? lumo.get("/api/prs", ["repo": repo])
        async let changes: [Change]? = repo.isEmpty ? nil : try? lumo.get("/api/changes", ["repo": repo, "tree": repo])
        return HomeCounts(working: await sessions?.count { $0.status == "working" },
                          tasks: await tasks?.count,
                          prs: await prs?.count { $0.status == "open" },
                          changes: await changes?.count)
    }
}

/// "+ Add channel": a glass popover with Create Channel and Browse Channels.
struct AddChannelRow: View {
    @Environment(AppModel.self) private var model
    let opened: (Channel) -> Void
    @State private var popover = false
    @State private var creating = false
    @State private var browsing = false
    @State private var name = ""
    @State private var error: String?

    var body: some View {
        AddRow(title: "Add channel") { popover = true }
            .popover(isPresented: $popover, arrowEdge: .bottom) {
                VStack(spacing: 12) {
                    Button { then { creating = true } } label: { Text("Create Channel").frame(maxWidth: .infinity, minHeight: 34) }
                    Button { then { browsing = true } } label: { Text("Browse Channels").frame(maxWidth: .infinity, minHeight: 34) }
                }
                .font(.title3.weight(.medium))
                .buttonStyle(.glass)
                .buttonBorderShape(.capsule)
                .frame(width: 230)
                .padding(16)
                .presentationCompactAdaptation(.popover)
            }
            .alert("Create Channel", isPresented: $creating) {
                TextField("e.g. plan-budget", text: $name).textInputAutocapitalization(.never).autocorrectionDisabled()
                Button("Cancel", role: .cancel) { name = "" }
                Button("Create") { Task { await create() } }
            } message: {
                Text("Channels are where agents and you work on a topic.")
            }
            .alert("Couldn't create the channel", isPresented: Binding(get: { error != nil }, set: { if !$0 { error = nil } })) {
                Button("OK") { error = nil }
            } message: { Text(error ?? "") }
            .sheet(isPresented: $browsing) {
                NavigationStack { BrowseChannels(picked: { c in browsing = false; opened(c) }) }
            }
    }

    /// Closes the popover first; presenting an alert or sheet while it is still closing does nothing.
    private func then(_ next: @escaping @MainActor () -> Void) {
        popover = false
        Task {
            try? await Task.sleep(for: .milliseconds(350))
            next()
        }
    }

    private func create() async {
        let n = name.trimmingCharacters(in: .whitespaces)
        name = ""
        guard !n.isEmpty else { return }
        do {
            let made: OpenedDM = try await model.lumo.post("/api/channels", ["name": n])
            await model.loadChannels()
            opened(model.channels.first { $0.id == made.id } ?? Channel(id: made.id, name: n, topic: "", dm: false, unread: 0))
        } catch {
            self.error = error.localizedDescription
        }
    }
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
