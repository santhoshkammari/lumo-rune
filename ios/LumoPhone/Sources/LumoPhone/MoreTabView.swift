import SwiftUI

/// The More tab: the workspaces you can switch between, the repo the Code and PR tabs show,
/// and Preferences/Help. A system List in the 4th tab destination — the official sidebarAdaptable
/// pattern, control layer only, no glass.
struct MoreTabView: View {
    @Environment(AppModel.self) private var model
    @State private var editing: Connection?
    @State private var adding = false
    @State private var preferences = false
    @State private var help = false

    var body: some View {
        List {
            Section {
                headerRow
            }
            Section("Workspaces") {
                ForEach(model.connections) { workspaceRow($0) }
                addRow("Add a workspace", "plus") { adding = true }
            }
            Section("Repo") {
                RepoMenu {
                    HStack(spacing: 14) {
                        Image(systemName: "folder").font(.title3).frame(width: 28)
                        Text(model.repoName).font(.body.weight(.semibold)).lineLimit(1)
                        Spacer()
                        Image(systemName: "chevron.up.chevron.down").font(.footnote.weight(.semibold)).foregroundStyle(Slack.muted)
                    }
                    .foregroundStyle(Slack.strong)
                    .frame(height: 48)
                    .contentShape(.rect)
                }
                addRow("Add a repo", "plus") { model.addingRepo = true }
            }
            Section {
                Button { preferences = true } label: { Label("Preferences", systemImage: "gearshape") }
                Button { help = true } label: { Label("Help", systemImage: "questionmark.circle") }
            }
        }
        .scrollIndicators(.hidden)
        .sheet(item: $editing) { ConnectionEditor(connection: $0) }
        .sheet(isPresented: $adding) { ConnectionEditor(connection: nil) }
        .sheet(isPresented: $preferences) { PreferencesView() }
        .sheet(isPresented: $help) { HelpView() }
    }

    /// The active workspace: the living loop, its name, and online status.
    private var headerRow: some View {
        HStack(spacing: 14) {
            WorkspaceLogo(size: 46)
            VStack(alignment: .leading, spacing: 3) {
                Text(model.active?.name ?? "Lumo").font(.headline).foregroundStyle(Slack.strong).lineLimit(1)
                HStack(spacing: 6) {
                    Circle().fill(model.reachable ? Slack.presence : Slack.muted).frame(width: 7, height: 7)
                    Text(model.reachable ? "Online" : "Offline")
                    Text("· " + (model.active?.host ?? "—"))
                }
                .font(.footnote).foregroundStyle(Slack.muted)
            }
            Spacer(minLength: 4)
        }
        .padding(.vertical, 6)
    }

    private func workspaceRow(_ c: Connection) -> some View {
        let on = c.id == model.active?.id
        return HStack(spacing: 14) {
            Button { if !on { model.use(c) } } label: {
                HStack(spacing: 14) {
                    Text(String(c.name.prefix(1)).uppercased())
                        .font(.headline.weight(.bold)).foregroundStyle(Slack.strong)
                        .frame(width: 38, height: 38)
                        .background(Slack.bubble, in: .rect(cornerRadius: 9))
                        .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(on ? Slack.strong : .clear, lineWidth: 1.5))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(c.name).font(.body.weight(.semibold)).foregroundStyle(Slack.strong).lineLimit(1)
                        HStack(spacing: 5) {
                            if on { Circle().fill(model.reachable ? Slack.presence : Slack.muted).frame(width: 7, height: 7) }
                            Text(on ? (model.reachable ? "Online" : "Offline") + " · " + c.host : c.host)
                                .font(.footnote).foregroundStyle(Slack.muted).lineLimit(1)
                        }
                    }
                    Spacer(minLength: 4)
                }
                .padding(.vertical, 4)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(on ? .isSelected : [])
            .accessibilityLabel(c.name)
            Menu {
                Button("Edit", systemImage: "pencil") { editing = c }
                Button("Delete", systemImage: "trash", role: .destructive) { delete(c) }
            } label: {
                Image(systemName: "ellipsis").font(.body.weight(.semibold)).foregroundStyle(Slack.muted).frame(width: 36, height: 36)
            }
            .accessibilityLabel("Workspace options")
        }
        .padding(.horizontal, 10)
    }

    private func addRow(_ title: String, _ symbol: String, _ tap: @escaping () -> Void) -> some View {
        Button(action: tap) {
            Label(title, systemImage: symbol).foregroundStyle(Slack.strong)
        }
        .buttonStyle(.plain)
    }

    private func delete(_ c: Connection) {
        model.connections.removeAll { $0.id == c.id }
        if let next = model.connections.first, model.activeID == c.id { model.use(next) }
        if model.connections.isEmpty { model.activeID = nil }
    }
}

