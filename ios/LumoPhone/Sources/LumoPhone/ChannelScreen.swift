import PhotosUI
import UniformTypeIdentifiers
import SwiftUI

/// What every Slack-style conversation shares: the header, day separators, grouped rows, a
/// "working…" line while an agent replies, and the composer pinned under it. New messages scroll
/// into view; a tap on the messages or a drag down puts the keyboard away.
struct SlackThread<Header: View>: View {
    let messages: [BoardMessage]
    let loaded: Bool
    var waiting: String?
    let placeholder: String
    var inChannel: Set<String> = []
    var error: String?
    @Binding var draft: String
    var focused: FocusState<Bool>.Binding
    /// Rewrites the draft into plain English (channels and DMs only); nil keeps Quick asks.
    var rewrite: (@MainActor (String) async throws -> String)? = nil
    let send: (String) -> Void
    @ViewBuilder var header: () -> Header
    @State private var scroll = ScrollPosition(edge: .bottom)
    @Environment(AppModel.self) private var model

    static func name(_ handle: String, _ model: AppModel) -> String {
        if handle == "lumo" { return "Lumo" }
        return model.member(handle).map { $0.display.isEmpty ? $0.handle : $0.display } ?? handle
    }

    var body: some View {
        let days = Slackish.daySeparators(messages.map(\.at))
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                header()
                if !loaded {
                    ProgressView().frame(maxWidth: .infinity).padding(24)
                } else if messages.isEmpty {
                    Text("No messages yet. Say hello 👋").font(.callout).foregroundStyle(Slack.muted).padding(16)
                }
                ForEach(Array(messages.enumerated()), id: \.element.id) { i, m in
                    if let label = days[i] { DaySeparator(label: label) }
                    let prev = i > 0 ? messages[i - 1] : nil
                    SlackMessageRow(message: m, compact: days[i] == nil
                        && Slackish.continues(prevAuthor: prev?.author, prevAt: prev?.at ?? 0, author: m.author, at: m.at),
                        showName: !inChannel.isEmpty)
                        .opacity(m.id < 0 ? 0.6 : 1)
                        .transition(.asymmetric(
                            insertion: .move(edge: .bottom).combined(with: .scale(scale: 0.85, anchor: .bottomTrailing)).combined(with: .opacity),
                            removal: .opacity))
                }
                Color.clear.frame(height: 10)
            }
            .animation(.spring(duration: 0.4, bounce: 0.25), value: messages.last?.id)
        }
        .scrollPosition($scroll)
        .defaultScrollAnchor(.bottom)
        .defaultScrollAnchor(.bottom, for: .sizeChanges)
        .scrollDismissesKeyboard(.interactively)
        .simultaneousGesture(TapGesture().onEnded { focused.wrappedValue = false })
        .onChange(of: messages.last?.id) { _, _ in
            withAnimation(.snappy(duration: 0.2)) { scroll.scrollTo(edge: .bottom) }
        }
        .onChange(of: focused.wrappedValue) { _, on in
            if on { withAnimation(.snappy(duration: 0.2)) { scroll.scrollTo(edge: .bottom) } }
        }
        .slackCanvas()
        .animation(.spring(duration: 0.45, bounce: 0.3), value: waiting)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                if let error { ErrorPill(text: error).padding(.bottom, 6) }
                if let waiting {
                    PeekingAgent(handle: waiting, name: Self.name(waiting, model))
                        .id(waiting)
                        .zIndex(1)
                        .transition(.opacity)
                }
                SlackComposer(placeholder: placeholder, draft: $draft, focused: focused, inChannel: inChannel, rewrite: rewrite, send: send)
            }
        }
    }
}

/// The glass capsule in a conversation's nav bar: icon, bold name, grey subtitle.
struct NavCapsule<Icon: View>: View {
    let title: String
    let subtitle: String
    let tap: () -> Void
    @ViewBuilder var icon: () -> Icon

