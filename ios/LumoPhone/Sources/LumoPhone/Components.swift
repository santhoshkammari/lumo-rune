import SwiftUI

enum Theme {
    /// Lumo indigo, taken from the logo's bloom.
    static let accent = Color(red: 0.36, green: 0.40, blue: 1.0)
    static let human = "santhosh"
    static let open = Color(red: 0.13, green: 0.68, blue: 0.33)
    static let merged = Color(red: 0.55, green: 0.36, blue: 0.95)
    static let closed = Color(red: 0.86, green: 0.24, blue: 0.24)
    static let card = Color(uiColor: .secondarySystemGroupedBackground)

    private static let palette: [Color] = [.blue, .indigo, .purple, .teal, .pink, .orange, .cyan, .mint, .green]

    static func color(for name: String) -> Color {
        let hash = name.unicodeScalars.reduce(5381) { ($0 &* 33) &+ Int($1.value) }
        return palette[abs(hash) % palette.count]
    }

    static func isHuman(_ name: String) -> Bool { name == human || name == "user" || name == "you" }
}

// MARK: Brand

/// One pointed petal of the Lumo bloom.
struct Lens: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: r.midX, y: r.minY))
        p.addCurve(to: CGPoint(x: r.midX, y: r.maxY), control1: CGPoint(x: r.maxX, y: r.minY + r.height * 0.245), control2: CGPoint(x: r.maxX, y: r.minY + r.height * 0.755))
        p.addCurve(to: CGPoint(x: r.midX, y: r.minY), control1: CGPoint(x: r.minX, y: r.minY + r.height * 0.755), control2: CGPoint(x: r.minX, y: r.minY + r.height * 0.245))
        return p
    }
}

/// The Lumo logo, drawn live: three petals of light blended into a bloom.
struct LumoMark: View {
    var size: CGFloat = 60
    var plate = true

    private let petals: [(Double, [Color])] = [
        (0, [Color(red: 0.31, green: 0.85, blue: 1.0), Color(red: 0.16, green: 0.29, blue: 1.0)]),
        (60, [Color(red: 0.54, green: 0.36, blue: 1.0), Color(red: 0.16, green: 0.48, blue: 1.0)]),
        (-60, [Color(red: 1.0, green: 0.44, blue: 0.80), Color(red: 0.42, green: 0.24, blue: 1.0)]),
    ]

    var body: some View {
        ZStack {
            if plate {
                RoundedRectangle(cornerRadius: size * 0.225, style: .continuous)
                    .fill(LinearGradient(colors: [Color(red: 0.09, green: 0.11, blue: 0.27), Color(red: 0.02, green: 0.03, blue: 0.10)], startPoint: .top, endPoint: .bottom))
            }
            ZStack {
                ForEach(petals.indices, id: \.self) { i in
                    Lens()
                        .fill(LinearGradient(colors: petals[i].1, startPoint: .top, endPoint: .bottom))
                        .frame(width: size * 0.305, height: size * 0.61)
                        .rotationEffect(.degrees(petals[i].0))
                        .blendMode(.screen)
                }
                Circle()
                    .fill(RadialGradient(colors: [.white, .white.opacity(0.8), .white.opacity(0)], center: .center, startRadius: 0, endRadius: size * 0.15))
                    .frame(width: size * 0.3, height: size * 0.3)
            }
            .compositingGroup()
        }
        .frame(width: size, height: size)
    }
}

// MARK: Avatars and tiles

/// Initials on a coloured gradient: rounded squares for the board, circles for people on GitHub.
struct Avatar: View {
    let name: String
    var size: CGFloat = 36
    var circle = false

