import SwiftUI

enum Theme {
    /// Lumo's own glow: a warm amber, so it never reads as a Slack or GitHub clone.
    static let accent = Color(red: 1.0, green: 0.62, blue: 0.22)
    static let human = "santhosh"
    static let open = Color(red: 0.13, green: 0.68, blue: 0.33)
    static let merged = Color(red: 0.55, green: 0.36, blue: 0.95)
    static let closed = Color(red: 0.86, green: 0.24, blue: 0.24)
    static let card = Color(uiColor: .secondarySystemGroupedBackground)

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

    static func isHuman(_ name: String) -> Bool { name == human || name == "user" || name == "you" }
}

/// Initials on a coloured gradient: rounded squares for the board, circles for GitHub people.
struct Avatar: View {
    let name: String
    var size: CGFloat = 36
    var circle = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: circle ? size / 2 : size * 0.28, style: .continuous)
        shape
            .fill(Theme.color(for: name).gradient)
            .frame(width: size, height: size)
            .overlay {
                Text(String(name.prefix(1)).uppercased())
                    .font(.system(size: size * 0.45, weight: .bold, design: .rounded))
                    .foregroundStyle(.white)
            }
            .overlay(alignment: .bottomTrailing) {
                if !Theme.isHuman(name) && !circle {
                    Image(systemName: "sparkle")
                        .font(.system(size: size * 0.28, weight: .black))
                        .foregroundStyle(Theme.accent)
                        .padding(2)
                        .background(.background, in: Circle())
                        .offset(x: 4, y: 4)
                }
            }
    }
}

/// A Settings-style rounded-square symbol tile.
struct IconTile: View {
    let symbol: String
    let color: Color
    var size: CGFloat = 30

    var body: some View {
        RoundedRectangle(cornerRadius: size * 0.26, style: .continuous)
            .fill(color.gradient)
            .frame(width: size, height: size)
            .overlay {
                Image(systemName: symbol)
                    .font(.system(size: size * 0.5, weight: .semibold))
                    .foregroundStyle(.white)
            }
    }
}

/// A Settings-style row: tile, title, optional trailing value.
struct TileLabel: View {
    let title: String
    let symbol: String
    let color: Color
    var value = ""

    var body: some View {
        HStack(spacing: 12) {
            IconTile(symbol: symbol, color: color)
            Text(title)
            Spacer()
            if !value.isEmpty { Text(value).foregroundStyle(.secondary) }
        }
    }
}

/// Markdown that keeps line breaks, with plain text as the fallback.
func markdown(_ text: String) -> AttributedString {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    return (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
}

private func date(_ unix: Double) -> Date {
    Date(timeIntervalSince1970: unix > 10_000_000_000 ? unix / 1000 : unix)
}

func timeLabel(_ unix: Double) -> String {
    guard unix > 0 else { return "" }
    let d = date(unix)
    return Calendar.current.isDateInToday(d)
        ? d.formatted(date: .omitted, time: .shortened)
        : d.formatted(.dateTime.day().month(.abbreviated).hour().minute())
}

/// GitHub-style short age: 4m, 3h, 2d.
func ago(_ unix: Double) -> String {
    guard unix > 0 else { return "" }
    let seconds = max(0, Date().timeIntervalSince(date(unix)))
    switch seconds {
    case ..<60: return "now"
    case ..<3600: return "\(Int(seconds / 60))m"
    case ..<86400: return "\(Int(seconds / 3600))h"
    case ..<(86400 * 30): return "\(Int(seconds / 86400))d"
    default: return date(unix).formatted(.dateTime.day().month(.abbreviated))
    }
}

/// One line of any conversation: a channel message, a PR comment, a chat turn, a session step.
struct ChatLine: Identifiable, Sendable {
    let id: String
    let author: String
    let body: String
    let at: Double
    var detail = ""
    var tools: [ToolCall] = []
}

/// How a conversation draws its lines.
enum LineStyle {
    /// Slack-like rows for channels.
    case board
    /// GitHub-like comment cards for PRs and issues.
    case timeline
    /// Message bubbles for talking to Lumo and to agent sessions.
    case bubbles
}

struct BoardRow: View {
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
                Text(markdown(line.body)).font(.callout).textSelection(.enabled)
                if !line.detail.isEmpty {
                    Label(line.detail, systemImage: "arrowshape.turn.up.left.2")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Theme.accent)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal)
        .padding(.top, compact ? 2 : 12)
    }
}