    var body: some View {
        Button(action: tap) {
            HStack(spacing: 10) {
                icon()
                VStack(alignment: .leading, spacing: 0) {
                    Text(title).font(.subheadline.weight(.bold)).lineLimit(1)
                    Text(subtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            .padding(.trailing, 8)
            // A fixed width: toolbar items get their ideal size, and maxWidth alone collapses to the icon.
            .frame(width: 200, alignment: .leading)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
    }
}

/// A channel or DM. Uses the system back button, so the edge swipe (and iOS 26's full-screen
/// swipe) goes back.
struct ChannelScreen: View {
    @Environment(AppModel.self) private var model
    let channel: Channel
    @State private var messages: [BoardMessage] = []
    @State private var loaded = false
    @State private var error: String?
    @State private var draft = ""
    @FocusState private var focused: Bool
    @AppStorage("channel.tipHidden") private var tipHidden = false
    @State private var note = ""
    @State private var describing = false
    @State private var noteDraft = ""
    @State private var details = false
    @State private var huddle = false
    /// Agents the server says are mid-turn here; nil on servers without the endpoint.
    @State private var working: [String]?

    private var authors: Set<String> { Set(messages.map(\.author)) }
    private var who: Member? { channel.dm ? model.member(channel.title) : nil }
    private var title: String { channel.dm ? (who.map { $0.display.isEmpty ? $0.handle : $0.display } ?? channel.title) : channel.name }
    private var memberCount: Int { channel.dm ? 2 : max(1, authors.union([model.meHandle]).count) }
    private var waiting: String? {
        if let first = working?.first { return first }
        let last = messages.last
        let guess = Slackish.awaitedReply(lastAuthor: last?.author, lastBody: last?.body ?? "", lastAt: last?.at ?? 0, me: model.meHandle,
                                          dmWith: channel.dm ? channel.title : nil, agents: model.agents.map(\.handle))
        // With server truth, only guess for the few seconds before the turn's lock shows up.
        guard working != nil else { return guess }
        return Date().timeIntervalSince1970 - (last?.at ?? 0) < 8 ? guess : nil
    }

    var body: some View {
        SlackThread(messages: messages, loaded: loaded, waiting: waiting,
                    placeholder: channel.dm ? "Message \(title)" : "Message #\(channel.name)",
                    inChannel: channel.dm ? [] : authors, error: error, draft: $draft, focused: $focused,
                    rewrite: { [channel, model] text in
                        let out: Output = try await model.lumo.post("/api/rewrite", ["channel": String(channel.id), "body": text])
                        return out.output
                    }) { text in
            Task { await send(text) }
        } header: {
            welcome
        }
        .toolbar(.hidden, for: .tabBar)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                NavCapsule(title: title, subtitle: subtitle, tap: { details = true }) {
                    if channel.dm {
                        PersonAvatar(handle: channel.title, size: 26)
                    } else {
                        Image(systemName: "number").font(.system(size: 19, weight: .medium))
                    }
                }
            }
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button("Details", systemImage: "list.star") { details = true }
                Button("New session", systemImage: "headphones") { huddle = true }
            }
        }
        .alert("Add description", isPresented: $describing) {
            TextField("What's this channel about?", text: $noteDraft)
            Button("Cancel", role: .cancel) {}
            Button("Save") {
                note = noteDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                UserDefaults.standard.set(note, forKey: noteKey)
            }
        } message: { Text("Saved on this phone.") }
        .sheet(isPresented: $details) { ChannelDetails(channel: channel, messages: messages, title: title) { Task { await load() } } }
        .sheet(isPresented: $huddle) { NewSessionView { _ in huddle = false } }
        .onAppear { note = UserDefaults.standard.string(forKey: noteKey) ?? ""; model.viewing = channel.id }
        .onDisappear { if model.viewing == channel.id { model.viewing = nil } }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(waiting == nil ? 4 : 2))
            }
        }
    }

    private var noteKey: String { "channel.note.\(channel.id)" }

    private var subtitle: String {
        guard channel.dm else { return Slackish.channelSubtitle(members: memberCount, tabs: 2) }
        guard let who else { return "Direct message" }
        return who.kind == "agent" ? (who.model.isEmpty ? "Agent" : who.model) : "Direct message"
    }

    // MARK: Header

    private var welcome: some View {
        VStack(alignment: .leading, spacing: 16) {
            if channel.dm {
                PersonAvatar(handle: channel.title, size: 72)
                HStack(spacing: 8) {
                    Text(title).font(.title.weight(.heavy)).foregroundStyle(Slack.strong)
                }
                Text(who.map { $0.persona.isEmpty ? "This is your private conversation with @\($0.handle)." : $0.persona }
                     ?? "This conversation is just between you and @\(channel.title).")
                    .font(.body).foregroundStyle(Slack.muted).lineLimit(6)
            } else {
                Text("Welcome!").font(.title.weight(.heavy)).foregroundStyle(Slack.strong)
                Text(description).font(.body).foregroundStyle(Slack.muted)
                HStack(spacing: 12) {
                    OutlineTile(symbol: "pencil", title: note.isEmpty ? "Add description" : "Edit description") { noteDraft = note; describing = true }
                    OutlineTile(symbol: "person.badge.plus", title: "Add people") {
                        draft += (draft.isEmpty || draft.hasSuffix(" ") ? "" : " ") + "@"
                        focused = true
                    }
                }
                if !tipHidden {
                    TagBanner(tag: "TIP", text: "Agents here reply when you @mention them.", link: "See who's here",
                              linkAction: { details = true }) { withAnimation { tipHidden = true } }
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 20)
        .padding(.bottom, 8)
    }

    private var description: String {
        if !note.isEmpty { return note }
        if !channel.topic.isEmpty { return channel.topic }
        return "This is the start of #\(channel.name). Send updates, ask agents for work, and keep everyone in the loop."
    }

    // MARK: Data

    private func load() async {
        do {
            let list: [BoardMessage] = try await model.lumo.get("/api/channels/\(channel.id)/messages")
            if list != messages { messages = list }
            let busy: [String]? = try? await model.lumo.get("/api/channels/\(channel.id)/working")
            if busy != working { working = busy }
            loaded = true
            if error != nil { error = nil }
        } catch {
            loaded = true
            self.error = error.localizedDescription
        }
    }

    /// Shows the message at once (faded until the server has it), then reloads.
    private func send(_ text: String) async {
        let pending = BoardMessage(id: -Int.random(in: 1...1_000_000), author: model.meHandle, body: text,
                                   at: Date().timeIntervalSince1970, replies: 0)
        if !text.hasPrefix("/") { messages.append(pending) }
        do {
            let _: Done = try await model.lumo.post("/api/channels/\(channel.id)/messages", ["body": text])
            await load()
        } catch {
            messages.removeAll { $0.id == pending.id }
            if draft.isEmpty { draft = text }
            self.error = error.localizedDescription
        }
    }
}

/// Lumo's own chat (the desktop's home assistant), in the same Slack thread as channels.
struct LumoChatScreen: View {
    @Environment(AppModel.self) private var model
    @State private var messages: [BoardMessage] = []
    @State private var loaded = false
    @State private var error: String?
    @State private var draft = ""
    @FocusState private var focused: Bool
    @State private var confirmNew = false

    private var waiting: String? {
        let last = messages.last
        return Slackish.awaitedReply(lastAuthor: last?.author, lastBody: last?.body ?? "", lastAt: last?.at ?? 0,
                                     me: Theme.human, dmWith: "lumo", agents: ["lumo"])
    }

    var body: some View {
        SlackThread(messages: messages, loaded: loaded, waiting: waiting, placeholder: "Message Lumo",
                    error: error, draft: $draft, focused: $focused) { text in
            Task { await send(text) }
        } header: {
            VStack(alignment: .leading, spacing: 12) {
                LumoMark(size: 72)
                HStack(spacing: 8) {
                    Text("Lumo").font(.title.weight(.heavy)).foregroundStyle(Slack.strong)
                    TypeBadge(text: "App")
                }
                Text("Your home assistant. It runs in your workspace on the laptop and can read your notes, tasks and projects.")
                    .font(.body).foregroundStyle(Slack.muted)
            }
            .padding(.horizontal, 16).padding(.top, 20).padding(.bottom, 8)
        }
        .toolbar(.hidden, for: .tabBar)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                NavCapsule(title: "Lumo", subtitle: waiting == nil ? "App" : "Working…", tap: {}) { LumoMark(size: 26) }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button("New chat", systemImage: "square.and.pencil") { confirmNew = true }
            }
        }
        .confirmationDialog("Start a new chat?", isPresented: $confirmNew, titleVisibility: .visible) {
            Button("New chat") {
                Task {
                    try? await model.lumo.run("/api/chat/new")
                    messages = []
                    await load()
                }
            }
        } message: { Text("This chat is kept on the laptop; Lumo starts fresh.") }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(waiting == nil ? 5 : 2))
            }
        }
    }

    private func load() async {
        do {
            let notes: [Note] = try await model.lumo.get("/api/chat")
            let list = notes.enumerated().map { BoardMessage(id: $0.offset, author: $0.element.author, body: $0.element.body, at: $0.element.at ?? 0, replies: 0) }
            if list != messages { messages = list }
            loaded = true
            if error != nil { error = nil }
        } catch {
            loaded = true
            self.error = error.localizedDescription
        }
    }

    private func send(_ text: String) async {
        let pending = BoardMessage(id: -1, author: Theme.human, body: text, at: Date().timeIntervalSince1970, replies: 0)
        messages.append(pending)
        do {
            let _: [Note] = try await model.lumo.post("/api/chat", ["body": text])
            await load()
        } catch {
            messages.removeAll { $0.id == pending.id }
            if draft.isEmpty { draft = text }
            self.error = error.localizedDescription
        }
    }
}