    var body: some View {
        RoundedRectangle(cornerRadius: circle ? size / 2 : size * 0.3, style: .continuous)
            .fill(Theme.color(for: name).gradient)
            .frame(width: size, height: size)
            .overlay {
                if Theme.isHuman(name) || circle {
                    Text(String(name.prefix(1)).uppercased())
                        .font(.system(size: size * 0.44, weight: .semibold, design: .rounded))
                        .foregroundStyle(.white)
                } else {
                    Text(String(name.prefix(1)).uppercased())
                        .font(.system(size: size * 0.44, weight: .bold, design: .rounded))
                        .foregroundStyle(.white)
                        .overlay(alignment: .topTrailing) {
                            Image(systemName: "sparkle")
                                .font(.system(size: size * 0.22, weight: .bold))
                                .foregroundStyle(.white.opacity(0.9))
                                .offset(x: size * 0.18, y: -size * 0.06)
                        }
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

// MARK: Time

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

// MARK: Markdown

/// Inline markdown (bold, italics, code, links) that keeps line breaks.
func markdown(_ text: String) -> AttributedString {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    return (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
}

/// Block markdown: headings, lists, code blocks, quotes, tables and rules, with inline styling inside.
struct MarkdownText: View {
    let text: String

    enum Block {
        case heading(Int, String)
        case paragraph(String)
        case item(String, String, Int)
        case code(String, String)
        case quote(String)
        case table(String)
        case rule
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(Self.parse(text).enumerated()), id: \.offset) { _, block in
                switch block {
                case .heading(let level, let s):
                    Text(markdown(s)).font(level == 1 ? .title3.weight(.bold) : level == 2 ? .headline : .subheadline.weight(.semibold))
                        .padding(.top, 2)
                case .paragraph(let s):
                    Text(markdown(s))
                case .item(let marker, let s, let indent):
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(marker).foregroundStyle(.secondary).monospacedDigit()
                        Text(markdown(s))
                    }
                    .padding(.leading, CGFloat(indent) * 14)
                case .code(let lang, let s):
                    VStack(alignment: .leading, spacing: 4) {
                        if !lang.isEmpty { Text(lang).font(.caption2.weight(.semibold)).foregroundStyle(.secondary) }
                        ScrollView(.horizontal) {
                            Text(s).font(.system(size: 12.5, design: .monospaced)).fixedSize()
                        }
                        .scrollIndicators(.hidden)
                    }
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(.quaternary.opacity(0.6), in: .rect(cornerRadius: 10, style: .continuous))
                case .table(let s):
                    ScrollView(.horizontal) {
                        Text(s).font(.system(size: 12, design: .monospaced)).fixedSize()
                    }
                    .scrollIndicators(.hidden)
                case .quote(let s):
                    Text(markdown(s))
                        .foregroundStyle(.secondary)
                        .padding(.leading, 10)
                        .overlay(alignment: .leading) { Capsule().fill(.tertiary).frame(width: 3) }
                case .rule:
                    Divider()
                }
            }
        }
        .textSelection(.enabled)
    }

    static func parse(_ text: String) -> [Block] {
        var blocks: [Block] = []
        var paragraph: [String] = []
        var lines = text.components(separatedBy: "\n")[...]

        func flush() {
            if !paragraph.isEmpty { blocks.append(.paragraph(paragraph.joined(separator: "\n"))) }
            paragraph = []
        }

        while let raw = lines.popFirst() {
            let line = raw.trimmingCharacters(in: .whitespaces)
            let indent = (raw.prefix { $0 == " " }.count) / 2
            if line.hasPrefix("```") {
                flush()
                var code: [String] = []
                while let next = lines.popFirst(), !next.trimmingCharacters(in: .whitespaces).hasPrefix("```") { code.append(next) }
                blocks.append(.code(String(line.dropFirst(3)), code.joined(separator: "\n")))
            } else if line.isEmpty {
                flush()
            } else if let hashes = line.firstIndex(where: { $0 != "#" }), line.hasPrefix("#"), line[hashes] == " " {
                flush()
                blocks.append(.heading(line.distance(from: line.startIndex, to: hashes), String(line[hashes...]).trimmingCharacters(in: .whitespaces)))
            } else if line == "---" || line == "***" || line == "___" {
                flush()
                blocks.append(.rule)
            } else if line.hasPrefix("- ") || line.hasPrefix("* ") || line.hasPrefix("+ ") {
                flush()
                var item = String(line.dropFirst(2))
                if item.hasPrefix("[ ] ") { item = "☐ " + item.dropFirst(4) }
                if item.hasPrefix("[x] ") || item.hasPrefix("[X] ") { item = "☑︎ " + item.dropFirst(4) }
                blocks.append(.item(indent > 0 ? "◦" : "•", item, indent))
            } else if let dot = line.firstIndex(of: "."), line[..<dot].allSatisfy(\.isNumber), !line[..<dot].isEmpty,
                      line[line.index(after: dot)...].hasPrefix(" ") {
                flush()
                blocks.append(.item(String(line[...dot]), String(line[line.index(dot, offsetBy: 2)...]), indent))
            } else if line.hasPrefix(">") {
                flush()
                blocks.append(.quote(String(line.dropFirst()).trimmingCharacters(in: .whitespaces)))
            } else if line.hasPrefix("|") {
                flush()
                var rows = [line]
                while let next = lines.first, next.trimmingCharacters(in: .whitespaces).hasPrefix("|") {
                    rows.append(next.trimmingCharacters(in: .whitespaces))
                    lines = lines.dropFirst()
                }
                blocks.append(.table(rows.filter { !$0.allSatisfy { "|-: ".contains($0) } }.joined(separator: "\n")))
            } else {
                paragraph.append(raw)
            }
        }
        flush()
        return blocks
    }
}

/// Markdown that folds to its first few lines, with Show more / Show less.
struct FoldingMarkdown: View {
    let text: String
    var lines = 6
    @State private var open = false

    private var preview: String? {
        let all = text.components(separatedBy: "\n")
        var cut = Array(all.prefix(lines)).joined(separator: "\n")
        if cut.count > 420 { cut = String(cut.prefix(420)) + "…" }
        guard cut.count < text.count else { return nil }
        if cut.components(separatedBy: "```").count % 2 == 0 { cut += "\n```" }
        return cut
    }

    var body: some View {
        let short = preview
        VStack(alignment: .leading, spacing: 6) {
            MarkdownText(text: open || short == nil ? text : short!)
            if short != nil {
                Button(open ? "Show less" : "Show more") {
                    withAnimation(.snappy) { open.toggle() }
                }
                .font(.footnote.weight(.semibold))
                .buttonStyle(.borderless)
            }
        }
    }
}

// MARK: Conversation

/// One line of any conversation: a channel message, a PR comment, a chat turn, a session step.
struct ChatLine: Identifiable, Sendable {
    let id: String
    let author: String
    let body: String
    let at: Double
    var detail = ""
    var tools: [ToolCall] = []
}

enum LineStyle {
    /// Slack-like rows for channels.
    case board
    /// GitHub-like comment cards for PRs and issues.
    case timeline
    /// Message bubbles for Lumo chat and agent sessions.
    case bubbles
}

struct BoardRow: View {
    let line: ChatLine
    let compact: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            if compact {
                Color.clear.frame(width: 38, height: 1)
            } else {
                Avatar(name: line.author, size: 38)
            }
            VStack(alignment: .leading, spacing: 3) {
                if !compact {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(line.author).font(.subheadline.weight(.bold))
                        if !Theme.isHuman(line.author) {
                            Text("AGENT").font(.system(size: 9, weight: .bold)).foregroundStyle(.secondary)
                                .padding(.horizontal, 4).padding(.vertical, 1)
                                .background(.quaternary, in: .rect(cornerRadius: 3))
                        }
                        Text(timeLabel(line.at)).font(.caption2).foregroundStyle(.secondary)
                    }
                }
                FoldingMarkdown(text: line.body).font(.callout)
                if !line.detail.isEmpty {
                    Label(line.detail, systemImage: "arrowshape.turn.up.left.2")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Theme.accent)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal)
        .padding(.top, compact ? 4 : 14)
    }
}