/// You, your workspace, every screen that used to live in More, and the look of Home.
struct PreferencesView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @AppStorage("home.unreadsOnTop") private var unreadsOnTop = true
    @AppStorage("home.bannerHidden") private var bannerHidden = false
    @AppStorage("channel.tipHidden") private var tipHidden = false
    @AppStorage(AppTheme.key) private var theme = AppTheme.slate.rawValue
    @State private var path = NavigationPath()
    @State private var composing = false

    var body: some View {
        NavigationStack(path: $path) {
            Form {
                Section {
                    HStack(spacing: 14) {
                        MeAvatar(size: 52)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(model.meName).font(.title3.weight(.bold))
                            Text("@\(model.meHandle) · Active").font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 4)
                }
                Section("Workspace") {
                    LabeledContent("Connected to", value: model.active?.host ?? "—")
                    LabeledContent("Status", value: model.reachable ? "Online" : "Offline")
                    LabeledContent("Repository", value: model.repoName)
                    NavigationLink(value: Route.connections) { Label("Workspaces", systemImage: "server.rack") }
                }
                Section("Messages") {
                    NavigationLink(value: Route.dms) { Label("Direct messages", systemImage: "bubble.left.and.bubble.right") }
                    Button { composing = true } label: { Label("New message", systemImage: "square.and.pencil") }
                }
                Section("Agents") {
                    NavigationLink(value: Route.agents) { Label("Agents & teammates", systemImage: "person.2") }
                }
                Section("Assistant") {
                    NavigationLink(value: Route.chat) { Label("Lumo chat", systemImage: "sparkles") }
                    NavigationLink(value: Route.skills) { Label("Skills", systemImage: "bookmark") }
                    NavigationLink(value: Route.automations) { Label("Automations", systemImage: "clock.arrow.2.circlepath") }
                }
                Section("Usage") {
                    NavigationLink(value: Route.usage) { Label("AI usage", systemImage: "gauge.with.needle") }
                    NavigationLink(value: Route.fuel) { Label("Fuel", systemImage: "fuelpump") }
                }
                Section("Controls") {
                    NavigationLink { NotificationSettings() } label: { Label("Notifications", systemImage: "bell.badge") }
                    NavigationLink { DictationSettings() } label: { Label("Dictation", systemImage: "mic") }
                    NavigationLink { RewriteSettingsView() } label: { Label("Rewrite", systemImage: "sparkles") }
                }
                Section("Theme") {
                    ForEach(AppTheme.allCases) { t in
                        Button { withAnimation(.easeInOut(duration: 0.25)) { theme = t.rawValue } } label: {
                            HStack(spacing: 12) {
                                ThemeSwatch(theme: t)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(t.title).font(.body.weight(.semibold)).foregroundStyle(.primary)
                                    Text(t.blurb).font(.caption).foregroundStyle(.secondary)
                                }
                                Spacer()
                                if theme == t.rawValue || (theme == "solarized" && t == .solarizedLight) { Image(systemName: "checkmark").font(.body.weight(.bold)).foregroundStyle(.primary) }
                            }
                            .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                    }
                }
                Section("Home") {
                    Toggle("Unreads on top", isOn: $unreadsOnTop)
                    Toggle("Show the Lumo banner", isOn: Binding(get: { !bannerHidden }, set: { bannerHidden = !$0 }))
                    Toggle("Show channel tips", isOn: Binding(get: { !tipHidden }, set: { tipHidden = !$0 }))
                }
            }
            .slackRoutes()
            .navigationTitle("Preferences")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done", systemImage: "checkmark") { dismiss() } } }
            .sheet(isPresented: $composing) { NewMessageSheet { path.append(Route.channel($0)) } }
        }
    }
}

/// A mini preview of a theme: its canvas, a bubble, a text line and the link colour.
struct ThemeSwatch: View {
    let theme: AppTheme

    var body: some View {
        let h = theme.hex
        let col = { (x: UInt32) in Color(uiColor: Slack.rgb(x)) }
        return ZStack(alignment: .topLeading) {
            RoundedRectangle(cornerRadius: 9, style: .continuous).fill(col(h.0))
            VStack(alignment: .leading, spacing: 4) {
                Capsule().fill(col(h.4)).frame(width: 22, height: 4)
                Capsule().fill(col(h.5)).frame(width: 16, height: 4)
                HStack(spacing: 3) {
                    RoundedRectangle(cornerRadius: 3).fill(col(h.2)).frame(width: 14, height: 9)
                    Circle().fill(col(h.6)).frame(width: 9, height: 9)
                }
            }
            .padding(7)
        }
        .frame(width: 44, height: 44)
        .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(.primary.opacity(0.15)))
    }
}

/// Short how-tos for the Slack-style app.
struct HelpView: View {
    @Environment(\.dismiss) private var dismiss

    private let tips: [(String, String, String)] = [
        ("at", "Ask an agent", "Type @ in any channel and pick an agent. It replies in the channel."),
        ("bubble.left.and.bubble.right", "Direct messages", "Tap + then pick an agent to open a private DM."),
        ("square.slash", "Clear a channel", "Send /clear to wipe the conversation's history."),
        ("bell", "Activity", "Mentions, DMs and threads from agents land in Activity."),
        ("line.3.horizontal.decrease", "Sort and filter", "The filter button on Home sorts sections and hides what you don't need."),
        ("server.rack", "Workspaces", "Each workspace is one laptop running `lumo-rune serve`. Open the More tab (bottom right) to switch."),
    ]

    var body: some View {
        NavigationStack {
            List(tips, id: \.1) { symbol, title, text in
                HStack(alignment: .top, spacing: 14) {
                    Image(systemName: symbol).font(.title3).foregroundStyle(Slack.tabTint).frame(width: 30)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(title).font(.body.weight(.semibold))
                        Text(text).font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                .padding(.vertical, 4)
            }
            .navigationTitle("Help")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done", systemImage: "checkmark") { dismiss() } } }
        }
    }
}
