import SwiftUI

enum Theme {
    /// No hues in the app: text in primary/secondary on liquid glass. Light lavender lives only in the logo.
    static let accent = Color.primary
    static let lavender = Color(red: 0.62, green: 0.49, blue: 0.98)
    static let human = "santhosh"
    static let open = Color(red: 0.20, green: 0.66, blue: 0.42)
    static let merged = Color(red: 0.58, green: 0.42, blue: 0.94)
    static let closed = Color(red: 0.86, green: 0.30, blue: 0.30)
    static let card = Color(uiColor: .secondarySystemGroupedBackground)
    /// Tile colours, GitHub-style: small filled squares, never blue or orange.
    static let green = Color(red: 0.20, green: 0.66, blue: 0.36)
    static let purple = Color(red: 0.58, green: 0.42, blue: 0.94)
    static let teal = Color(red: 0.16, green: 0.62, blue: 0.62)
    static let yellow = Color(red: 0.90, green: 0.72, blue: 0.20)
    static let pink = Color(red: 0.88, green: 0.36, blue: 0.56)
    static let slate = Color(red: 0.42, green: 0.45, blue: 0.50)

    /// A stable colour per agent or channel, so each stands out in a busy chat. People stay neutral.
    static func color(for name: String) -> Color {
        if isHuman(name) { return slate }
        let palette = [purple, green, teal, pink, yellow, Color(red: 0.36, green: 0.72, blue: 0.40), Color(red: 0.74, green: 0.40, blue: 0.84), Color(red: 0.86, green: 0.42, blue: 0.42)]
        return palette[name.unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) & 0xFFFF } % palette.count]
    }

    static func isHuman(_ name: String) -> Bool { name == human || name == "user" || name == "you" }
}

extension EnvironmentValues {
    /// The current tab's accent.
    @Entry var accent: Color = Theme.accent
}

extension View {
    /// Sets the tab accent for everything inside, including system controls.
    func accent(_ color: Color) -> some View { environment(\.accent, color).tint(color) }
}

// MARK: Brand

/// The Lumo loop: a ring of light whose radius and thickness breathe, like the app icon.
struct LoopShape: Shape {
    func path(in rect: CGRect) -> Path {
        let p = [5.058, 5.0764, 3.2379, 1.7957], amp = [0.0654, 0.0983, 0.1008]
        let steps = 240
        func centre(_ t: Double) -> CGPoint {
            let r = 0.27 * (1 + amp[0] * sin(2 * t + p[0]) + amp[1] * sin(3 * t + p[1]) + amp[2] * sin(5 * t + p[2]))
            return CGPoint(x: 0.5 + r * cos(t), y: 0.5 + r * sin(t))
        }
        var outer: [CGPoint] = [], inner: [CGPoint] = []
        for i in 0..<steps {
            let t = Double(i) / Double(steps) * 2 * .pi
            let c = centre(t), a = centre(t - 0.01), b = centre(t + 0.01)
            let (dx, dy) = (b.x - a.x, b.y - a.y), len = max(hypot(dx, dy), 1e-6)
            let w = 0.055 * (1 + 0.55 * sin(t + p[3])) + 0.012
            let n = CGPoint(x: -dy / len * w, y: dx / len * w)
            outer.append(CGPoint(x: c.x + n.x, y: c.y + n.y))
            inner.append(CGPoint(x: c.x - n.x, y: c.y - n.y))
        }
        let scale = { (q: CGPoint) in CGPoint(x: rect.minX + q.x * rect.width, y: rect.minY + q.y * rect.height) }
        var path = Path()
        path.addLines(outer.map(scale)); path.closeSubpath()
        path.addLines(inner.map(scale)); path.closeSubpath()
        return path
    }
}

/// The Lumo logo, drawn live on its graphite plate.
struct LumoMark: View {
    var size: CGFloat = 60

    var body: some View {
        let colors = LinearGradient(colors: [Color(red: 0.74, green: 0.64, blue: 1.0), Theme.lavender, Color(red: 0.46, green: 0.35, blue: 0.84)], startPoint: .topLeading, endPoint: .bottomTrailing)
        ZStack {
            RoundedRectangle(cornerRadius: size * 0.225, style: .continuous)
                .fill(LinearGradient(colors: [Color(white: 0.13), Color(white: 0.085)], startPoint: .top, endPoint: .bottom))
            LoopShape()
                .fill(colors, style: FillStyle(eoFill: true))
                .blur(radius: size * 0.07)
                .opacity(0.75)
            LoopShape()
                .fill(colors, style: FillStyle(eoFill: true))
            LoopShape()
                .fill(LinearGradient(colors: [.clear, .black.opacity(0.25)], startPoint: .topLeading, endPoint: .bottomTrailing),
                      style: FillStyle(eoFill: true))
        }
        .frame(width: size, height: size)
    }
}

