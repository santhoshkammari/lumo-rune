import SwiftUI

/// Slack's workspace switcher: slides in from the left over the dimmed app.
struct WorkspaceDrawer: View {
    @Environment(AppModel.self) private var model
    @State private var editing: Connection?
    @State private var adding = false
    @State private var preferences = false
    @State private var help = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Workspaces").font(.title2.weight(.heavy)).foregroundStyle(Slack.strong)
                .padding(.horizontal, 20).padding(.top, 14).padding(.bottom, 18)
            ScrollView {
                VStack(spacing: 6) {
                    ForEach(model.connections) { c in row(c) }
                }
                .padding(.horizontal, 12)
            }
            Spacer(minLength: 0)
            Rectangle().fill(Slack.line).frame(height: 1)
            VStack(spacing: 0) {
                footer("plus", "Add a Workspace") { adding = true }
                footer("gearshape", "Preferences") { preferences = true }
                footer("questionmark.circle", "Help") { help = true }
            }
            .padding(.vertical, 8)
        }
        .frame(maxHeight: .infinity, alignment: .top)
        .background(Slack.raised.ignoresSafeArea())
        .sheet(item: $editing) { ConnectionEditor(connection: $0) }
        .sheet(isPresented: $adding) { ConnectionEditor(connection: nil) }
        .sheet(isPresented: $preferences) { PreferencesView() }
        .sheet(isPresented: $help) { HelpView() }
    }

    private func row(_ c: Connection) -> some View {
        let on = c.id == model.active?.id
        return HStack(spacing: 14) {
            Text(String(c.name.prefix(1)).uppercased())
                .font(.title2.weight(.bold)).foregroundStyle(.white)
                .frame(width: 46, height: 46)
                .background(Slack.aubergine.gradient, in: .rect(cornerRadius: 10))
                .padding(3)
                .overlay(RoundedRectangle(cornerRadius: 13).strokeBorder(on ? Slack.strong : .clear, lineWidth: 2))
            VStack(alignment: .leading, spacing: 2) {
                Text(c.name).font(.body.weight(.bold)).foregroundStyle(Slack.strong).lineLimit(1)
                Text(c.host).font(.subheadline).foregroundStyle(Slack.muted).lineLimit(1)
            }
            Spacer(minLength: 4)
            Menu {
                Button("Edit", systemImage: "pencil") { editing = c }
                Button("Delete", systemImage: "trash", role: .destructive) { delete(c) }
            } label: {
                Image(systemName: "ellipsis").font(.body.weight(.semibold)).foregroundStyle(Slack.muted).frame(width: 36, height: 36)
            }
            .accessibilityLabel("Workspace options")
        }
        .padding(10)
        .background(on ? Slack.line : .clear, in: .rect(cornerRadius: 14))
        .contentShape(.rect)
        .onTapGesture {
            if !on { model.use(c) }
            withAnimation(.snappy) { model.drawer = false }
        }
    }

    private func footer(_ symbol: String, _ title: String, _ tap: @escaping () -> Void) -> some View {
        Button(action: tap) {
            HStack(spacing: 16) {
                Image(systemName: symbol).font(.title3).frame(width: 28)
                Text(title).font(.body)
                Spacer()
            }
            .foregroundStyle(Slack.strong)
            .padding(.horizontal, 20).frame(height: 50).contentShape(.rect)
        }
        .buttonStyle(.plain)
    }

    private func delete(_ c: Connection) {
        model.connections.removeAll { $0.id == c.id }
        if let next = model.connections.first, model.activeID == c.id { model.use(next) }
        if model.connections.isEmpty { model.activeID = nil }
    }
}

/// You, the connection, and the look of Home.
struct PreferencesView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @AppStorage("home.unreadsOnTop") private var unreadsOnTop = true
    @AppStorage("home.bannerHidden") private var bannerHidden = false
    @AppStorage("channel.tipHidden") private var tipHidden = false

    var body: some View {
        NavigationStack {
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
                }
                Section("Home") {
                    Toggle("Unreads on top", isOn: $unreadsOnTop)
                    Toggle("Show the Lumo banner", isOn: Binding(get: { !bannerHidden }, set: { bannerHidden = !$0 }))
                    Toggle("Show channel tips", isOn: Binding(get: { !tipHidden }, set: { tipHidden = !$0 }))
                }
            }
            .navigationTitle("Preferences")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done", systemImage: "checkmark") { dismiss() } } }
        }
    }
}

/// Short how-tos for the Slack-style app.
struct HelpView: View {
    @Environment(\.dismiss) private var dismiss

    private let tips: [(String, String, String)] = [
        ("at", "Ask an agent", "Type @ in any channel and pick an agent. It replies in the channel."),
        ("bubble.left.and.bubble.right", "Direct messages", "Tap an agent under Agents & Apps to open a private DM."),
        ("square.slash", "Clear a channel", "Send /clear to wipe the conversation's history."),
        ("bell", "Activity", "Mentions, DMs and threads from agents land in Activity."),
        ("line.3.horizontal.decrease", "Sort and filter", "The filter button on Home sorts sections and hides what you don't need."),
        ("server.rack", "Workspaces", "Each workspace is one laptop running `lumo-rune serve`. Tap the logo to switch."),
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
