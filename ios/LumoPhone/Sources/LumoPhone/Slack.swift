import SwiftUI
import UIKit

/// ChatGPT's dark look on Slack's layout: pure black canvas, neutral greys, white accents, no tints.
enum Slack {
    static func dyn(_ light: UIColor, _ dark: UIColor) -> Color {
        Color(uiColor: UIColor { $0.userInterfaceStyle == .dark ? dark : light })
    }

    static func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> UIColor {
        UIColor(red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255, blue: CGFloat(hex & 0xFF) / 255, alpha: a)
    }

    static let aubergine = Color(uiColor: rgb(0x2F2F2F))
    static let header = LinearGradient(colors: [background, background], startPoint: .leading, endPoint: .trailing)
    static let background = dyn(.white, rgb(0x1A1D21))
    static let raised = dyn(rgb(0xF4F4F4), rgb(0x222529))
    /// Your message bubble, like ChatGPT's.
    static let bubble = dyn(rgb(0xF0F0F0), rgb(0x313338))
    static let line = dyn(rgb(0x000000, 0.10), rgb(0xFFFFFF, 0.10))
    static let outline = dyn(rgb(0x000000, 0.14), rgb(0xFFFFFF, 0.16))
    static let text = dyn(rgb(0x0D0D0D), rgb(0xECECEC))
    static let strong = dyn(rgb(0x0D0D0D), .white)
    static let muted = dyn(rgb(0x5D5D5D), rgb(0x9B9B9B))
    static let tabTint = dyn(.black, .white)
    static let lavender = dyn(rgb(0x5D5D5D), rgb(0xB4B4B4))
    static let chipOn = dyn(rgb(0xE8E8E8), rgb(0x2F2F2F))
    static let chipOnBorder = dyn(rgb(0x000000, 0.2), rgb(0xFFFFFF, 0.22))
    static let fab = Color(uiColor: rgb(0x2F2F2F))
    static let green = dyn(rgb(0x2F2F2F), rgb(0x2F2F2F))
    static let send = dyn(.black, .white)
    static let bannerFill = dyn(rgb(0xF4F4F4), rgb(0x222529))
    static let bannerBorder = dyn(rgb(0x000000, 0.12), rgb(0xFFFFFF, 0.12))
    static let link = dyn(rgb(0x1264A3), rgb(0x1D9BD1))
    static let presence = Color(uiColor: rgb(0x2BAC76))
    /// Text on a `send`-coloured button.
    static let onSend = dyn(.white, .black)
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
                Text(title).font(.system(size: 30, weight: .heavy)).foregroundStyle(.white).padding(.leading, 10)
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
                    .overlay(Circle().stroke(Color(uiColor: Slack.rgb(0x2A0A2D)), lineWidth: 2))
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
                .foregroundStyle(.white)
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
            Image(systemName: "plus").font(.system(size: 24, weight: .regular)).foregroundStyle(.white)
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
                HStack {
                    Spacer(minLength: 56)
                    Text(markdown(message.body)).font(.body).foregroundStyle(Slack.strong)
                        .padding(.horizontal, 16).padding(.vertical, 10)
                        .background(Slack.bubble, in: .rect(cornerRadius: 22, style: .continuous))
                }
                .padding(.top, compact ? 6 : 16)
            } else {
                VStack(alignment: .leading, spacing: 6) {
                    if showName && !compact {
                        HStack(spacing: 6) {
                            if let m = model.mascot(message.author) { Text(m).font(.system(size: 16)) }
                            Text(name).font(.footnote.weight(.semibold)).foregroundStyle(Slack.muted)
                        }
                    }
                    MarkdownText(text: message.body).foregroundStyle(Slack.text)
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
    case code, chat, dash, activity, prs, sessions, agents, skills, usage, fuel, connections, browse, dms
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
        "🐱", "🦊", "🐼", "🐸", "🐨", "🐙", "🐧", "🐰", "🐵", "🦝", "🐯", "🐻", "🦄", "🐳", "🐝", "🦖",
        "🐶", "🐹", "🐭", "🦁", "🐮", "🐷", "🐔", "🐤", "🦆", "🦅", "🦇", "🐺", "🐗", "🐴", "🐛", "🦋",
        "🐌", "🐞", "🐢", "🐍", "🦎", "🦕", "🦑", "🦐", "🦀", "🐡", "🐠", "🐬", "🦭", "🐊", "🦓", "🦍",
        "🦧", "🐘", "🦛", "🦏", "🐪", "🦒", "🦘", "🦬", "🐏", "🦙", "🐐", "🦌", "🦩", "🦚", "🦜", "🦢",
        "🦤", "🐿️", "🦔", "🦦", "🦥", "🦨", "🦡", "🐓", "🦃", "🕊️", "🐇", "🐈", "🐕", "🦮", "🐉", "🐲",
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

/// While an agent works, its character climbs up behind the message box like a cat on a wall,
/// sways and looks around, with a small "on it" bubble.
struct PeekingAgent: View {
    @Environment(AppModel.self) private var model
    let handle: String
    let name: String
    @State private var up = false

    var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            Group {
                if let m = model.mascot(handle) { Text(m).font(.system(size: 38)) } else { Avatar(name: handle, size: 34) }
            }
                .phaseAnimator([0, 1, 2, 3, 4, 5]) { face, phase in
                    face
                        .rotationEffect(.degrees([0, -12, 0, 12, 0, 0][phase]), anchor: .bottom)
                        .offset(y: [0, -3, 0, -3, -9, 0][phase])
                        .scaleEffect(x: phase == 2 ? -1 : 1)
                } animation: { phase in
                    phase == 4 ? .spring(duration: 0.3, bounce: 0.6) : .easeInOut(duration: 0.5)
                }
                .offset(y: up ? 10 : 56)
            HStack(spacing: 4) {
                Text("\(name) is on it").font(.caption.weight(.semibold)).foregroundStyle(Slack.strong)
                Image(systemName: "ellipsis").font(.caption.weight(.bold)).foregroundStyle(Slack.muted)
                    .symbolEffect(.variableColor.iterative, options: .repeating)
            }
            .padding(.horizontal, 10).padding(.vertical, 6)
            .glassEffect(.regular, in: .capsule)
            .padding(.bottom, 14)
            .opacity(up ? 1 : 0)
            .scaleEffect(up ? 1 : 0.6, anchor: .bottomLeading)
            Spacer(minLength: 0)
        }
        .frame(height: 52, alignment: .bottom)
        .clipped()
        .padding(.leading, 30)
        .onAppear { withAnimation(.spring(duration: 0.55, bounce: 0.45).delay(0.05)) { up = true } }
        .accessibilityLabel("\(name) is working")
    }
}