// MARK: Avatars and tiles

/// Initials on a soft tile: lavender wash for agents, grey for people.
struct Avatar: View {
    @Environment(\.accent) private var accent
    @Environment(AppModel.self) private var model
    let name: String
    var size: CGFloat = 36
    var circle = false

    var body: some View {
        if let mascot = model.mascot(name) {
            Text(mascot).font(.system(size: size * 0.62))
                .frame(width: size, height: size)
                .background(Slack.bubble, in: .rect(cornerRadius: circle ? size / 2 : size * 0.3, style: .continuous))
        } else {
            letter
        }
    }

    private var letter: some View {
        let agent = !Theme.isHuman(name) && !circle
        return Text(String(name.prefix(1)).uppercased())
            .font(.system(size: size * 0.44, weight: .semibold, design: .rounded))
            .foregroundStyle(agent ? .white : .secondary)
            .frame(width: size, height: size)
            .background(agent ? AnyShapeStyle(Theme.color(for: name).gradient) : AnyShapeStyle(Color(uiColor: .systemGray5)),
                        in: .rect(cornerRadius: circle ? size / 2 : size * 0.3, style: .continuous))
    }
}

/// A GitHub-style rounded-square symbol tile: white glyph on a filled colour.
struct IconTile: View {
    let symbol: String
    var color: Color = Theme.slate
    var size: CGFloat = 30

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: size * 0.48, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(color.gradient, in: .rect(cornerRadius: size * 0.26, style: .continuous))
    }
}

/// A Settings-style row: tile, title, optional trailing value.
struct TileLabel: View {
    let title: String
    let symbol: String
    var color: Color = Theme.slate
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
    var s = (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
    // Inline `code`: smaller monospace on a grey chip, like ChatGPT.
    for run in s.runs where run.inlinePresentationIntent?.contains(.code) == true {
        s[run.range].font = .system(size: 16, design: .monospaced)
        s[run.range].backgroundColor = Color(white: 0.5, opacity: 0.22)
    }
    Linkify.paths(in: &s)
    return s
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
        VStack(alignment: .leading, spacing: 16) {
            ForEach(Array(Self.parse(text).enumerated()), id: \.offset) { _, block in
                switch block {
                case .heading(let level, let s):
                    Text(markdown(s)).font(level == 1 ? .title2.weight(.bold) : level == 2 ? .title3.weight(.bold) : .headline)
                        .padding(.top, 10)
                case .paragraph(let s):
                    Text(markdown(s)).lineSpacing(7).font(.body)
                case .item(let marker, let s, let indent):
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(marker).foregroundStyle(.secondary).monospacedDigit().frame(minWidth: 14, alignment: .trailing)
                        Text(markdown(s)).lineSpacing(7)
                    }
                    .padding(.leading, CGFloat(indent) * 18)
                case .code(let lang, let s):
                    VStack(alignment: .leading, spacing: 4) {
                        if !lang.isEmpty { Text(lang).font(.caption2.weight(.semibold)).foregroundStyle(.secondary) }
                        ScrollView(.horizontal) {
                            Text(s).font(.system(size: 13, design: .monospaced)).fixedSize()
                        }
                        .scrollIndicators(.hidden)
                    }
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Slack.raised, in: .rect(cornerRadius: 12, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Slack.line))
                case .table(let s):
                    MarkdownTable(source: s)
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

/// A channel message: author in their colour, text across the full width.
struct BoardRow: View {
    @Environment(\.accent) private var accent
    let line: ChatLine
    let compact: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            if !compact { AuthorLine(name: line.author, time: timeLabel(line.at)) }
            FoldingMarkdown(text: line.body).font(.callout)
            if !line.detail.isEmpty {
                Label(line.detail, systemImage: "arrowshape.turn.up.left.2")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(accent)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.leading, Theme.isHuman(line.author) ? 0 : 11)
        .overlay(alignment: .leading) {
            if !Theme.isHuman(line.author) {
                Capsule().fill(Theme.color(for: line.author)).frame(width: 3)
            }
        }
        .padding(.horizontal)
        .padding(.top, compact ? 4 : 14)
    }
}

/// "pr-agent · 10:42", the name tinted with the author's colour.
struct AuthorLine: View {
    let name: String
    let time: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(name).font(.subheadline.weight(.bold)).foregroundStyle(Theme.isHuman(name) ? Color.primary : Theme.color(for: name))
            Text(time).font(.caption2).foregroundStyle(.secondary)
        }
    }
}

