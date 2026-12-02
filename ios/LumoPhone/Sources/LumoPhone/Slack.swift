import SwiftUI
import UIKit

/// The app's colour themes. Every Slack colour below reads the current one, and the app root
/// re-renders on change (`.id(theme)`), so a switch repaints every screen at once.
enum AppTheme: String, CaseIterable, Identifiable {
    case slate, midnight, dracula, nord, githubLight, solarizedDark, solarizedLight

    var id: String { rawValue }
    static let key = "app.theme"
    static var current: AppTheme {
        let saved = UserDefaults.standard.string(forKey: key) ?? ""
        return AppTheme(rawValue: saved) ?? (saved == "solarized" ? .solarizedLight : .slate)
    }

    var title: String {
        switch self {
        case .slate: "Slate"
        case .midnight: "Midnight"
        case .dracula: "Dracula"
        case .nord: "Nord"
        case .githubLight: "GitHub Light"
        case .solarizedDark: "Solarized Dark"
        case .solarizedLight: "Solarized Light"
        }
    }

    var blurb: String {
        switch self {
        case .slate: "Slack's dark grey, the default"
        case .midnight: "True black, easiest on OLED and at night"
        case .dracula: "The classic developer dark theme"
        case .nord: "Cool, low-contrast arctic blues"
        case .githubLight: "Clean and bright, like GitHub"
        case .solarizedDark: "Deep navy with Solarized blue"
        case .solarizedLight: "Warm paper tones, soft on the eyes"
        }
    }

    var dark: Bool { self != .githubLight && self != .solarizedLight }

    /// background, raised, bubble, text, strong, muted, link
    var hex: (UInt32, UInt32, UInt32, UInt32, UInt32, UInt32, UInt32) {
        switch self {
        case .slate: (0x1A1D21, 0x222529, 0x313338, 0xECECEC, 0xFFFFFF, 0x9B9B9B, 0x1D9BD1)
        case .midnight: (0x000000, 0x0E0E10, 0x1C1C1E, 0xE5E5E7, 0xFFFFFF, 0x8E8E93, 0x0A84FF)
        case .dracula: (0x282A36, 0x2F3241, 0x44475A, 0xF8F8F2, 0xFFFFFF, 0x9AA2C8, 0xBD93F9)
        case .nord: (0x2E3440, 0x3B4252, 0x434C5E, 0xE5E9F0, 0xECEFF4, 0x9AA5B8, 0x88C0D0)
        case .githubLight: (0xFFFFFF, 0xF6F8FA, 0xEAEEF2, 0x1F2328, 0x0D1117, 0x59636E, 0x0969DA)
        case .solarizedDark: (0x002B36, 0x073642, 0x0A4250, 0x839496, 0xEEE8D5, 0x586E75, 0x268BD2)
        case .solarizedLight: (0xFDF6E3, 0xF5EEDB, 0xEEE8D5, 0x3B4A50, 0x073642, 0x6F7F80, 0x268BD2)
        }
    }
}

/// Slack's layout, painted by the current `AppTheme`.
enum Slack {
    static func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> UIColor {
        UIColor(red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255, blue: CGFloat(hex & 0xFF) / 255, alpha: a)
    }
    private static func c(_ hex: UInt32, _ a: CGFloat = 1) -> Color { Color(uiColor: rgb(hex, a)) }
    private static var t: AppTheme { AppTheme.current }

    static var background: Color { c(t.hex.0) }
    static var raised: Color { c(t.hex.1) }
    /// Your message bubble, chips, the floating button.
    static var bubble: Color { c(t.hex.2) }
    static var text: Color { c(t.hex.3) }
    static var strong: Color { c(t.hex.4) }
    static var muted: Color { c(t.hex.5) }
    static var link: Color { c(t.hex.6) }
    static var header: LinearGradient { LinearGradient(colors: [background, background], startPoint: .leading, endPoint: .trailing) }
    static var line: Color { c(t.hex.4, 0.10) }
    static var outline: Color { c(t.hex.4, 0.15) }
    static var tabTint: Color { strong }
    static var lavender: Color { muted }
    static var chipOn: Color { bubble }
    static var chipOnBorder: Color { c(t.hex.4, 0.22) }
    static var aubergine: Color { bubble }
    static var fab: Color { bubble }
    /// A filled button with `onSend` text.
    static var green: Color { send }
    static var send: Color { strong }
    /// Text on a `send`-coloured button.
    static var onSend: Color { background }
    static var bannerFill: Color { raised }
    static var bannerBorder: Color { c(t.hex.4, 0.12) }
    static let presence = Color(uiColor: rgb(0x2BAC76))
    static let drawerWidth: CGFloat = 338
}

