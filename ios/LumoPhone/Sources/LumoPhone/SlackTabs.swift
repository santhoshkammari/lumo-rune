import SwiftUI

/// Header + chips row shared by DMs and Activity.
private struct ChipRow<T: Hashable>: View {
    let options: [T]
    let label: (T) -> String
    @Binding var selection: T

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(options, id: \.self) { o in
                    SlackChip(title: label(o), on: selection == o) { selection = o }
                }
            }
            .padding(.horizontal, 16)
        }
        .scrollIndicators(.hidden)
        .padding(.vertical, 12)
    }
}

// MARK: DMs

struct DMsView: View {
    @Environment(AppModel.self) private var model
    @State private var chip = Chip.all
    @State private var composing = false

    enum Chip: String, CaseIterable { case all = "All", unreads = "Unreads", agents = "Agents", humans = "People" }

    private func dms(_ latest: [Int: Slackish.Item]) -> [Channel] {
        model.channels.filter(\.dm)
            .filter { c in
                switch chip {
                case .all: true
                case .unreads: c.unread > 0
                case .agents: model.member(c.title)?.kind == "agent"
                case .humans: model.member(c.title)?.kind == "human"
                }
            }
            .sorted { (latest[$0.id]?.at ?? 0) > (latest[$1.id]?.at ?? 0) }
    }

    @State private var opened: Channel?

    var body: some View {
            ScrollView {
                VStack(spacing: 0) {
                    ChipRow(options: Chip.allCases, label: \.rawValue, selection: $chip)
                    let latest = Slackish.latest(model.feed)
                    let list = dms(latest)
                    if list.isEmpty { empty } else { ForEach(list) { row($0, last: latest[$0.id]) } }
                    Color.clear.frame(height: 90)
                }
            }
            .scrollIndicators(.hidden)
            .overlay(alignment: .bottomTrailing) { FloatingPlus { composing = true } }
            .slackCanvas()
            .navigationTitle("Direct messages")
            .navigationBarTitleDisplayMode(.inline)
            .navigationDestination(item: $opened) { ChannelScreen(channel: $0) }
            .refreshable { await model.loadFeed() }
            .task {
                while !Task.isCancelled {
                    await model.loadFeed()
                    try? await Task.sleep(for: .seconds(15))
                }
            }
            .sheet(isPresented: $composing) { NewMessageSheet { opened = $0 } }
    }

    private func row(_ c: Channel, last: Slackish.Item?) -> some View {
        let who = model.member(c.title)
        return NavigationLink(value: Route.channel(c)) {
            HStack(alignment: .top, spacing: 12) {
                PersonAvatar(handle: c.title, size: 44)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(who.map { $0.display.isEmpty ? $0.handle : $0.display } ?? c.title)
                            .font(.body.weight(c.unread > 0 ? .heavy : .bold)).foregroundStyle(Slack.strong).lineLimit(1)
                        Spacer(minLength: 4)
                        Text(Slackish.shortStamp(last?.at ?? 0)).font(.subheadline).foregroundStyle(Slack.muted)
                    }
                    Text(last.map { ($0.author == model.meHandle ? "You: " : "") + $0.body } ?? "Say hello to @\(c.title)")
                        .font(.subheadline).foregroundStyle(c.unread > 0 ? Slack.strong : Slack.muted).lineLimit(2)
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 10).contentShape(.rect)
        }
        .buttonStyle(.plain)
    }

    private var empty: some View {
        VStack(spacing: 18) {
            BubbleArt().padding(.top, 50)
            Text("Lumo is better when everyone's here").font(.title2.weight(.heavy)).foregroundStyle(Slack.strong)
                .multilineTextAlignment(.center)
            Text("Message an agent directly to hand it work in private.")
                .font(.body).foregroundStyle(Slack.muted).multilineTextAlignment(.center)
            Button { composing = true } label: {
                Text("Browse Agents").font(.body.weight(.bold)).foregroundStyle(Slack.onSend)
                    .frame(maxWidth: .infinity, minHeight: 50)
                    .background(Slack.green, in: .rect(cornerRadius: 10))
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 32)
    }
}