// MARK: Composer

/// The composer. Collapsed: a capsule with "+", placeholder and mic. Focused: a box with the text
/// on top and engineer tools under it: @mention, code block, formatting, changed files, quick asks.
/// Tools are plain buttons and inline trays (no menus), so the keyboard never drops mid-tap.
struct SlackComposer: View {
    @Environment(AppModel.self) private var model
    let placeholder: String
    @Binding var draft: String
    var focused: FocusState<Bool>.Binding
    var inChannel: Set<String> = []
    var rewrite: (@MainActor (String) async throws -> String)? = nil
    @AppStorage(RewriteSettingsView.enabledKey) private var rewriteOn = true
    let send: (String) -> Void
    @State private var rewriting = false
    /// The rewritten draft, waiting above the composer until it is tapped or dismissed.
    @State private var suggestion: Suggestion?
    @State private var tray: Tray?
    @State private var files: [Change]?
    @State private var images: [UIImage] = []
    @State private var picked: [PhotosPickerItem] = []
    @State private var picking = false
    @State private var docs: [PickedFile] = []
    @State private var importing = false
    @State private var shooting = false
    @State private var uploading = false
    @State private var dictation = Dictation()
    @AppStorage(DictationModel.enabledKey) private var micEnabled = true
    @AppStorage(DictationModel.previewKey) private var livePreview = true