// MARK: Header

/// The aubergine band at the top of every tab. Content sits on the title row.
struct SlackHeader<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        content()
            .padding(.horizontal, 16)
            .padding(.top, 4).padding(.bottom, 14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(alignment: .bottom) {
                Slack.header.frame(height: 900).ignoresSafeArea(edges: .top)
            }
    }
}

/// A tab title in the header ("DMs", "Activity", "More") with the avatar at the right.
struct HeaderTitle: View {
    let title: String
    @State private var preferences = false

    var body: some View {
        SlackHeader {
            HStack {
                Text(title).font(.system(size: 30, weight: .heavy)).foregroundStyle(Slack.strong).padding(.leading, 10)
                Spacer()
                Button { preferences = true } label: { MeAvatar(size: 34) }
                    .buttonStyle(.plain)
                    .padding(6)
                    .glassEffect(.regular.interactive(), in: .circle)
                    .accessibilityLabel("You")
            }
            .frame(height: 48)
        }
        .sheet(isPresented: $preferences) { PreferencesView() }
    }
}

/// The round workspace icon: the Lumo loop on its own graphite plate, cut to a circle and ringed.
struct WorkspaceLogo: View {
    var size: CGFloat = 46

    var body: some View {
        // The plate's rounded corners fall outside the circle, so scale it up a touch before clipping.
        LumoMark(size: size * 1.12)
            .frame(width: size, height: size)
            .clipShape(.circle)
            .overlay(Circle().strokeBorder(.white.opacity(0.22), lineWidth: 1))
            .shadow(color: .black.opacity(0.3), radius: 4, y: 2)
            .contentShape(.circle)
    }
}

/// The signed-in human: a round initial with a green presence dot.
struct MeAvatar: View {
    @Environment(AppModel.self) private var model
    var size: CGFloat = 34

    var body: some View {
        Text(String(model.meName.prefix(1)).uppercased())
            .font(.system(size: size * 0.44, weight: .bold, design: .rounded))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(Color(uiColor: Slack.rgb(0x1264A3)).gradient, in: .circle)
            .overlay(alignment: .bottomTrailing) {
                Circle().fill(Slack.presence).frame(width: size * 0.32, height: size * 0.32)
                    .overlay(Circle().stroke(Slack.background, lineWidth: 2))
                    .offset(x: 2, y: 2)
            }
    }
}

// MARK: Banners, tiles, chips

/// The dismissible banner with a lavender tag ("PRO" in Slack).
struct TagBanner: View {
    let tag: String
    let text: String
    var link: String?
    var linkAction: (() -> Void)?
    let close: () -> Void

    var body: some View {
        HStack(alignment: link == nil ? .center : .top, spacing: 12) {
            Text(tag)
                .font(.system(size: 12, weight: .bold))
                .foregroundStyle(Slack.background)
                .padding(.horizontal, 6).padding(.vertical, 4)
                .background(Slack.lavender, in: .rect(cornerRadius: 5))
            VStack(alignment: .leading, spacing: 2) {
                Text(text).font(.body.weight(link == nil ? .medium : .regular)).foregroundStyle(Slack.strong)
                if let link {
                    Button(link) { linkAction?() }.font(.body).foregroundStyle(Slack.link).buttonStyle(.plain)
                }
            }
            Spacer(minLength: 0)
            Button(action: close) {
                Image(systemName: "xmark").font(.body.weight(.medium)).foregroundStyle(Slack.muted).frame(width: 28, height: 28)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Dismiss")
        }
        .padding(.horizontal, 16).padding(.vertical, 12)
        .background(Slack.bannerFill, in: .rect(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Slack.bannerBorder))
    }
}

/// An outlined tile in Home's top row: icon, title, count.
struct SlackTile: View {
    let symbol: String
    let title: String
    let subtitle: String

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Image(systemName: symbol).font(.system(size: 20)).foregroundStyle(Slack.strong).frame(height: 26)
            Spacer(minLength: 0)
            Text(title).font(.body).foregroundStyle(Slack.text).lineLimit(1)
            Text(subtitle).font(.body).foregroundStyle(Slack.muted).lineLimit(1)
        }
        .padding(14)
        .frame(width: 104, height: 92, alignment: .leading)
        .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(Slack.outline))
        .contentShape(.rect)
    }
}

