import SwiftUI

enum Theme {
    /// Lumo's own glow: a warm amber, so it never reads as a Slack clone.
    static let accent = Color(red: 1.0, green: 0.62, blue: 0.22)
    static let human = "santhosh"

    private static let palette: [Color] = [
        Color(red: 0.98, green: 0.55, blue: 0.24), Color(red: 0.36, green: 0.62, blue: 0.98),
        Color(red: 0.55, green: 0.42, blue: 0.95), Color(red: 0.20, green: 0.75, blue: 0.62),
        Color(red: 0.94, green: 0.36, blue: 0.52), Color(red: 0.95, green: 0.75, blue: 0.20),
        Color(red: 0.30, green: 0.70, blue: 0.85), Color(red: 0.62, green: 0.75, blue: 0.30),
    ]

    static func color(for name: String) -> Color {
        let hash = name.unicodeScalars.reduce(5381) { ($0 &* 33) &+ Int($1.value) }
        return palette[abs(hash) % palette.count]
    }
}

/// A rounded-square avatar with initials; agents get a small sparkle.
struct Avatar: View {
    let name: String
    var size: CGFloat = 36

    var body: some View {
        let isHuman = name == Theme.human || name == "user"
        RoundedRectangle(cornerRadius: size * 0.28, style: .continuous)
            .fill(Theme.color(for: name).gradient)
            .frame(width: size, height: size)
            .overlay {
                Text(String(name.prefix(1)).uppercased())
                    .font(.system(size: size * 0.45, weight: .bold, design: .rounded))
                    .foregroundStyle(.white)
            }
            .overlay(alignment: .bottomTrailing) {
                if !isHuman {
                    Image(systemName: "sparkle")
                        .font(.system(size: size * 0.3, weight: .bold))
                        .foregroundStyle(Theme.accent)
                        .padding(2)
                        .background(.background, in: Circle())
                        .offset(x: 4, y: 4)
                }
            }
    }
}

/// Markdown that keeps line breaks, with plain text as the fallback.
func markdown(_ text: String) -> AttributedString {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    return (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
}

func timeLabel(_ unix: Double) -> String {
    guard unix > 0 else { return "" }
    let date = Date(timeIntervalSince1970: unix > 10_000_000_000 ? unix / 1000 : unix)
    return Calendar.current.isDateInToday(date)
        ? date.formatted(date: .omitted, time: .shortened)
        : date.formatted(.dateTime.day().month(.abbreviated).hour().minute())
}

/// One line of any conversation: a channel message, a PR comment, a chat turn, a session step.
struct ChatLine: Identifiable, Sendable {
    let id: String
    let author: String
    let body: String
    let at: Double
    var detail: String = ""
}

/// Slack-style rows: avatar, bold name and time, then the message. Consecutive messages from
/// the same author within five minutes drop the header.
struct MessageRow: View {
    let line: ChatLine
    let compact: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            if compact {
                Color.clear.frame(width: 36, height: 1)
            } else {
                Avatar(name: line.author)
            }
            VStack(alignment: .leading, spacing: 3) {
                if !compact {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(line.author).font(.subheadline.weight(.bold))
                        Text(timeLabel(line.at)).font(.caption2).foregroundStyle(.secondary)
                    }
                }
                Text(markdown(line.body))
                    .font(.callout)
                    .textSelection(.enabled)
                if !line.detail.isEmpty {
                    Text(line.detail)
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 8).padding(.vertical, 4)
                        .glassEffect(.regular, in: .rect(cornerRadius: 8))
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal)
        .padding(.top, compact ? 1 : 10)
    }
}

/// The floating Liquid Glass composer.
struct Composer: View {
    let placeholder: String
    let send: (String) -> Void
    @State private var draft = ""
    @FocusState private var focused: Bool

    var body: some View {
        GlassEffectContainer(spacing: 10) {
            HStack(alignment: .bottom, spacing: 10) {
                TextField(placeholder, text: $draft, axis: .vertical)
                    .lineLimit(1...6)
                    .focused($focused)
                    .padding(.horizontal, 16).padding(.vertical, 11)
                    .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 22))
                if !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Button {
                        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
                        draft = ""
                        send(text)
                    } label: {
                        Image(systemName: "arrow.up").font(.body.weight(.bold)).frame(width: 30, height: 30)
                    }
                    .buttonStyle(.glassProminent)
                    .buttonBorderShape(.circle)
                    .transition(.scale.combined(with: .opacity))
                }
            }
            .animation(.snappy, value: draft.isEmpty)
        }
        .padding(.horizontal).padding(.bottom, 8)
    }
}