    enum Tray { case format, files, asks }

    static let commands = [("clear", "Clear this conversation's history")]
    static let asks = [
        ("Review", "Review the latest changes and list real bugs only."),
        ("Fix tests", "Run the tests, fix what fails, and show the numbers."),
        ("Explain", "Explain how this works, short and with file:line refs."),
        ("Write tests", "Write tests for the latest change and run them."),
        ("Open PR", "Commit the work on a branch and open a PR."),
        ("Status", "Where are you? Result first, then what's left."),
    ]

    /// Always the full box: it never shrinks to one line while scrolling or unfocused.
    private var expanded: Bool { true }

    var body: some View {
        VStack(spacing: 8) {
            suggestions
            if let suggestion {
                RewriteCard(suggestion: suggestion,
                            use: {
                                if let text = suggestion.text {
                                    draft = text
                                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                                }
                                self.suggestion = nil
                                focused.wrappedValue = true
                            },
                            dismiss: { self.suggestion = nil })
                    .transition(.asymmetric(insertion: .move(edge: .bottom).combined(with: .opacity),
                                            removal: .opacity))
            }
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 10) {
                    if !expanded {
                        Button { focused.wrappedValue = true; tray = .asks } label: {
                            Image(systemName: "plus").font(.system(size: 19)).foregroundStyle(Slack.strong)
                                .frame(width: 38, height: 38).background(Slack.line, in: .circle)
                        }
                        .buttonStyle(.plain).accessibilityLabel("Quick asks")
                    }
                    TextField(placeholder, text: $draft, axis: .vertical)
                        .lineLimit(1...8)
                        .focused(focused)
                        .font(.body)
                        .padding(.leading, expanded ? 6 : 0)
                    if !expanded {
                        Button { focused.wrappedValue = true } label: {
                            Image(systemName: "mic").font(.system(size: 19)).foregroundStyle(Slack.muted).frame(width: 34, height: 34)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Dictate")
                    }
                }
                if !images.isEmpty || !docs.isEmpty { attachments }
                if dictation.active {
                    if livePreview && !dictation.live.isEmpty {
                        Text(dictation.live).font(.callout).foregroundStyle(Slack.muted)
                            .lineLimit(3).truncationMode(.head)
                            .frame(maxWidth: .infinity, alignment: .leading).padding(.leading, 6)
                            .transition(.opacity)
                    }
                    recordingBar.transition(.opacity.combined(with: .scale(scale: 0.96)))
                } else if expanded {
                    if let tray { trayView(tray).transition(.move(edge: .bottom).combined(with: .opacity)) }
                    tools
                }
            }
            .padding(.horizontal, expanded ? 12 : 6)
            .padding(.vertical, expanded ? 12 : 6)
            .glassEffect(.regular, in: .rect(cornerRadius: expanded ? 24 : 30))
        }
        .padding(.horizontal, expanded ? 8 : 16)
        .padding(.bottom, 6)
        .animation(.snappy(duration: 0.18), value: expanded)
        .animation(.snappy(duration: 0.18), value: tray)
        .animation(.smooth(duration: 0.32), value: suggestion)
        .animation(.snappy(duration: 0.22), value: dictation.active)
        .onDisappear { dictation.cancel() }
        .onChange(of: draft) { _, now in
            // Editing the draft makes the suggestion stale.
            if let s = suggestion, s.text != nil || s.failed, now != s.source { suggestion = nil }
        }
        .onChange(of: focused.wrappedValue) { _, on in if !on && draft.isEmpty { tray = nil } }
        .photosPicker(isPresented: $picking, selection: $picked, maxSelectionCount: 6, matching: .images)
        .fileImporter(isPresented: $importing, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            guard case .success(let urls) = result else { return }
            for url in urls {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                guard let data = try? Data(contentsOf: url) else { continue }
                if let img = UIImage(data: data), ["jpg", "jpeg", "png", "heic", "gif", "webp"].contains(url.pathExtension.lowercased()) {
                    images.append(img)
                } else {
                    docs.append(PickedFile(name: url.lastPathComponent, data: data))
                }
            }
        }
        .fullScreenCover(isPresented: $shooting) {
            CameraPicker { img in images.append(img) }.ignoresSafeArea()
        }
        .onChange(of: picked) { _, items in
            guard !items.isEmpty else { return }
            Task {
                for item in items {
                    if let d = try? await item.loadTransferable(type: Data.self), let img = UIImage(data: d) { images.append(img) }
                }
                picked = []
            }
        }
    }

    /// Images waiting to go with the next message; tap the x to drop one.
    private var attachments: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(images.indices, id: \.self) { i in
                    Image(uiImage: images[i]).resizable().scaledToFill()
                        .frame(width: 56, height: 56)
                        .clipShape(.rect(cornerRadius: 10, style: .continuous))
                        .overlay(alignment: .topTrailing) {
                            Button { images.remove(at: i) } label: {
                                Image(systemName: "xmark.circle.fill").font(.system(size: 18))
                                    .symbolRenderingMode(.palette).foregroundStyle(.white, .black.opacity(0.6))
                            }
                            .buttonStyle(.plain).offset(x: 5, y: -5)
                            .accessibilityLabel("Remove image")
                        }
                }
                ForEach(docs) { doc in
                    HStack(spacing: 6) {
                        Image(systemName: doc.symbol).foregroundStyle(Slack.muted)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(doc.name).font(.caption.weight(.semibold)).foregroundStyle(Slack.strong).lineLimit(1)
                            Text(doc.size).font(.caption2).foregroundStyle(Slack.muted)
                        }
                    }
                    .padding(.horizontal, 10).frame(maxWidth: 180, minHeight: 56)
                    .background(Slack.line.opacity(0.5), in: .rect(cornerRadius: 10, style: .continuous))
                    .overlay(alignment: .topTrailing) {
                        Button { docs.removeAll { $0.id == doc.id } } label: {
                            Image(systemName: "xmark.circle.fill").font(.system(size: 18))
                                .symbolRenderingMode(.palette).foregroundStyle(.white, .black.opacity(0.6))
                        }
                        .buttonStyle(.plain).offset(x: 5, y: -5)
                        .accessibilityLabel("Remove \(doc.name)")
                    }
                }
                if uploading { ProgressView().padding(.horizontal, 8) }
            }
            .padding(.top, 6).padding(.trailing, 6)
        }
        .scrollIndicators(.hidden)
    }

    private var canSubmit: Bool { !uploading && (Slackish.canSend(draft) || !images.isEmpty || !docs.isEmpty) }

    private var tools: some View {
        HStack(spacing: 18) {
            Menu {
                if UIImagePickerController.isSourceTypeAvailable(.camera) {
                    Button("Camera", systemImage: "camera") { shooting = true }
                }
                Button("Photo library", systemImage: "photo.on.rectangle") { picking = true }
                Button("Files", systemImage: "folder") { importing = true }
                Button("Paste image", systemImage: "doc.on.clipboard") {
                    if let img = UIPasteboard.general.image { images.append(img) }
                }
                .disabled(!UIPasteboard.general.hasImages)
            } label: {
                Image(systemName: "plus").font(.system(size: 18, weight: .semibold)).foregroundStyle(Slack.strong)
                    .frame(width: 34, height: 34).background(Slack.line, in: .circle)
            }
            .accessibilityLabel("Attach")
            toolButton("at", "Mention", on: Slackish.mentionQuery(draft) != nil) { insert("@") }
            toolButton("chevron.left.forwardslash.chevron.right", "Code block", on: false) {
                draft = Slackish.apply(.codeBlock, to: draft); focused.wrappedValue = true
            }
            toolButton("textformat", "Formatting", on: tray == .format) { toggle(.format) }
            toolButton("doc.text", "Changed files", on: tray == .files) { toggle(.files) }
            if let rewrite, rewriteOn {
                Button {
                    let before = draft
                    rewriting = true
                    suggestion = Suggestion(source: before)
                    Task { @MainActor in
                        defer { rewriting = false }
                        // Never replaces the draft and never sends: the result waits above the
                        // composer and only a tap on it moves it into the box.
                        do {
                            let out = try await rewrite(before).trimmingCharacters(in: .whitespacesAndNewlines)
                            guard suggestion?.source == before else { return }
                            suggestion = out.isEmpty || out == before.trimmingCharacters(in: .whitespacesAndNewlines)
                                ? Suggestion(source: before, text: nil, same: true)
                                : Suggestion(source: before, text: out)
                        } catch {
                            if suggestion?.source == before { suggestion = Suggestion(source: before, failed: true) }
                        }
                    }
                } label: {
                    Group {
                        if rewriting { ProgressView() } else { Image(systemName: "sparkles").font(.system(size: 20)) }
                    }
                    .foregroundStyle(Slack.muted).frame(width: 30, height: 34).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .disabled(rewriting || !Slackish.canSend(draft))
                .accessibilityLabel("Rewrite in plain English")
            } else {
                toolButton("sparkles", "Quick asks", on: tray == .asks) { toggle(.asks) }
            }
            Spacer()
            if micEnabled {
                Button {
                    UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                    Task { await dictation.start() }
                } label: {
                    Image(systemName: "mic").font(.system(size: 20)).foregroundStyle(Slack.strong)
                        .frame(width: 34, height: 38).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .disabled(uploading)
                .accessibilityLabel("Dictate")
            }
            Button(action: submit) {
                let ready = canSubmit
                Image(systemName: "arrow.up").font(.system(size: 17, weight: .bold))
                    .foregroundStyle(ready ? Slack.onSend : Slack.muted.opacity(0.6))
                    .frame(width: 38, height: 38)
                    .background(ready ? Slack.send : Slack.line, in: .circle)
                    .scaleEffect(ready ? 1 : 0.9)
                    .animation(.spring(duration: 0.25, bounce: 0.5), value: ready)
            }
            .buttonStyle(.plain)
            .disabled(!canSubmit)
            .accessibilityLabel("Send")
        }
    }

    /// While dictating the tools give way to Hex's bar: ✕ drops the recording, the waves follow
    /// your voice, ✓ finalizes and puts the words in the box (spinner while it gets ready).
    private var recordingBar: some View {
        HStack(spacing: 12) {
            Button {
                dictation.cancel()
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
            } label: {
                Image(systemName: "xmark").font(.system(size: 16, weight: .bold)).foregroundStyle(Slack.strong)
                    .frame(width: 38, height: 38).background(Slack.line, in: .circle)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Cancel dictation")
            if case .failed(let message) = dictation.phase {
                Text(message).font(.footnote).foregroundStyle(Slack.muted).lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                DotWave(history: dictation.history, phase: dictation.phase, color: Slack.strong)
                    .frame(maxWidth: .infinity).frame(height: 30)
            }
            switch dictation.phase {
            case .recording:
                Button(action: finishDictation) {
                    Image(systemName: "checkmark").font(.system(size: 16, weight: .bold)).foregroundStyle(Slack.onSend)
                        .frame(width: 38, height: 38).background(Slack.send, in: .circle)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Done")
            case .starting, .finishing:
                ProgressView().frame(width: 38, height: 38).background(Slack.line, in: .circle)
            case .failed, .idle:
                EmptyView()
            }
        }
        .frame(minHeight: 38)
    }

    private func finishDictation() {
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        Task { @MainActor in
            let text = await dictation.finish()
            guard !text.isEmpty else { return }
            // The words land in the box and the keyboard stays where it was: speak, ✓, send.
            // Only a tap in the box brings the keyboard up.
            draft = Dictation.join(draft, text)
        }
    }

    private func submit() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canSubmit else { return }
        if !images.isEmpty || !docs.isEmpty {
            let pending = images
            let pendingDocs = docs
            uploading = true
            Task { @MainActor in
                defer { uploading = false }
                var paths: [String] = []
                for img in pending {
                    guard let p = try? await uploadImage(img, with: model.lumo) else { return }  // keep draft + images on failure
                    paths.append(p)
                }
                var filePaths: [String] = []
                for doc in pendingDocs {
                    guard let p = try? await uploadFile(doc.data, name: doc.name, with: model.lumo) else { return }
                    filePaths.append(p)
                }
                images = []
                docs = []
                tray = nil
                draft = ""
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                send(([text] + paths.map { "![image](\($0))" } + filePaths.map { "📎 \($0)" }).filter { !$0.isEmpty }.joined(separator: "\n\n"))
            }
            return
        }
        tray = nil
        draft = ""
        // A vertical TextField can keep its text while the keyboard still holds a prediction or
        // dictation; clear again on the next run loop so the box is really empty.
        Task { @MainActor in draft = "" }
        UIImpactFeedbackGenerator(style: .light).impactOccurred()
        send(text)
    }

    private func toggle(_ t: Tray) {
        tray = tray == t ? nil : t
        if tray == .files && files == nil { Task { await loadFiles() } }
    }

    private func toolButton(_ symbol: String, _ label: String, on: Bool, _ tap: @escaping () -> Void) -> some View {
        Button(action: tap) {
            Image(systemName: symbol).font(.system(size: 20)).foregroundStyle(on ? Slack.strong : Slack.muted)
                .frame(width: 30, height: 34).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }

    private func chip(_ title: String, symbol: String? = nil, _ tap: @escaping () -> Void) -> some View {
        Button(action: tap) {
            HStack(spacing: 5) {
                if let symbol { Image(systemName: symbol).font(.caption.weight(.semibold)) }
                Text(title).font(.subheadline.weight(.semibold)).lineLimit(1)
            }
            .padding(.horizontal, 12).frame(height: 32)
            .background(Slack.line, in: .capsule)
        }
    }

    @ViewBuilder private func trayView(_ t: Tray) -> some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                switch t {
                case .format:
                    ForEach([(Slackish.Format.bold, "bold"), (.italic, "italic"), (.strike, "strikethrough"), (.code, "chevron.left.forwardslash.chevron.right"),
                             (.codeBlock, "curlybraces"), (.quote, "text.quote")], id: \.0) { f, symbol in
                        Button { draft = Slackish.apply(f, to: draft) } label: {
                            Image(systemName: symbol).frame(width: 38, height: 32).background(Slack.line, in: .rect(cornerRadius: 8))
                        }
                    }
                case .files:
                    if let files {
                        if files.isEmpty {
                            Text("No changed files in \(model.repoName)").font(.subheadline).foregroundStyle(Slack.muted)
                        }
                        ForEach(files) { f in
                            chip((f.path as NSString).lastPathComponent, symbol: "doc") { insert("`\(f.path)`") }
                        }
                    } else {
                        ProgressView().padding(.horizontal, 8)
                    }
                case .asks:
                    ForEach(Self.asks, id: \.0) { title, text in
                        chip(title) { insert(text) }
                    }
                }
            }
            .buttonStyle(.plain)
            .foregroundStyle(Slack.strong)
        }
        .scrollIndicators(.hidden)
    }

    private func loadFiles() async {
        files = (try? await model.lumo.get("/api/changes", ["repo": model.repo])) ?? []
    }

    /// @mention list or slash commands above the composer.
    @ViewBuilder private var suggestions: some View {
        if let q = Slackish.mentionQuery(draft) {
            let handles = Slackish.mentionMatches(q, handles: model.people.map { ($0.handle, $0.display) })
            if !handles.isEmpty {
                VStack(spacing: 0) {
                    ForEach(handles.prefix(6), id: \.self) { h in
                        Button { draft = Slackish.completeMention(draft, handle: h) } label: { mentionRow(h) }
                            .buttonStyle(.plain)
                    }
                }
                .padding(.vertical, 6)
                .glassEffect(.regular, in: .rect(cornerRadius: 16))
                .padding(.horizontal, 8)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        } else if let q = Slackish.slashQuery(draft) {
            let list = Self.commands.filter { q.isEmpty || $0.0.hasPrefix(q) }
            if !list.isEmpty {
                VStack(spacing: 0) {
                    ForEach(list, id: \.0) { cmd, help in
                        Button { draft = "/\(cmd)" } label: {
                            HStack(spacing: 12) {
                                Image(systemName: "slash.circle").font(.title3).foregroundStyle(Slack.muted).frame(width: 30)
                                Text("/\(cmd)").font(.body.weight(.bold))
                                Text(help).font(.subheadline).foregroundStyle(Slack.muted).lineLimit(1)
                                Spacer()
                            }
                            .padding(.horizontal, 16).frame(height: 46).contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.vertical, 6)
                .glassEffect(.regular, in: .rect(cornerRadius: 16))
                .padding(.horizontal, 8)
            }
        }
    }

    private func mentionRow(_ h: String) -> some View {
        let m = model.member(h)
        let isMe = h == model.meHandle
        return HStack(spacing: 12) {
            PersonAvatar(handle: h, size: 30)
            Text(m.map { $0.display.isEmpty ? $0.handle : $0.display } ?? h).font(.body.weight(.bold)).foregroundStyle(Slack.strong).lineLimit(1)
            Text(isMe ? "you" : "@\(h)").font(.subheadline).foregroundStyle(Slack.muted).lineLimit(1)
            Spacer(minLength: 4)
            if !inChannel.isEmpty && !inChannel.contains(h) && !isMe {
                Text("Not in channel").font(.subheadline).foregroundStyle(Slack.muted)
            }
        }
        .padding(.horizontal, 16).frame(height: 48).contentShape(.rect)
    }

    private func insert(_ s: String) {
        let sep = draft.isEmpty || draft.hasSuffix(" ") || draft.hasSuffix("\n") ? "" : " "
        draft += sep + s
        focused.wrappedValue = true
    }
}

// MARK: Details

/// The channel's summary: topic, members, counts, and clearing the history.
struct ChannelDetails: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let channel: Channel
    let messages: [BoardMessage]
    let title: String
    var cleared: () -> Void = {}
    @State private var confirming = false

    var body: some View {
        NavigationStack {
            List {
                Section {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(channel.dm ? title : "#\(channel.name)").font(.title2.weight(.heavy))
                        if !channel.topic.isEmpty { Text(channel.topic).foregroundStyle(.secondary) }
                        Text("\(Slackish.plural(messages.count, "message")) • \(Slackish.plural(Set(messages.map(\.author)).count, "author"))")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                Section("Members") {
                    ForEach(Array(Set(messages.map(\.author)).union([model.meHandle])).sorted(), id: \.self) { h in
                        HStack(spacing: 12) {
                            PersonAvatar(handle: h, size: 30)
                            Text(model.member(h)?.display ?? h)
                        }
                    }
                }
                Section("Agents you can @mention") {
                    ForEach(model.agents) { a in
                        HStack(spacing: 12) {
                            Avatar(name: a.handle, size: 30)
                            VStack(alignment: .leading) {
                                Text(a.display).font(.body.weight(.semibold))
                                Text("@\(a.handle) · \(a.runsAs)").font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
                Section {
                    Button("Clear history", systemImage: "trash", role: .destructive) { confirming = true }
                }
            }
            .navigationTitle("Details")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close", systemImage: "xmark") { dismiss() } } }
            .confirmationDialog("Clear every message here?", isPresented: $confirming, titleVisibility: .visible) {
                Button("Clear history", role: .destructive) {
                    Task {
                        try? await model.lumo.run("/api/channels/\(channel.id)/clear")
                        cleared()
                        dismiss()
                    }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}

/// One rewrite of the draft: loading, ready, unchanged, or failed.
struct Suggestion: Equatable {
    let source: String
    var text: String? = nil
    var same = false
    var failed = false
    var loading: Bool { text == nil && !same && !failed }
}

/// The rewrite pop-up over the composer: as wide as the composer, a quiet shimmer on its edge
/// while it works, then the fixed text. Tap it to use the text; the x dismisses it.
struct RewriteCard: View {
    let suggestion: Suggestion
    let use: () -> Void
    let dismiss: () -> Void
    @State private var spin = false

    private var edge: AngularGradient {
        AngularGradient(colors: [Slack.line, Color.accentColor.opacity(0.55), Slack.line, Slack.line, Color.purple.opacity(0.35), Slack.line],
                        center: .center, angle: .degrees(spin ? 360 : 0))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "sparkles").font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(Color.accentColor)
                    .symbolEffect(.pulse, isActive: suggestion.loading)
                Text(header).font(.caption.weight(.semibold)).foregroundStyle(Slack.muted)
                Spacer()
                Button(action: dismiss) {
                    Image(systemName: "xmark").font(.system(size: 11, weight: .bold)).foregroundStyle(Slack.muted)
                        .frame(width: 26, height: 26).background(Slack.line.opacity(0.6), in: .circle)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Dismiss suggestion")
            }
            if suggestion.loading {
                VStack(alignment: .leading, spacing: 7) {
                    ForEach([1.0, 0.86, 0.6], id: \.self) { w in
                        GeometryReader { g in
                            Capsule().fill(Slack.line).frame(width: g.size.width * w, height: 9)
                        }
                        .frame(height: 9)
                    }
                }
                .redacted(reason: .placeholder)
                .opacity(spin ? 0.55 : 1)
            } else if let text = suggestion.text {
                Text(text).font(.body).foregroundStyle(Slack.strong)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .fixedSize(horizontal: false, vertical: true)
                    .lineLimit(10)
                Text("Tap to use").font(.caption2.weight(.medium)).foregroundStyle(Slack.muted)
            } else {
                Text(suggestion.failed ? "Couldn't rewrite right now. Your text is unchanged." : "Already reads well. Nothing to change.")
                    .font(.subheadline).foregroundStyle(Slack.muted)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.regularMaterial, in: .rect(cornerRadius: 20, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 20, style: .continuous)
                .strokeBorder(suggestion.loading ? AnyShapeStyle(edge) : AnyShapeStyle(Slack.line), lineWidth: suggestion.loading ? 1.2 : 0.8)
        )
        .shadow(color: .black.opacity(0.18), radius: 14, y: 4)
        .contentShape(.rect(cornerRadius: 20))
        .onTapGesture { if suggestion.text != nil { use() } }
        .onAppear {
            withAnimation(.linear(duration: 2.4).repeatForever(autoreverses: false)) { spin = true }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(suggestion.text != nil ? .isButton : [])
        .accessibilityHint(suggestion.text != nil ? "Replaces your message with this text" : "")
    }

    private var header: String {
        if suggestion.loading { return "Polishing your message…" }
        if suggestion.text != nil { return "Suggested" }
        return "Rewrite"
    }
}


/// A non-image file waiting to go with the next message.
struct PickedFile: Identifiable {
    let id = UUID()
    let name: String
    let data: Data

    var size: String { ByteCountFormatter.string(fromByteCount: Int64(data.count), countStyle: .file) }
    var symbol: String {
        switch (name as NSString).pathExtension.lowercased() {
        case "pdf": "doc.richtext"
        case "txt", "md", "csv", "json", "log", "yaml", "yml": "doc.plaintext"
        case "zip", "gz", "tar": "doc.zipper"
        default: "doc"
        }
    }
}

/// The system camera; hands back the photo and closes.
struct CameraPicker: UIViewControllerRepresentable {
    let done: (UIImage) -> Void
    @Environment(\.dismiss) private var dismiss

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let c = UIImagePickerController()
        c.sourceType = .camera
        c.delegate = context.coordinator
        return c
    }

    func updateUIViewController(_ c: UIImagePickerController, context: Context) {}
    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let parent: CameraPicker
        init(_ parent: CameraPicker) { self.parent = parent }

        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
            if let img = info[.originalImage] as? UIImage { parent.done(img) }
            parent.dismiss()
        }

        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { parent.dismiss() }
    }
}