struct TimelineRow: View {
    let line: ChatLine

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Avatar(name: line.author, size: 26, circle: true)
                Text(line.author).font(.subheadline.weight(.semibold))
                if !Theme.isHuman(line.author) && line.body.hasPrefix("**@") {
                    Text("agent").font(.caption2.weight(.semibold)).foregroundStyle(Theme.accent)
                        .padding(.horizontal, 6).padding(.vertical, 1)
                        .overlay(Capsule().stroke(Theme.accent.opacity(0.5)))
                }
                Spacer()
                Text(ago(line.at)).font(.caption).foregroundStyle(.secondary)
            }
            Text(markdown(line.body)).font(.callout).textSelection(.enabled)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.card, in: .rect(cornerRadius: 16, style: .continuous))
        .padding(.horizontal)
        .padding(.top, 10)
    }
}

struct BubbleRow: View {
    let line: ChatLine
    let compact: Bool

    var body: some View {
        if Theme.isHuman(line.author) {
            HStack {
                Spacer(minLength: 56)
                Text(markdown(line.body))
                    .font(.callout)
                    .foregroundStyle(.white)
                    .padding(.horizontal, 14).padding(.vertical, 9)
                    .background(Theme.accent.gradient, in: .rect(cornerRadius: 20, style: .continuous))
                    .textSelection(.enabled)
            }
            .padding(.horizontal)
            .padding(.top, compact ? 3 : 14)
        } else {
            VStack(alignment: .leading, spacing: 8) {
                if !compact {
                    HStack(spacing: 6) {
                        Avatar(name: line.author, size: 20)
                        Text(line.author).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    }
                }
                if !line.tools.isEmpty { ToolList(tools: line.tools) }
                if !line.body.isEmpty {
                    Text(markdown(line.body)).font(.callout).textSelection(.enabled)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal)
            .padding(.top, compact ? 4 : 14)
        }
    }
}

/// The tools an agent ran, compact like a terminal log, last few expanded.
struct ToolList: View {
    let tools: [ToolCall]
    @State private var expanded = false

    var body: some View {
        let shown = expanded ? tools : Array(tools.suffix(3))
        VStack(alignment: .leading, spacing: 6) {
            if tools.count > shown.count {
                Button("\(tools.count - shown.count) earlier steps") { withAnimation(.snappy) { expanded = true } }
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
            }
            ForEach(Array(shown.enumerated()), id: \.offset) { _, tool in
                HStack(spacing: 8) {
                    Image(systemName: Self.symbol(tool.name))
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .frame(width: 16)
                    Text(tool.name).font(.caption.weight(.semibold))
                    Text(tool.title).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 0)
                    switch tool.status {
                    case "done": Image(systemName: "checkmark").font(.caption2.weight(.bold)).foregroundStyle(Theme.open)
                    case "error": Image(systemName: "xmark").font(.caption2.weight(.bold)).foregroundStyle(Theme.closed)
                    default: ProgressView().controlSize(.mini)
                    }
                }
            }
        }
        .padding(10)
        .background(Theme.card, in: .rect(cornerRadius: 12, style: .continuous))
    }