/// A conversation that polls `load` every few seconds and posts through `send`.
struct ConversationView<Header: View>: View {
    let placeholder: String
    let load: @MainActor () async throws -> [ChatLine]
    let send: @MainActor (String) async throws -> Void
    var busy: Bool = false
    @ViewBuilder var header: () -> Header
    @State private var lines: [ChatLine] = []
    @State private var error: String?

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    header()
                    ForEach(Array(lines.enumerated()), id: \.element.id) { i, line in
                        let prev = i > 0 ? lines[i - 1] : nil
                        let compact = prev.map { $0.author == line.author && line.at - $0.at < 300 && line.at > 0 } ?? false
                        MessageRow(line: line, compact: compact).id(line.id)
                    }
                    if busy {
                        Label("Working…", systemImage: "ellipsis")
                            .symbolEffect(.variableColor.iterative)
                            .font(.caption).foregroundStyle(.secondary)
                            .padding()
                    }
                    Color.clear.frame(height: 8).id("bottom")
                }
            }
            .defaultScrollAnchor(.bottom)
            .onChange(of: lines.last?.id) { proxy.scrollTo("bottom", anchor: .bottom) }
        }
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 6) {
                if let error { ErrorPill(text: error) }
                Composer(placeholder: placeholder) { text in
                    Task {
                        do {
                            try await send(text)
                            await refresh()
                        } catch {
                            self.error = error.localizedDescription
                        }
                    }
                }
            }
        }
        .task {
            while !Task.isCancelled {
                await refresh()
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }

    private func refresh() async {
        do {
            lines = try await load()
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

extension ConversationView where Header == EmptyView {
    init(placeholder: String, load: @escaping @MainActor () async throws -> [ChatLine], send: @escaping @MainActor (String) async throws -> Void, busy: Bool = false) {
        self.init(placeholder: placeholder, load: load, send: send, busy: busy, header: { EmptyView() })
    }
}

struct ErrorPill: View {
    let text: String

    var body: some View {
        Label(text, systemImage: "exclamationmark.triangle.fill")
            .font(.caption)
            .foregroundStyle(.red)
            .padding(.horizontal, 12).padding(.vertical, 6)
            .glassEffect(.regular.tint(.red.opacity(0.15)), in: .capsule)
    }
}

/// A small status capsule (open, merged, working…).
struct StatusChip: View {
    let text: String

    var color: Color {
        switch text {
        case "open", "working": .green
        case "merged": .purple
        case "closed", "error": .red
        case "needs input", "unread": Theme.accent
        default: .secondary
        }
    }

    var body: some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 8).padding(.vertical, 3)
            .glassEffect(.regular.tint(color.opacity(0.18)), in: .capsule)
    }
}

/// The repo menu in the Code and PR toolbars.
struct RepoMenu: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var model = model
        Menu {
            Picker("Repo", selection: $model.repo) {
                ForEach(model.repos) { Text($0.name).tag($0.path) }
            }
        } label: {
            Label(model.repoName, systemImage: "folder")
                .labelStyle(.titleAndIcon)
                .font(.subheadline.weight(.semibold))
        }
    }
}

/// Loads a value, shows a spinner first and an error pill on failure, reloads on pull.
struct Loader<Value: Sendable, Content: View>: View {
    let key: String
    let load: @MainActor () async throws -> Value
    @ViewBuilder let content: (Value, @escaping @MainActor () async -> Void) -> Content
    @State private var value: Value?
    @State private var error: String?

    var body: some View {
        Group {
            if let value {
                content(value) { await reload() }
            } else if let error {
                ContentUnavailableView("Couldn't load", systemImage: "wifi.exclamationmark", description: Text(error))
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .safeAreaInset(edge: .top) {
            if value != nil, let error { ErrorPill(text: error) }
        }
        .refreshable { await reload() }
        .task(id: key) { await reload() }
    }

    private func reload() async {
        do {
            value = try await load()
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}