struct TimelineRow: View {
    let line: ChatLine

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Avatar(name: line.author, size: 26, circle: true)
                Text(line.author).font(.subheadline.weight(.semibold))
                Spacer()
                Text(ago(line.at)).font(.caption).foregroundStyle(.secondary)
            }
            FoldingMarkdown(text: line.body, lines: 10).font(.callout)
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
                Spacer(minLength: 60)
                FoldingMarkdown(text: line.body)
                    .font(.callout)
                    .foregroundStyle(.white)
                    .tint(.white)
                    .padding(.horizontal, 14).padding(.vertical, 9)
                    .background(Theme.accent.gradient, in: .rect(cornerRadius: 20, style: .continuous))
            }
            .padding(.horizontal)
            .padding(.top, compact ? 3 : 14)
        } else {
            VStack(alignment: .leading, spacing: 8) {
                if !compact {
                    HStack(spacing: 6) {
                        Avatar(name: line.author, size: 22)
                        Text(line.author).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                    }
                }
                if !line.tools.isEmpty { ToolSummary(tools: line.tools) }
                if !line.body.isEmpty {
                    FoldingMarkdown(text: line.body, lines: 12).font(.callout)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal)
            .padding(.top, compact ? 6 : 14)
        }
    }
}

/// An agent's tool calls folded into one line; tap to see each step.
struct ToolSummary: View {
    let tools: [ToolCall]
    @State private var open = false