// MARK: Activity

struct ActivityView: View {
    @Environment(AppModel.self) private var model
    @State private var path = NavigationPath()
    @State private var chip = Slackish.ActivityFilter.all
    @State private var unreadsOnly = false
    /// Opened from More: the parent stack owns navigation, so no stack of our own and a normal back bar.
    var pushed = false

    var body: some View {
        if pushed {
            list.navigationTitle("Activity").navigationBarTitleDisplayMode(.inline)
        } else {
            NavigationStack(path: $path) { list.toolbar(.hidden, for: .navigationBar).slackRoutes() }
        }
    }

    private var list: some View {
        let items = Slackish.activity(model.feed, filter: chip, me: model.meHandle, unreadsOnly: unreadsOnly)
        return ScrollView {
                LazyVStack(spacing: 0) {
                    if !pushed { HeaderTitle(title: "Activity") }
                    ChipRow(options: Slackish.ActivityFilter.allCases, label: \.rawValue, selection: $chip)
                    if model.feedLoaded && items.isEmpty {
                        ContentUnavailableView("You're all caught up", systemImage: "bell",
                                               description: Text(unreadsOnly ? "No unread activity." : "Agent replies, mentions and threads show up here."))
                            .padding(.top, 60)
                    } else if !model.feedLoaded {
                        ProgressView().padding(.top, 60)
                    }
                    ForEach(items.prefix(200)) { row($0) }
                    Color.clear.frame(height: 110)
                }
            }
            .scrollIndicators(.hidden)
            .overlay(alignment: .bottom) {
                Button { withAnimation(.snappy) { unreadsOnly.toggle() } } label: {
                    Label("Unreads", systemImage: unreadsOnly ? "checkmark" : "envelope.badge")
                        .font(.body.weight(.semibold)).padding(.horizontal, 18).frame(height: 44)
                }
                .buttonStyle(.glass)
                .padding(.bottom, 14)
            }
            .slackCanvas()
            .refreshable { await model.loadFeed() }
            .task {
                while !Task.isCancelled {
                    await model.loadFeed()
                    try? await Task.sleep(for: .seconds(15))
                }
            }
    }

    private func row(_ i: Slackish.Item) -> some View {
        let channel = model.channels.first { $0.id == i.channelID }
            ?? Channel(id: i.channelID, name: i.channelName, topic: "", dm: i.dm, unread: 0)
        return NavigationLink(value: Route.channel(channel)) {
            HStack(alignment: .top, spacing: 12) {
                PersonAvatar(handle: i.author, size: 44)
                    .overlay(alignment: .bottomTrailing) {
                        Image(systemName: i.replies > 0 ? "bubble.left.fill" : i.dm ? "bubble.left.and.bubble.right.fill" : "at")
                            .font(.system(size: 10, weight: .bold)).foregroundStyle(Slack.strong)
                            .frame(width: 20, height: 20)
                            .background(Slack.aubergine, in: .circle)
                            .overlay(Circle().stroke(Slack.background, lineWidth: 2))
                            .offset(x: 5, y: 5)
                    }
                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text(Slackish.activityTitle(i, me: model.meHandle)).font(.body.weight(.bold)).foregroundStyle(Slack.strong).lineLimit(1)
                        Spacer(minLength: 4)
                        Text(Slackish.shortStamp(i.at)).font(.subheadline).foregroundStyle(Slack.muted)
                    }
                    Text(Slackish.activitySubtitle(i, me: model.meHandle)).font(.subheadline).foregroundStyle(Slack.muted)
                    Text(i.body).font(.subheadline).foregroundStyle(Slack.text).lineLimit(2)
                }
                if i.unread { Circle().fill(Slack.link).frame(width: 8, height: 8).padding(.top, 8) }
            }
            .padding(.horizontal, 16).padding(.vertical, 12).contentShape(.rect)
        }
        .buttonStyle(.plain)
    }
}