/// A filter chip: aubergine when on, outlined when off.
struct SlackChip: View {
    let title: String
    var symbol: String?
    let on: Bool
    let tap: () -> Void

    var body: some View {
        Button(action: tap) {
            HStack(spacing: 7) {
                if let symbol { Image(systemName: symbol).font(.system(size: 15)) }
                Text(title).font(.body.weight(on ? .semibold : .regular))
            }
            .foregroundStyle(on ? Slack.strong : Slack.muted)
            .padding(.horizontal, 14).frame(minWidth: 70, minHeight: 36)
            .background(on ? Slack.chipOn : .clear, in: .rect(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(on ? Slack.chipOnBorder : Slack.outline))
        }
        .buttonStyle(.plain)
        .sensoryFeedback(.selection, trigger: on)
    }
}

/// "AGENT", "APP", "YOU": a small grey badge after a name.
struct TypeBadge: View {
    let text: String

    var body: some View {
        Text(text.uppercased())
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(Slack.muted)
            .padding(.horizontal, 5).padding(.vertical, 2)
            .background(Slack.line, in: .rect(cornerRadius: 4))
    }
}

/// `#` in a rounded grey square, as in Search.
struct HashTile: View {
    var size: CGFloat = 26

    var body: some View {
        Image(systemName: "number").font(.system(size: size * 0.55, weight: .medium))
            .foregroundStyle(Slack.muted)
            .frame(width: size, height: size)
            .background(Slack.line, in: .rect(cornerRadius: 6))
    }
}

/// The aubergine floating "+" above the tab bar.
struct FloatingPlus: View {
    let tap: () -> Void

    var body: some View {
        Button(action: tap) {
            Image(systemName: "plus").font(.system(size: 24, weight: .regular)).foregroundStyle(Slack.strong)
                .frame(width: 58, height: 58)
                .glassEffect(.regular.interactive(), in: .circle)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("New message")
        .padding(.trailing, 18).padding(.bottom, 12)
    }
}

/// A full-width outlined button with an icon above the title ("Add description").
struct OutlineTile: View {
    let symbol: String
    let title: String
    let tap: () -> Void

    var body: some View {
        Button(action: tap) {
            VStack(spacing: 6) {
                Image(systemName: symbol).font(.system(size: 19))
                Text(title).font(.body.weight(.semibold))
            }
            .foregroundStyle(Slack.strong)
            .frame(maxWidth: .infinity, minHeight: 74)
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Slack.outline))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
    }
}

// MARK: Sidebar rows

/// A section header: optional icon, bold title with ">", and the collapse chevron at the right.
struct SectionHeader: View {
    let title: String
    var symbol: String?
    @Binding var expanded: Bool
    var open: (() -> Void)?

