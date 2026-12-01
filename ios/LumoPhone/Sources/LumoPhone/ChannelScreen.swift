import SwiftUI

/// A channel or DM, Slack-style: glass name capsule, Welcome header, day separators, rich composer.
struct ChannelScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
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

    private var authors: Set<String> { Set(messages.map(\.author)) }
    private var who: Member? { channel.dm ? model.member(channel.title) : nil }
    private var title: String { channel.dm ? (who?.display ?? channel.title) : channel.name }
    private var placeholder: String { channel.dm ? "Message \(title)" : "Message #\(channel.name)" }
    private var memberCount: Int { channel.dm ? 2 : max(1, authors.union([model.meHandle]).count) }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                welcome
                messageList
                Color.clear.frame(height: 8).id("bottom")
            }
        }
        .defaultScrollAnchor(.bottom)
        .scrollDismissesKeyboard(.interactively)
        .slackCanvas()
        .toolbar(focused ? .hidden : .visible, for: .tabBar)
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden()
        .toolbar { navBar }
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 6) {
                if let error { ErrorPill(text: error) }
                SlackComposer(placeholder: placeholder, draft: $draft, focused: $focused, inChannel: authors) { text in
                    Task { await send(text) }
                }
            }
        }
        .animation(.snappy(duration: 0.25), value: focused)
        .alert("Add description", isPresented: $describing) {
            TextField("What's this channel about?", text: $noteDraft)
            Button("Cancel", role: .cancel) {}
            Button("Save") { note = noteDraft; UserDefaults.standard.set(noteDraft, forKey: noteKey) }
        } message: { Text("Saved on this phone.") }
        .sheet(isPresented: $details) { ChannelDetails(channel: channel, messages: messages, title: title) }
        .sheet(isPresented: $huddle) { NewSessionView { _ in } }
        .onAppear { note = UserDefaults.standard.string(forKey: noteKey) ?? "" }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }

    private var noteKey: String { "channel.note.\(channel.id)" }

    // MARK: Nav bar

    @ToolbarContentBuilder private var navBar: some ToolbarContent {
        ToolbarItem(placement: .topBarLeading) {
            Button { dismiss() } label: { Image(systemName: "chevron.left").font(.body.weight(.semibold)) }
                .accessibilityLabel("Back")
        }
        ToolbarItem(placement: .topBarLeading) {
            Button { details = true } label: {
                HStack(spacing: 10) {
                    if channel.dm {
                        PersonAvatar(handle: channel.title, size: 26)
                    } else {
                        Image(systemName: "number").font(.system(size: 19, weight: .medium))
                    }
                    VStack(alignment: .leading, spacing: 0) {
                        Text(title).font(.subheadline.weight(.bold)).lineLimit(1)
                        Text(channel.dm ? (who?.kind == "agent" ? "Agent • \(who?.runsAs ?? "")" : "Direct message")
                                        : Slackish.channelSubtitle(members: memberCount, tabs: 2))
                            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                .padding(.trailing, 8)
                .frame(maxWidth: 220, alignment: .leading)
            }
            .buttonStyle(.plain)
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
            Button("Summary", systemImage: "list.star") { details = true }
            Button("Huddle", systemImage: "headphones") { huddle = true }
        }
    }

    // MARK: Content

    private var welcome: some View {
        VStack(alignment: .leading, spacing: 16) {
            if channel.dm {
                PersonAvatar(handle: channel.title, size: 72)
                Text(title).font(.title.weight(.heavy)).foregroundStyle(Slack.strong)
                Text(who?.persona.isEmpty == false ? who!.persona : "This conversation is just between you and @\(channel.title).")
                    .font(.body).foregroundStyle(Slack.muted)
            } else {
                Text("Welcome!").font(.title.weight(.heavy)).foregroundStyle(Slack.strong)
                Text(description).font(.body).foregroundStyle(Slack.muted)
            }
            HStack(spacing: 12) {
                OutlineTile(symbol: "pencil", title: "Add description") { noteDraft = note; describing = true }
                OutlineTile(symbol: "person.badge.plus", title: channel.dm ? "Mention" : "Add people") {
                    draft += (draft.isEmpty || draft.hasSuffix(" ") ? "" : " ") + "@"
                    focused = true
                }
            }
            if !tipHidden {
                TagBanner(tag: "TIP", text: "Agents in this channel reply when you @mention them.", link: "Browse agents",
                          linkAction: { details = true }) { withAnimation { tipHidden = true } }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 24)
    }

    private var description: String {
        if !note.isEmpty { return note }
        if !channel.topic.isEmpty { return channel.topic }
        return "This is the start of #\(channel.name). Send updates, ask agents for work, and keep everyone in the loop."
    }

    @ViewBuilder private var messageList: some View {
        let days = Slackish.daySeparators(messages.map(\.at))
        if loaded && messages.isEmpty {
            Text("No messages yet. Say hello 👋").font(.callout).foregroundStyle(Slack.muted).padding(16)
        }
        ForEach(Array(messages.enumerated()), id: \.element.id) { i, m in
            if let label = days[i] { DaySeparator(label: label) }
            let prev = i > 0 ? messages[i - 1] : nil
            SlackMessageRow(message: m, compact: days[i] == nil && Slackish.continues(prevAuthor: prev?.author, prevAt: prev?.at ?? 0, author: m.author, at: m.at))
        }
    }

    // MARK: Data

    private func load() async {
        do {
            messages = try await model.lumo.get("/api/channels/\(channel.id)/messages")
            loaded = true
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func send(_ text: String) async {
        do {
            let _: Done = try await model.lumo.post("/api/channels/\(channel.id)/messages", ["body": text])
            await load()
        } catch {
            self.error = error.localizedDescription
        }
    }
}

// MARK: Composer

/// Slack's composer. Collapsed: a capsule with "+", placeholder and mic. Focused: a box with the
/// text on top and + / Aa / emoji / @ / slash tools under it, and a send button that turns green.
struct SlackComposer: View {
    @Environment(AppModel.self) private var model
    let placeholder: String
    @Binding var draft: String
    var focused: FocusState<Bool>.Binding
    var inChannel: Set<String> = []
    let send: (String) -> Void
    @State private var tray: Tray?

    enum Tray { case format, emoji }

    static let emoji = ["👍", "🙏", "✅", "👀", "🎉", "🔥", "🚀", "❤️", "😂", "🤔", "⚠️", "🐛"]
    static let commands = [("clear", "Clear this conversation's history")]

    private var expanded: Bool { focused.wrappedValue || !draft.isEmpty }

    var body: some View {
        VStack(spacing: 8) {
            suggestions
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 10) {
                    if !expanded { plusMenu }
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
                if expanded {
                    if let tray { trayView(tray) }
                    tools
                }
            }
            .padding(.horizontal, expanded ? 12 : 6)
            .padding(.vertical, expanded ? 12 : 6)
            .glassEffect(.regular.interactive(), in: .rect(cornerRadius: expanded ? 24 : 30))
        }
        .padding(.horizontal, expanded ? 8 : 16)
        .padding(.bottom, 6)
        .animation(.snappy(duration: 0.2), value: expanded)
        .animation(.snappy(duration: 0.2), value: draft)
    }

    private var plusMenu: some View {
        Menu {
            Button("Mention someone", systemImage: "at") { insert("@") }
            Button("Code block", systemImage: "chevron.left.forwardslash.chevron.right") { draft = Slackish.apply(.codeBlock, to: draft) }
            Button("Slash command", systemImage: "slash.circle") { draft = "/"; focused.wrappedValue = true }
        } label: {
            Image(systemName: "plus").font(.system(size: 19, weight: .regular)).foregroundStyle(Slack.strong)
                .frame(width: 38, height: 38)
                .background(Slack.line, in: .circle)
        }
        .accessibilityLabel("Add")
    }

    private var tools: some View {
        HStack(spacing: 22) {
            plusMenu
            toolButton("textformat", "Formatting", on: tray == .format) { tray = tray == .format ? nil : .format }
            toolButton("face.smiling", "Emoji", on: tray == .emoji) { tray = tray == .emoji ? nil : .emoji }
            toolButton("at", "Mention", on: false) { insert("@") }
            toolButton("square.slash", "Slash command", on: false) { if draft.isEmpty { draft = "/" } }
                .opacity(draft.isEmpty ? 1 : 0.4)
            Spacer()
            Button {
                let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
                guard Slackish.canSend(text) else { return }
                draft = ""
                tray = nil
                send(text)
            } label: {
                let ready = Slackish.canSend(draft)
                Image(systemName: "paperplane.fill").font(.system(size: 17, weight: .semibold))
                    .rotationEffect(.degrees(45)).offset(x: -1)
                    .foregroundStyle(ready ? .white : Slack.muted.opacity(0.6))
                    .frame(width: 40, height: 40)
                    .background(ready ? Slack.send : .clear, in: .circle)
            }
            .buttonStyle(.plain)
            .disabled(!Slackish.canSend(draft))
            .accessibilityLabel("Send")
        }
    }

    private func toolButton(_ symbol: String, _ label: String, on: Bool, _ tap: @escaping () -> Void) -> some View {
        Button(action: tap) {
            Image(systemName: symbol).font(.system(size: 21)).foregroundStyle(on ? Slack.strong : Slack.muted).frame(width: 30, height: 34)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }

    @ViewBuilder private func trayView(_ t: Tray) -> some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                switch t {
                case .format:
                    ForEach([(Slackish.Format.bold, "bold"), (.italic, "italic"), (.strike, "strikethrough"), (.code, "chevron.left.forwardslash.chevron.right"),
                             (.codeBlock, "curlybraces"), (.quote, "text.quote")], id: \.0) { f, symbol in
                        Button { draft = Slackish.apply(f, to: draft) } label: {
                            Image(systemName: symbol).frame(width: 36, height: 32).background(Slack.line, in: .rect(cornerRadius: 8))
                        }
                    }
                case .emoji:
                    ForEach(Self.emoji, id: \.self) { e in
                        Button { draft += e } label: { Text(e).font(.title2).frame(width: 38, height: 34) }
                    }
                }
            }
            .buttonStyle(.plain)
            .foregroundStyle(Slack.strong)
        }
        .scrollIndicators(.hidden)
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
                                Image(systemName: "square.slash").font(.title3).foregroundStyle(Slack.muted).frame(width: 30)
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
            if m?.kind == "agent" { TypeBadge(text: "Agent") }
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
                            if model.member(h)?.kind == "agent" { TypeBadge(text: "Agent") }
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
                        dismiss()
                    }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