struct TimelineRow: View {
    let line: ChatLine

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            AuthorLine(name: line.author, time: ago(line.at))
            FoldingMarkdown(text: line.body, lines: 10).font(.callout)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.card, in: .rect(cornerRadius: 16, style: .continuous))
        .padding(.horizontal)
        .padding(.top, 10)
    }
}

/// A 1:1 chat: your messages on a soft tinted card, the agent's as plain text, both full width.
struct BubbleRow: View {
    @Environment(\.accent) private var accent
    let line: ChatLine
    let compact: Bool

    var body: some View {
        let human = Theme.isHuman(line.author)
        VStack(alignment: .leading, spacing: 8) {
            if !compact && !human {
                Text(line.author).font(.caption.weight(.bold)).foregroundStyle(Theme.color(for: line.author))
            }
            if !line.tools.isEmpty { ToolSummary(tools: line.tools) }
            if !line.body.isEmpty {
                FoldingMarkdown(text: line.body, lines: human ? 8 : 12).font(.callout)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(human ? 12 : 0)
        .glassEffect(human ? .regular : .identity, in: .rect(cornerRadius: 16, style: .continuous))
        .padding(.horizontal)
        .padding(.top, compact ? 6 : 14)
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
                            .foregroundStyle(failed > 0 ? Theme.closed : Color.secondary)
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
    var back: (() -> Void)?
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
                if let back {
                    Button(action: back) {
                        Image(systemName: "chevron.left").font(.body.weight(.semibold)).frame(width: 30, height: 30)
                    }
                    .buttonStyle(.glass)
                    .buttonBorderShape(.circle)
                }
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
                .buttonStyle(.glass)
                .foregroundStyle(.primary)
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
    @Environment(\.dismiss) private var dismiss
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
        .toolbar(.hidden, for: .tabBar)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 6) {
                if let error { ErrorPill(text: error) }
                Composer(placeholder: placeholder, mentions: mentions, back: { dismiss() }) { text in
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
            Divider()
            Button("Add or remove repos…", systemImage: "folder.badge.gearshape") { model.addingRepo = true }
        } label: {
            label()
        }
    }
}

/// Search the laptop for git repos and add one to Lumo's list, or type a path.
struct AddRepoSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var found: [Repo] = []
    @State private var loading = true
    @State private var adding: String?
    @State private var error: String?

    var body: some View {
        NavigationStack {
            List {
                if looksLikePath {
                    Section {
                        Button { Task { await add(query) } } label: {
                            Label("Add \(query)", systemImage: "folder.badge.plus")
                        }
                    } footer: { Text("A folder that isn't a git repo yet gets `git init`.") }
                }
                if query.isEmpty && !model.repos.isEmpty {
                    Section {
                        ForEach(model.repos) { r in
                            HStack(spacing: 12) {
                                Image(systemName: r.path == model.repo ? "checkmark.circle.fill" : "folder")
                                    .foregroundStyle(r.path == model.repo ? Slack.link : Slack.muted)
                                Text(r.name).foregroundStyle(.primary)
                            }
                            .swipeActions {
                                Button("Remove", systemImage: "minus.circle", role: .destructive) { Task { await remove(r) } }
                            }
                            .contextMenu {
                                Button("Remove from Lumo", systemImage: "minus.circle", role: .destructive) { Task { await remove(r) } }
                            }
                        }
                    } header: { Text("In Lumo") } footer: { Text("Swipe left to remove a repo from Lumo. The folder stays on the laptop.") }
                }
                Section {
                    if loading && found.isEmpty {
                        HStack { ProgressView(); Text("Looking for repos on the laptop…").foregroundStyle(.secondary) }
                    } else if found.isEmpty {
                        Text(query.isEmpty ? "Every repo found is already added." : "No repo matches \"\(query)\".")
                            .foregroundStyle(.secondary)
                    }
                    ForEach(found) { r in
                        Button { Task { await add(r.path) } } label: {
                            HStack(spacing: 12) {
                                Image(systemName: "folder.fill").foregroundStyle(Slack.link)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(r.name).font(.body.weight(.semibold)).foregroundStyle(.primary)
                                    Text(r.path.replacingOccurrences(of: home, with: "~")).font(.caption)
                                        .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
                                }
                                Spacer()
                                if adding == r.path { ProgressView() } else { Image(systemName: "plus.circle.fill").foregroundStyle(.secondary) }
                            }
                            .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .disabled(adding != nil)
                    }
                } header: {
                    Text("On the laptop")
                }
            }
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Search repos or type a path")
            .textInputAutocapitalization(.never).autocorrectionDisabled()
            .task(id: query) {
                try? await Task.sleep(for: .milliseconds(250))
                guard !Task.isCancelled else { return }
                await search()
            }
            .alert("Couldn't add", isPresented: Binding(get: { error != nil }, set: { if !$0 { error = nil } })) {
                Button("OK", role: .cancel) {}
            } message: { Text(error ?? "") }
            .navigationTitle("Repos")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Close", systemImage: "xmark") { dismiss() } } }
        }
    }

    private var looksLikePath: Bool { query.hasPrefix("/") || query.hasPrefix("~/") }
    /// The laptop's home folder, guessed from the paths the server sent back.
    private var home: String {
        let p = (found.first?.path ?? model.repos.first?.path ?? "").split(separator: "/")
        return p.count >= 2 ? "/" + p.prefix(2).joined(separator: "/") : "~"
    }

    private func search() async {
        loading = true
        defer { loading = false }
        let lumo = model.lumo
        let q = looksLikePath ? "" : query
        if let list: [Repo] = try? await lumo.get("/api/repos/discover", ["q": q]) { found = list }
    }

    private func remove(_ r: Repo) async {
        do {
            let _: Done = try await model.lumo.post("/api/repos/remove", ["path": r.path])
            await model.refresh()
            await search()
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func add(_ path: String) async {
        let lumo = model.lumo
        adding = path
        defer { adding = nil }
        do {
            let r: Repo = try await lumo.post("/api/repos", ["path": path])
            await model.refresh()
            model.repo = r.path
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            dismiss()
        } catch {
            self.error = error.localizedDescription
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


/// A markdown table drawn as a real grid: bold header row, hairline rules, cells wrap, and the
/// whole table scrolls sideways when it is wider than the screen. Works with or without the
/// `|---|` separator row.
struct MarkdownTable: View {
    let source: String

    private var rows: [[String]] {
        source.split(separator: "\n").map { line in
            var t = line.trimmingCharacters(in: .whitespaces)
            if t.hasPrefix("|") { t.removeFirst() }
            if t.hasSuffix("|") { t.removeLast() }
            return t.split(separator: "|", omittingEmptySubsequences: false).map { $0.trimmingCharacters(in: .whitespaces) }
        }
    }

    var body: some View {
        let rows = rows
        let cols = rows.map(\.count).max() ?? 0
        ScrollView(.horizontal) {
            Grid(alignment: .leading, horizontalSpacing: 0, verticalSpacing: 0) {
                ForEach(rows.indices, id: \.self) { r in
                    GridRow {
                        ForEach(0..<cols, id: \.self) { c in
                            let cell = c < rows[r].count ? rows[r][c] : ""
                            Text((try? AttributedString(markdown: cell)) ?? AttributedString(cell))
                                .font(r == 0 ? .subheadline.weight(.bold) : .subheadline)
                                .foregroundStyle(r == 0 ? Slack.strong : Slack.text)
                                .frame(minWidth: 70, maxWidth: 220, alignment: .leading)
                                .fixedSize(horizontal: false, vertical: true)
                                .padding(.horizontal, 10).padding(.vertical, 7)
                        }
                    }
                    .background(r == 0 ? Slack.raised : Color.clear)
                    if r < rows.count - 1 { Divider().gridCellUnsizedAxes(.horizontal) }
                }
            }
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(Slack.outline))
            .clipShape(.rect(cornerRadius: 10, style: .continuous))
        }
        .scrollIndicators(.hidden)
    }
}
