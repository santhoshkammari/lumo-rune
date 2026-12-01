import SwiftUI
import UIKit

/// Slack's look: aubergine header, near-black canvas, outlined tiles, lavender selection.
enum Slack {
    static func dyn(_ light: UIColor, _ dark: UIColor) -> Color {
        Color(uiColor: UIColor { $0.userInterfaceStyle == .dark ? dark : light })
    }

    static func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> UIColor {
        UIColor(red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255, blue: CGFloat(hex & 0xFF) / 255, alpha: a)
    }

    static let aubergine = Color(uiColor: rgb(0x4A154B))
    static let header = LinearGradient(colors: [Color(uiColor: rgb(0x4D1A50)), Color(uiColor: rgb(0x2A0A2D))], startPoint: .leading, endPoint: .trailing)
    static let background = dyn(.white, rgb(0x1A1D21))
    static let raised = dyn(rgb(0xF4F4F5), rgb(0x222529))
    static let line = dyn(rgb(0x000000, 0.10), rgb(0xFFFFFF, 0.10))
    static let outline = dyn(rgb(0x000000, 0.14), rgb(0xFFFFFF, 0.16))
    static let text = dyn(rgb(0x1D1C1D), rgb(0xD1D2D3))
    static let strong = dyn(rgb(0x1D1C1D), .white)
    static let muted = dyn(rgb(0x616061), rgb(0xABABAD))
    static let tabTint = dyn(rgb(0x611F69), rgb(0xD9B6F2))
    static let lavender = Color(uiColor: rgb(0xC9A5E9))
    static let chipOn = dyn(rgb(0xF3E8F6), rgb(0x3E1043))
    static let chipOnBorder = dyn(rgb(0x611F69, 0.45), rgb(0x6E2A73))
    static let fab = Color(uiColor: rgb(0x3B0F40))
    static let green = Color(uiColor: rgb(0x007A5A))
    static let send = Color(uiColor: rgb(0x148567))
    static let bannerFill = dyn(rgb(0xFDF6EC), rgb(0x2A1A0E))
    static let bannerBorder = dyn(rgb(0xE8C9A0), rgb(0x5C3B1C))
    static let link = dyn(rgb(0x1264A3), rgb(0x1D9BD1))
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
                Text(title).font(.system(size: 30, weight: .heavy)).foregroundStyle(.white).padding(.leading, 10)
                Spacer()
                Button { preferences = true } label: { MeAvatar(size: 34) }
                    .buttonStyle(.plain)
                    .padding(6)
                    .glassEffect(.regular.tint(Slack.aubergine.opacity(0.5)).interactive(), in: .circle)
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
                .background(Slack.fab.gradient, in: .circle)
                .overlay(Circle().strokeBorder(.white.opacity(0.22)))
                .shadow(color: .black.opacity(0.35), radius: 8, y: 4)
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
        VStack(alignment: .leading, spacing: 8) {
            Text(label).font(.subheadline.weight(.bold)).foregroundStyle(Slack.strong).padding(.leading, 12)
            Rectangle().fill(Slack.line).frame(height: 1)
        }
        .padding(.top, 14).padding(.bottom, 6)
    }
}

/// A Slack message: rounded-square avatar, bold name, grey time, body. Follow-ups fold under the first.
struct SlackMessageRow: View {
    @Environment(AppModel.self) private var model
    let message: BoardMessage
    let compact: Bool

    private var name: String {
        if message.author == model.meHandle || Theme.isHuman(message.author) { return model.meName }
        if message.author == "lumo" { return "Lumo" }
        return model.member(message.author).map { $0.display.isEmpty ? $0.handle : $0.display } ?? message.author
    }

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            if compact {
                Color.clear.frame(width: 38, height: 1)
            } else {
                PersonAvatar(handle: message.author, size: 38)
            }
            VStack(alignment: .leading, spacing: 3) {
                if !compact {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(name).font(.body.weight(.bold)).foregroundStyle(Slack.strong)
                        if model.member(message.author)?.kind == "agent" { TypeBadge(text: "Agent") }
                        if message.author == "lumo" { TypeBadge(text: "App") }
                        Text(Slackish.clock(message.at)).font(.caption).foregroundStyle(Slack.muted)
                    }
                }
                MarkdownText(text: message.body).foregroundStyle(Slack.text)
                if message.replies > 0 {
                    Label(Slackish.replies(message.replies), systemImage: "bubble.left")
                        .font(.footnote.weight(.semibold)).foregroundStyle(Slack.link)
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 16)
        .padding(.top, compact ? 2 : 10)
        .textSelection(.enabled)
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
    case code, chat, dash, prs, sessions, agents, skills, usage, fuel, connections, browse
}

extension View {
    func slackRoutes() -> some View {
        navigationDestination(for: Route.self) { route in
            switch route {
            case .channel(let c): ChannelScreen(channel: c)
            case .code: CodeView()
            case .chat: LumoChatScreen()
            case .dash: DashView()
            case .prs: PRsView()
            case .sessions: AgentsView()
            case .agents: MembersView()
            case .skills: SkillsView()
            case .usage: UsageView()
            case .fuel: FuelView()
            case .connections: ConnectionsView()
            case .browse: BrowseChannels()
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
