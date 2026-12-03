import SwiftUI

/// Slack's workspace switcher: slides in from the left over the dimmed app.
struct WorkspaceDrawer: View {
    @Environment(AppModel.self) private var model
    @State private var editing: Connection?
    @State private var adding = false
    @State private var preferences = false
    @State private var composing = false
    @AppStorage("sidebar.pinnedAgents") private var pinnedRaw = ""
    @State private var editingAgent: Member?
    @State private var removing: Member?
    @State private var agentError: String?

    private var pinned: Set<String> { Set(pinnedRaw.split(separator: ",").map(String.init)) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    title("Workspaces")
                    VStack(spacing: 4) { ForEach(model.connections) { c in row(c) } }
                        .padding(.horizontal, 10)
                    footer("plus", "Add a workspace") { adding = true }
                    agentSections
                }
                .padding(.top, 6)
            }
            .scrollIndicators(.hidden)
            HStack(spacing: 10) {
                Button { composing = true } label: {
                    Label("New message", systemImage: "square.and.pencil")
                }
                .buttonStyle(.glass)
                .accessibilityLabel("New message")
                Spacer()
                Button { preferences = true } label: {
                    Image(systemName: "gear")
                }
                .buttonStyle(.glass)
                .accessibilityLabel("Preferences")
            }
            .controlSize(.large)
            .padding(.horizontal, 12).padding(.vertical, 4)
        }
        .frame(maxHeight: .infinity, alignment: .top)
        .background(Slack.background.ignoresSafeArea())
        .overlay(alignment: .trailing) { Rectangle().fill(Slack.line).frame(width: 1) }
        .sheet(item: $editing) { ConnectionEditor(connection: $0) }
        .sheet(isPresented: $adding) { ConnectionEditor(connection: nil) }
        .sheet(isPresented: $preferences) { PreferencesView() }
        .sheet(item: $editingAgent) { AgentEditor(member: $0) }
        .confirmationDialog(removing.map { "Remove @\($0.handle)?" } ?? "", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { m in
            Button("Remove @\(m.handle)", role: .destructive) { Task { await remove(m) } }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("The agent is hidden and its DM archived. Adding it again brings both back.")
        }
        .sheet(isPresented: $composing) {
            NewMessageSheet { c in
                model.tab = "home"
                withAnimation(.snappy) { model.go = .channel(c) }
                withAnimation(.snappy(duration: 0.25)) { model.drawer = false }
            }
        }
    }

    /// Pinned agents (only when there are some), then every agent with Kiwi always first. Follows
    /// the agent list, so an agent added or removed anywhere shows up or drops out here.
    @ViewBuilder private var agentSections: some View {
        let lists = Slackish.sidebarAgents(model.agents.map(\.handle), pinned: pinned)
        if !lists.pinned.isEmpty {
            title("Pinned")
            ForEach(lists.pinned, id: \.self) { agentRow($0) }
        }
        if !lists.rest.isEmpty {
            title("Agents")
            ForEach(lists.rest, id: \.self) { agentRow($0) }
        }
        if let agentError { ErrorPill(text: agentError).padding(.horizontal, 20).padding(.top, 8) }
    }

    @ViewBuilder private func agentRow(_ handle: String) -> some View {
        if let m = model.agents.first(where: { $0.handle == handle }) {
            let main = m.handle == Slackish.voiceAgent
            let isPinned = pinned.contains(m.handle)
            Button { Task { await openDM(m.handle) } } label: {
                HStack(spacing: 14) {
                    PersonAvatar(handle: m.handle, size: 28)
                    Text(m.display.isEmpty ? m.handle : m.display)
                        .font(.body).foregroundStyle(Slack.strong).lineLimit(1)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 20).frame(height: 46).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .contextMenu {
                if !main {
                    Button(isPinned ? "Unpin" : "Pin", systemImage: isPinned ? "pin.slash" : "pin") { togglePin(m.handle) }
                }
                Button("Edit", systemImage: "pencil") { editingAgent = m }
                if !main {
                    Button("Delete", systemImage: "trash", role: .destructive) { removing = m }
                }
            }
        }
    }

    private func openDM(_ handle: String) async {
        do {
            let c = try await model.dm(with: handle)
            agentError = nil
            model.tab = "home"
            withAnimation(.snappy) { model.go = .channel(c) }
            withAnimation(.snappy(duration: 0.25)) { model.drawer = false }
        } catch {
            agentError = error.localizedDescription
        }
    }

    private func togglePin(_ handle: String) {
        var set = pinned
        if set.contains(handle) { set.remove(handle) } else { set.insert(handle) }
        pinnedRaw = set.sorted().joined(separator: ",")
    }

    private func remove(_ m: Member) async {
        do {
            let _: Done = try await model.lumo.post("/api/members/\(m.handle)/delete")
            agentError = nil
            var set = pinned
            set.remove(m.handle)
            pinnedRaw = set.sorted().joined(separator: ",")
        } catch {
            agentError = error.localizedDescription
        }
        await model.refresh()
        await model.loadChannels()
    }

    private func title(_ text: String) -> some View {
        Text(text).font(.footnote.weight(.semibold)).foregroundStyle(Slack.muted).textCase(.uppercase)
            .padding(.horizontal, 20).padding(.top, 18).padding(.bottom, 8)
    }

    private func row(_ c: Connection) -> some View {
        let on = c.id == model.active?.id
        return HStack(spacing: 14) {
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
            Menu {
                Button("Edit", systemImage: "pencil") { editing = c }
                Button("Delete", systemImage: "trash", role: .destructive) { delete(c) }
            } label: {
                Image(systemName: "ellipsis").font(.body.weight(.semibold)).foregroundStyle(Slack.muted).frame(width: 36, height: 36)
            }
            .accessibilityLabel("Workspace options")
        }
        .padding(.horizontal, 10).padding(.vertical, 6)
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

/// You, your workspace, every screen that used to live in More, and the look of Home.
struct PreferencesView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @AppStorage("home.unreadsOnTop") private var unreadsOnTop = true
    @AppStorage("home.bannerHidden") private var bannerHidden = false
    @AppStorage("channel.tipHidden") private var tipHidden = false
    @AppStorage(AppTheme.key) private var theme = AppTheme.slate.rawValue
    @State private var path = NavigationPath()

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