// MARK: More

struct MoreView: View {
    @Environment(AppModel.self) private var model
    @State private var path = NavigationPath()
    @State private var composing = false

    private let rows: [(Route, String, Color, String, String)] = [
        (.dms, "bubble.left.and.bubble.right", .blue, "Direct messages", "Private chats with your agents"),
        (.automations, "clock.arrow.2.circlepath", .purple, "Automations", "Timers, schedules and watches"),
        (.agents, "person.2", .purple, "Agents", "Add and tune your teammates"),
        (.skills, "bookmark", .teal, "Skills", "What your agents know how to do"),
        (.connections, "server.rack", .gray, "Workspaces", "Laptops this phone connects to"),
    ]

    var body: some View {
        NavigationStack(path: $path) {
            ScrollView {
                VStack(spacing: 0) {
                    HeaderTitle(title: "More")
                    ForEach(rows, id: \.3) { route, symbol, color, title, subtitle in
                        NavigationLink(value: route) {
                            HStack(spacing: 14) {
                                Image(systemName: symbol).font(.system(size: 19, weight: .medium)).foregroundStyle(Slack.strong)
                                    .frame(width: 40, height: 40).background(Slack.raised, in: .rect(cornerRadius: 10))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(title).font(.body.weight(.semibold)).foregroundStyle(Slack.strong)
                                    Text(subtitle).font(.subheadline).foregroundStyle(Slack.muted)
                                }
                                Spacer()
                                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(Slack.muted)
                            }
                            .padding(.horizontal, 16).padding(.vertical, 9).contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                    }
                    Color.clear.frame(height: 90)
                }
            }
            .scrollIndicators(.hidden)
            .overlay(alignment: .bottomTrailing) { FloatingPlus { composing = true } }
            .slackCanvas()
            .toolbar(.hidden, for: .navigationBar)
            .slackRoutes()
            .sheet(isPresented: $composing) { NewMessageSheet { path.append(Route.channel($0)) } }
        }
    }
}

// MARK: Search

struct SearchView: View {
    @Environment(AppModel.self) private var model
    @State private var path = NavigationPath()
    @State private var query = ""
    @FocusState private var focused: Bool
    @AppStorage("search.recent") private var recentRaw = ""
    /// The voice search uses the same on-device engine as the composer mic, bound to Kiwi's DM.
    @State private var dictation = Dictation()
    /// A long press ends with a release; ignore the tap that gesture may also report.
    @State private var lastHold = Date.distantPast
    private let voiceHandle = "kiwi"

    private var recent: [String] { recentRaw.split(separator: "\n").map(String.init) }
    private var kiwiHits: [Slackish.Item] {
        guard !query.trimmingCharacters(in: .whitespaces).isEmpty else { return [] }
        return Slackish.voiceSearch(model.feed, inDM: voiceHandle, query: query)
    }