    var body: some View {
        let running = tools.last { $0.status == "running" || $0.status == "pending" }
        let failed = tools.count { $0.status == "error" }
        let names = Array(NSOrderedSet(array: tools.map(\.name))).compactMap { $0 as? String }
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(.snappy) { open.toggle() }
            } label: {
                HStack(spacing: 8) {
                    if running != nil {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: failed > 0 ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                            .foregroundStyle(failed > 0 ? .orange : Theme.open)
                    }
                    VStack(alignment: .leading, spacing: 1) {
                        Text(running.map { "\($0.name) \($0.title)" } ?? "Used \(tools.count) tool\(tools.count == 1 ? "" : "s")")
                            .font(.footnote.weight(.semibold)).lineLimit(1)
                        Text(names.prefix(4).joined(separator: " · ") + (names.count > 4 ? " · …" : ""))
                            .font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right")
                        .font(.caption2.weight(.bold)).foregroundStyle(.tertiary)
                        .rotationEffect(.degrees(open ? 90 : 0))
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            if open {
                VStack(alignment: .leading, spacing: 7) {
                    ForEach(Array(tools.enumerated()), id: \.offset) { _, tool in
                        HStack(spacing: 8) {
                            Image(systemName: Self.symbol(tool.name)).font(.caption).foregroundStyle(.secondary).frame(width: 16)
                            Text(tool.name).font(.caption.weight(.semibold))
                            Text(tool.title).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                            Spacer(minLength: 0)
                            if tool.status == "error" {
                                Image(systemName: "xmark").font(.caption2.weight(.bold)).foregroundStyle(Theme.closed)
                            }
                        }
                    }
                }
                .padding(.top, 10)
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .background(Theme.card, in: .rect(cornerRadius: 14, style: .continuous))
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

/// The floating Liquid Glass composer, with @mention suggestions.
struct Composer: View {
    let placeholder: String
    var symbol = "arrow.up"
    var mentions: [String] = []
    let send: (String) -> Void
    @State private var draft = ""

    /// The @word being typed at the end of the draft, without the @.
    private var mentionQuery: String? {
        guard !mentions.isEmpty, let last = draft.split(separator: " ", omittingEmptySubsequences: false).last?
            .split(separator: "\n", omittingEmptySubsequences: false).last, last.hasPrefix("@") else { return nil }
        return String(last.dropFirst()).lowercased()
    }

    var body: some View {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let query = mentionQuery
        let matches = query.map { q in mentions.filter { q.isEmpty || $0.lowercased().hasPrefix(q) } } ?? []
        VStack(spacing: 8) {
            if !matches.isEmpty, let query {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(matches.prefix(5), id: \.self) { handle in
                        Button {
                            draft = String(draft.dropLast(query.count + 1)) + "@\(handle) "
                        } label: {
                            HStack(spacing: 10) {
                                Avatar(name: handle, size: 28)
                                Text("@\(handle)").font(.callout.weight(.medium))
                                Spacer()
                            }
                            .padding(.horizontal, 14).padding(.vertical, 8)
                            .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.vertical, 6)
                .glassEffect(.regular, in: .rect(cornerRadius: 22))
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            HStack(alignment: .bottom, spacing: 10) {
                TextField(placeholder, text: $draft, axis: .vertical)
                    .lineLimit(1...6)
                    .padding(.horizontal, 16).padding(.vertical, 12)
                    .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 23))
                Button {
                    draft = ""
                    send(text)
                } label: {
                    Image(systemName: symbol).font(.body.weight(.bold)).frame(width: 30, height: 30)
                }
                .buttonStyle(.glassProminent)
                .buttonBorderShape(.circle)
                .disabled(text.isEmpty)
                .opacity(text.isEmpty ? 0.45 : 1)
            }
        }
        .animation(.snappy(duration: 0.2), value: matches)
        .padding(.horizontal).padding(.bottom, 8)
    }
}

/// A conversation that polls `load` every few seconds and posts through `send`.
struct ConversationView<Header: View>: View {
    let placeholder: String
    var style: LineStyle = .board
    var mentions: [String] = []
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
                Composer(placeholder: placeholder, mentions: mentions) { text in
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
    init(placeholder: String, style: LineStyle = .board, mentions: [String] = [],
         load: @escaping @MainActor () async throws -> [ChatLine], send: @escaping @MainActor (String) async throws -> Void, busy: Bool = false) {
        self.init(placeholder: placeholder, style: style, mentions: mentions, load: load, send: send, busy: busy, header: { EmptyView() })
    }
}

// MARK: Shared pickers and loaders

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