    static func symbol(_ name: String) -> String {
        switch name {
        case "bash", "shell": "terminal"
        case "read": "doc.text"
        case "edit", "write", "patch", "multiedit": "pencil"
        case "grep", "glob", "list", "codesearch": "magnifyingglass"
        case "webfetch", "websearch": "globe"
        case "todowrite", "todoread": "checklist"
        case "task": "person.2"
        default: "wrench.and.screwdriver"
        }
    }
}

/// The floating Liquid Glass composer.
struct Composer: View {
    let placeholder: String
    var symbol = "arrow.up"
    let send: (String) -> Void
    @State private var draft = ""

    var body: some View {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        GlassEffectContainer(spacing: 10) {
            HStack(alignment: .bottom, spacing: 10) {
                TextField(placeholder, text: $draft, axis: .vertical)
                    .lineLimit(1...6)
                    .padding(.horizontal, 16).padding(.vertical, 12)
                    .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 23))
                if !text.isEmpty {
                    Button {
                        draft = ""
                        send(text)
                    } label: {
                        Image(systemName: symbol).font(.body.weight(.bold)).frame(width: 32, height: 32)
                    }
                    .buttonStyle(.glassProminent)
                    .buttonBorderShape(.circle)
                    .transition(.scale.combined(with: .opacity))
                }
            }
            .animation(.snappy, value: text.isEmpty)
        }
        .padding(.horizontal).padding(.bottom, 8)
    }
}

/// A conversation that polls `load` every few seconds and posts through `send`.
struct ConversationView<Header: View>: View {
    let placeholder: String
    var style: LineStyle = .board
    let load: @MainActor () async throws -> [ChatLine]
    let send: @MainActor (String) async throws -> Void
    var busy = false
    @ViewBuilder var header: () -> Header
    @State private var lines: [ChatLine] = []
    @State private var loaded = false
    @State private var error: String?

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                header()
                if loaded && lines.isEmpty {
                    Text("No messages yet")
                        .font(.callout).foregroundStyle(.tertiary)
                        .frame(maxWidth: .infinity).padding(.vertical, 40)
                }
                ForEach(Array(lines.enumerated()), id: \.element.id) { i, line in
                    let prev = i > 0 ? lines[i - 1] : nil
                    let compact = prev.map { $0.author == line.author && (line.at == 0 || line.at - $0.at < 300) } ?? false
                    switch style {
                    case .board: BoardRow(line: line, compact: compact)
                    case .timeline: TimelineRow(line: line)
                    case .bubbles: BubbleRow(line: line, compact: compact)
                    }
                }
                if busy {
                    HStack(spacing: 8) {
                        Image(systemName: "ellipsis").symbolEffect(.variableColor.iterative)
                        Text("Working").font(.caption)
                    }
                    .foregroundStyle(.secondary)
                    .padding()
                }
                Color.clear.frame(height: 12)
            }
        }
        .defaultScrollAnchor(.bottom)
        .scrollDismissesKeyboard(.interactively)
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
            loaded = true
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

extension ConversationView where Header == EmptyView {
    init(placeholder: String, style: LineStyle = .board, load: @escaping @MainActor () async throws -> [ChatLine], send: @escaping @MainActor (String) async throws -> Void, busy: Bool = false) {
        self.init(placeholder: placeholder, style: style, load: load, send: send, busy: busy, header: { EmptyView() })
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

/// A small tinted capsule (office, personal…).
struct Chip: View {
    let text: String
    var color: Color = .secondary

    var body: some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 8).padding(.vertical, 3)
            .background(color.opacity(0.14), in: .capsule)
    }
}

/// The repo picker shared by Code, PRs and new agent sessions.
struct RepoMenu<Label: View>: View {
    @Environment(AppModel.self) private var model
    @ViewBuilder let label: () -> Label

    var body: some View {
        @Bindable var model = model
        Menu {
            Picker("Repo", selection: $model.repo) {
                ForEach(model.repos) { Text($0.name).tag($0.path) }
            }
        } label: {
            label()
        }
    }
}

/// Loads a value, shows a spinner first and an error on failure, reloads on pull.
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