    var body: some View {
        NavigationStack(path: $path) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    header
                    if dictation.active { voiceBar.padding(.horizontal, 16).padding(.top, 10) }
                    if query.trimmingCharacters(in: .whitespaces).isEmpty { idle } else { results }
                    Color.clear.frame(height: 90)
                }
            }
            .scrollIndicators(.hidden)
            .scrollDismissesKeyboard(.immediately)
            .slackCanvas()
            .toolbar(.hidden, for: .navigationBar)
            .slackRoutes()
            .onAppear { if path.isEmpty { focused = true } }
        }
    }

    /// Slack's X: put the keyboard away, forget the query, and go back to the tab you came from.
    private func close() {
        focused = false
        query = ""
        dictation.cancel()
        model.tab = model.lastTab
    }

    // MARK: Voice search

    /// Tap the mic to record and tap it again (or ✓) to finish. Holding it records until release.
    private func speak() { Task { await dictation.start() } }

    private func finishVoice() {
        Task { @MainActor in
            let text = await dictation.finish()
            guard !text.isEmpty else { return }
            query = text
            remember()
            focused = false
        }
    }

    private func voiceTap() {
        guard Date().timeIntervalSince(lastHold) > 0.6 else { return }
        if dictation.active { finishVoice() } else { speak() }
    }

    private func holdStart() {
        guard !dictation.active else { return }
        speak()
    }

    private func holdEnd() {
        lastHold = Date()
        if dictation.active { finishVoice() }
    }

    private var header: some View {
        SlackHeader {
            HStack(spacing: 10) {
                HStack(spacing: 8) {
                    VoiceSearchMic(active: dictation.active, tap: voiceTap, holdStart: holdStart, holdEnd: holdEnd)
                    TextField("", text: $query, prompt: Text("Search").foregroundStyle(Slack.strong.opacity(0.7)))
                        .foregroundStyle(Slack.strong).focused($focused).submitLabel(.search)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .onSubmit { remember() }
                }
                .padding(.horizontal, 14).frame(height: 44)
                .glassEffect(.regular, in: .capsule)
                Button(action: close) {
                    Image(systemName: "xmark").font(.body.weight(.semibold)).foregroundStyle(Slack.strong).frame(width: 44, height: 44)
                }
                .buttonStyle(.plain)
                .glassEffect(.regular.interactive(), in: .circle)
                .accessibilityLabel("Close search")
            }
        }
    }

    /// While recording, Kiwi's mascot stands in for the mic and the waves follow the voice.
    /// ✕ drops the recording, ✓ puts the words in the search field and runs the search.
    private var voiceBar: some View {
        HStack(spacing: 10) {
            Text(model.mascot(voiceHandle) ?? "🥝").font(.title3)
            if case .failed(let message) = dictation.phase {
                Text(message).font(.footnote).foregroundStyle(Slack.muted).lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                DotWave(history: dictation.history, phase: dictation.phase, color: Slack.strong)
                    .frame(maxWidth: .infinity).frame(height: 28)
            }
            Button {
                dictation.cancel()
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
            } label: {
                Image(systemName: "xmark").font(.system(size: 15, weight: .bold)).foregroundStyle(Slack.strong)
                    .frame(width: 36, height: 36).background(Slack.line, in: .circle)
            }
            .buttonStyle(.plain).accessibilityLabel("Cancel voice search")
            Button(action: finishVoice) {
                Image(systemName: "checkmark").font(.system(size: 15, weight: .bold)).foregroundStyle(Slack.onSend)
                    .frame(width: 36, height: 36).background(Slack.send, in: .circle)
            }
            .buttonStyle(.plain).accessibilityLabel("Search what I said")
        }
        .padding(.horizontal, 10).padding(.vertical, 5)
        .glassEffect(.regular, in: .capsule)
    }

    private func heading(_ title: String, _ tap: (() -> Void)? = nil) -> some View {
        Button { tap?() } label: {
            HStack(spacing: 4) {
                Text(title).font(.headline.weight(.bold)).foregroundStyle(Slack.strong)
                Image(systemName: "chevron.right").font(.footnote.weight(.bold)).foregroundStyle(Slack.muted)
                Spacer()
            }
            .padding(.horizontal, 16).padding(.top, 20).padding(.bottom, 6).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .disabled(tap == nil)
    }

    @ViewBuilder private var idle: some View {
        heading("Recent Searches", recent.isEmpty ? nil : { recentRaw = "" })
        if recent.isEmpty {
            Text("Searches you run show up here.").font(.subheadline).foregroundStyle(Slack.muted).padding(.horizontal, 16)
        }
        Text("Tap or hold the mic to speak a search — Kiwi's DM is searched too.")
            .font(.subheadline).foregroundStyle(Slack.muted).padding(.horizontal, 16).padding(.top, 4)
        ForEach(recent, id: \.self) { r in
            Button { query = r } label: {
                SidebarRow(title: r) { Image(systemName: "clock.arrow.circlepath").foregroundStyle(Slack.muted) }
            }
            .buttonStyle(.plain)
        }
        heading("Recent Files") { path.append(Route.code) }
        ForEach(model.channels.filter { !$0.dm }) { c in channelRow(c) }
        ForEach(model.agents) { a in agentRow(a) }
    }

    @ViewBuilder private var results: some View {
        let channels = model.channels.filter { !$0.dm && Slackish.matches(query, $0.name, $0.topic) }
        let agents = model.agents.filter { Slackish.matches(query, $0.handle, $0.display, $0.persona) }
        let messages = model.feed.filter { Slackish.matches(query, $0.body, $0.author) }.sorted { $0.at > $1.at }
        if channels.isEmpty && agents.isEmpty && messages.isEmpty {
            ContentUnavailableView.search(text: query).padding(.top, 40)
        }
        if !channels.isEmpty {
            heading("Channels")
            ForEach(channels) { channelRow($0) }
        }
        if !agents.isEmpty {
            heading("People & Agents")
            ForEach(agents) { agentRow($0) }
        }
        if !kiwiHits.isEmpty {
            heading("Kiwi · Voice Search")
            ForEach(kiwiHits.prefix(20)) { messageRow($0) }
        }
        if !messages.isEmpty {
            heading("Messages")
            ForEach(messages.prefix(50)) { messageRow($0) }
        }
    }

    private func messageRow(_ m: Slackish.Item) -> some View {
        let c = model.channels.first { $0.id == m.channelID } ?? Channel(id: m.channelID, name: m.channelName, topic: "", dm: m.dm, unread: 0)
        return Button { remember(); path.append(Route.channel(c)) } label: {
            HStack(alignment: .top, spacing: 12) {
                PersonAvatar(handle: m.author, size: 32)
                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text(model.member(m.author)?.display ?? m.author).font(.subheadline.weight(.bold)).foregroundStyle(Slack.strong)
                        Text(m.dm ? "Direct message" : "#\(m.channelName)").font(.caption).foregroundStyle(Slack.muted)
                        Spacer()
                        Text(Slackish.shortStamp(m.at)).font(.caption).foregroundStyle(Slack.muted)
                    }
                    Text(m.body).font(.subheadline).foregroundStyle(Slack.text).lineLimit(2)
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 8).contentShape(.rect)
        }
        .buttonStyle(.plain)
    }

    private func channelRow(_ c: Channel) -> some View {
        Button { remember(); path.append(Route.channel(c)) } label: {
            SidebarRow(title: c.name) { HashTile(size: 26) }
        }
        .buttonStyle(.plain)
    }

    private func agentRow(_ a: Member) -> some View {
        Button {
            remember()
            Task { if let c = try? await model.dm(with: a.handle) { path.append(Route.channel(c)) } }
        } label: {
            SidebarRow(title: "\(a.display.isEmpty ? a.handle : a.display) · Agent") { Avatar(name: a.handle, size: 26) }
        }
        .buttonStyle(.plain)
    }

    private func remember() {
        recentRaw = Slackish.pushRecent(recent, query).joined(separator: "\n")
    }
}

/// The search field's mic: one tap starts dictation and a second tap finishes it; holding
/// records until release. The long press is sequenced with the release so both gestures work
/// on the same control without starting two recordings.
struct VoiceSearchMic: View {
    let active: Bool
    let tap: () -> Void
    let holdStart: () -> Void
    let holdEnd: () -> Void

    var body: some View {
        Image(systemName: active ? "mic.fill" : "mic")
            .font(.system(size: 17, weight: .semibold))
            .foregroundStyle(active ? Slack.onSend : Slack.strong.opacity(0.8))
            .frame(width: 30, height: 34)
            .contentShape(.rect)
            .accessibilityLabel(active ? "Done recording" : "Dictate search")
            .gesture(
                LongPressGesture(minimumDuration: 0.35)
                    .onEnded { _ in holdStart() }
                    .sequenced(before: DragGesture(minimumDistance: 0))
                    .onEnded { value in
                        if case .second(true, _) = value { holdEnd() }
                    }
            )
            .simultaneousGesture(TapGesture().onEnded { tap() })
    }
}