    var body: some View {
        HStack(spacing: 0) {
            Button { open?() ?? toggle() } label: {
                HStack(spacing: 14) {
                    if let symbol { Image(systemName: symbol).font(.system(size: 18)).frame(width: 26) }
                    Text(title).font(.body.weight(.bold))
                    Image(systemName: "chevron.right").font(.system(size: 13, weight: .bold))
                }
                .foregroundStyle(Slack.strong)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            Spacer()
            Button(action: toggle) {
                Image(systemName: "chevron.up").font(.system(size: 17, weight: .regular))
                    .foregroundStyle(Slack.muted)
                    .rotationEffect(.degrees(expanded ? 0 : 180))
                    .frame(width: 44, height: 36)
                    .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(expanded ? "Collapse \(title)" : "Expand \(title)")
        }
        .padding(.leading, 16).padding(.trailing, 6)
        .frame(height: 52)
    }

    private func toggle() { withAnimation(.snappy) { expanded.toggle() } }
}

/// One sidebar line: leading glyph, title (bold when unread), optional badge, unread count.
struct SidebarRow<Leading: View>: View {
    let title: String
    var bold = false
    var badge: String?
    var count = 0
    @ViewBuilder var leading: () -> Leading

    var body: some View {
        HStack(spacing: 14) {
            leading().frame(width: 26, height: 26)
            Text(title)
                .font(.body.weight(bold ? .bold : .regular))
                .foregroundStyle(bold ? Slack.strong : Slack.muted)
                .lineLimit(1)
            if let badge { TypeBadge(text: badge) }
            Spacer(minLength: 0)
            if count > 0 {
                Text("\(count)").font(.caption.weight(.bold)).foregroundStyle(.white)
                    .padding(.horizontal, 7).padding(.vertical, 2)
                    .background(Color(uiColor: Slack.rgb(0xCD2553)), in: .capsule)
            }
        }
        .padding(.horizontal, 16)
        .frame(height: 46)
        .contentShape(.rect)
    }
}

/// "+ Add channel", "+ Start a new message", "+ Add teammates".
struct AddRow: View {
    let title: String
    let tap: () -> Void

    var body: some View {
        Button(action: tap) {
            SidebarRow(title: title) {
                Image(systemName: "plus").font(.system(size: 20, weight: .light)).foregroundStyle(Slack.muted)
            }
        }
        .buttonStyle(.plain)
    }
}

/// Avatar for any author: agents get their colour square, the human gets the round presence avatar.
struct PersonAvatar: View {
    @Environment(AppModel.self) private var model
    let handle: String
    var size: CGFloat = 26

    var body: some View {
        if handle == model.meHandle || Theme.isHuman(handle) {
            MeAvatar(size: size)
        } else if handle == "lumo" {
            LumoMark(size: size)
        } else {
            Avatar(name: handle, size: size)
        }
    }
}

// MARK: Messages

/// "Nov 28th" over a hairline, as Slack separates days.
struct DaySeparator: View {
    let label: String

    var body: some View {
        Text(label).font(.footnote.weight(.medium)).foregroundStyle(Slack.muted)
            .frame(maxWidth: .infinity).padding(.top, 18).padding(.bottom, 2)
    }
}

/// A message, ChatGPT-style: yours is a grey bubble on the right; everyone else's is plain
/// markdown across the full width. Channels add a small name when the speaker changes.
struct SlackMessageRow: View {
    @Environment(AppModel.self) private var model
    let message: BoardMessage
    let compact: Bool
    var showName = false

    private var mine: Bool { message.author == model.meHandle || Theme.isHuman(message.author) }
    private var name: String {
        if message.author == "lumo" { return "Lumo" }
        return model.member(message.author).map { $0.display.isEmpty ? $0.handle : $0.display } ?? message.author
    }

    var body: some View {
        Group {
            if mine {
                let parts = Linkify.images(in: message.body)
                VStack(alignment: .trailing, spacing: 6) {
                    if !parts.images.isEmpty {
                        HStack(spacing: 6) { ForEach(parts.images, id: \.self) { AttachmentThumb(path: $0) } }
                    }
                    if !parts.text.isEmpty {
                        HStack {
                            Spacer(minLength: 56)
                            Text(markdown(parts.text)).font(.body).foregroundStyle(Slack.strong)
                                .padding(.horizontal, 16).padding(.vertical, 10)
                                .background(Slack.bubble, in: .rect(cornerRadius: 22, style: .continuous))
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .trailing)
                .padding(.top, compact ? 6 : 16)
            } else {
                VStack(alignment: .leading, spacing: 6) {
                    if showName && !compact {
                        HStack(spacing: 6) {
                            if let m = model.mascot(message.author) { Text(m).font(.system(size: 16)) }
                            Text(name).font(.footnote.weight(.semibold)).foregroundStyle(Slack.muted)
                        }
                    }
                    let parts = Linkify.images(in: message.body)
                    let shown = parts.images + Linkify.mentionedImages(in: parts.text).filter { !parts.images.contains($0) }
                    ForEach(Array(Artifacts.segments(parts.text).enumerated()), id: \.offset) { _, seg in
                        switch seg {
                        case .text(let t): MarkdownText(text: t).foregroundStyle(Slack.text)
                        case .page(let p): ArtifactEmbed(path: p)
                        }
                    }
                    if !shown.isEmpty {
                        ScrollView(.horizontal) {
                            HStack(spacing: 6) { ForEach(shown, id: \.self) { AttachmentThumb(path: $0, size: 96) } }
                        }
                        .scrollIndicators(.hidden)
                    }
                    if message.replies > 0 {
                        Label(Slackish.replies(message.replies), systemImage: "bubble.left")
                            .font(.footnote.weight(.semibold)).foregroundStyle(Slack.muted)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, compact ? 8 : 18)
            }
        }
        .padding(.horizontal, 16)
        .contextMenu {
            Button("Copy", systemImage: "doc.on.doc") { UIPasteboard.general.string = message.body }
        }
    }
}

/// The DMs empty state's speech bubble, drawn with shapes.
struct BubbleArt: View {
    var body: some View {
        ZStack {
            Ellipse().fill(Color(uiColor: Slack.rgb(0x5E2A66))).frame(width: 150, height: 92).offset(y: 12)
            Ellipse().fill(Color(uiColor: Slack.rgb(0xD5B9E0))).frame(width: 150, height: 86)
            HStack(spacing: 12) { ForEach(0..<3, id: \.self) { _ in Capsule().fill(Color(uiColor: Slack.rgb(0x6B2F73))).frame(width: 18, height: 9) } }
        }
        .overlay(alignment: .bottomLeading) {
            Image(systemName: "arrowtriangle.down.fill").font(.system(size: 30)).foregroundStyle(Color(uiColor: Slack.rgb(0x7A3A82)))
                .rotationEffect(.degrees(25)).offset(x: 12, y: 18)
        }
        .frame(width: 160, height: 120)
        .accessibilityHidden(true)
    }
}

/// Pushes a screen from any tab.
enum Route: Hashable {
    case channel(Channel)
    case code, chat, dash, activity, prs, sessions, agents, skills, usage, fuel, connections, browse, dms, automations
}

extension View {
    func slackRoutes() -> some View {
        navigationDestination(for: Route.self) { route in
            switch route {
            case .channel(let c): ChannelScreen(channel: c)
            case .code: CodeView()
            case .chat: LumoChatScreen()
            case .dash: DashView()
            case .activity: ActivityView(pushed: true)
            case .prs: PRsView()
            case .sessions: AgentsView()
            case .agents: MembersView()
            case .skills: SkillsView()
            case .usage: UsageView()
            case .fuel: FuelView()
            case .connections: ConnectionsView()
            case .browse: BrowseChannels()
            case .dms: DMsView()
            case .automations: AutomationsView()
            }
        }
    }

    /// An outlined, slightly raised card.
    func slackCard(padding: CGFloat = 14) -> some View {
        self.padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Slack.raised, in: .rect(cornerRadius: 14))
            .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(Slack.outline))
    }

    /// The near-black Slack canvas behind a screen.
    func slackCanvas() -> some View {
        background(Slack.background.ignoresSafeArea())
    }
}

/// Every agent gets its own animal: a big cast, no two agents share one, and the choice stays put
/// as agents come and go (each starts at a slot picked from its handle and takes the next free one).
enum Mascot {
    static let cast = [
        "🐐", "🐑", "🦌", "🐱", "🐶", "🦊", "🐼", "🐨", "🐰", "🐻", "🐯", "🦁", "🐧", "🐴", "🦄", "🐮",
        "🐵", "🦒", "🐘", "🦘", "🦙", "🦦", "🐬", "🐳", "🦭", "🦝", "🐺", "🦬", "🐏", "🐕", "🐈", "🐻‍❄️",
        "🦆", "🦢", "🦩", "🦚", "🦜", "🕊️", "🦔", "🦫", "🐫", "🦓", "🐂", "🐃", "🐎", "🐥", "🦮", "🐄",
    ]

    static func slot(_ handle: String) -> Int {
        // djb2: stable across launches, unlike hashValue.
        let h = handle.lowercased().unicodeScalars.reduce(UInt64(5381)) { ($0 &* 33) &+ UInt64($1.value) }
        return Int(h % UInt64(cast.count))
    }

    static func assign(_ handles: [String]) -> [String: String] {
        var taken = Set<Int>(), out: [String: String] = [:]
        for h in Set(handles).sorted() where h != "lumo" {
            guard taken.count < cast.count else { break }
            var i = slot(h)
            while taken.contains(i) { i = (i + 1) % cast.count }
            taken.insert(i); out[h] = cast[i]
        }
        return out
    }
}

/// While an agent works: its animal, its name and a pulsing ellipsis, just above the message box.
struct PeekingAgent: View {
    @Environment(AppModel.self) private var model
    let handle: String
    let name: String

    var body: some View {
        HStack(spacing: 8) {
            if let m = model.mascot(handle) { Text(m).font(.system(size: 22)) } else { Avatar(name: handle, size: 24) }
            Text("\(name) is on it").font(.subheadline.weight(.semibold)).foregroundStyle(Slack.strong)
            Image(systemName: "ellipsis").font(.subheadline.weight(.bold)).foregroundStyle(Slack.muted)
                .symbolEffect(.variableColor.iterative, options: .repeating)
        }
        .padding(.horizontal, 20).padding(.vertical, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}
