import Charts
import SwiftUI

/// Saved laptops: tap to switch, swipe to edit or delete.
struct ConnectionsView: View {
    @Environment(\.accent) private var accent
    @Environment(AppModel.self) private var model
    @State private var editing: Connection?
    @State private var adding = false

    var body: some View {
        List {
            Section {
                ForEach(model.connections) { connection in
                    Button {
                        model.use(connection)
                    } label: {
                        HStack(spacing: 12) {
                            IconTile(symbol: "laptopcomputer")
                            VStack(alignment: .leading, spacing: 2) {
                                Text(connection.name).foregroundStyle(.primary)
                                Text(connection.host).font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            if connection.id == model.active?.id {
                                Image(systemName: "checkmark").font(.body.weight(.semibold)).foregroundStyle(accent)
                            }
                        }
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .swipeActions {
                        Button("Delete", systemImage: "trash", role: .destructive) { remove(connection) }
                        Button("Edit", systemImage: "pencil") { editing = connection }.tint(accent)
                    }
                    .contextMenu {
                        Button("Edit", systemImage: "pencil") { editing = connection }
                        Button("Delete", systemImage: "trash", role: .destructive) { remove(connection) }
                    }
                }
            } footer: {
                Text("Each connection is a laptop running `lumo-rune serve`. Tap one to switch.")
            }
            Section {
                Button("Add Connection", systemImage: "plus.circle.fill") { adding = true }
            }
        }
        .scrollContentBackground(.hidden)
        .slackCanvas()
        .navigationTitle("Workspaces")
        .sheet(isPresented: $adding) { ConnectionEditor(connection: nil) }
        .sheet(item: $editing) { ConnectionEditor(connection: $0) }
    }

    private func remove(_ connection: Connection) {
        model.connections.removeAll { $0.id == connection.id }
        if model.activeID == connection.id, let next = model.connections.first {
            model.use(next)
        } else if model.connections.isEmpty {
            model.activeID = nil
        }
    }
}

/// Board agents: each one runs as its own OpenCode agent, model and reasoning effort.
/// Tap an agent to message it; the info button edits it.
struct MembersView: View {
    @Environment(AppModel.self) private var model
    @State private var editing: Member?
    @State private var adding = false
    @State private var opened: Channel?
    @State private var opening: String?
    @State private var error: String?
    @State private var followUp = "steer"

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let error { ErrorPill(text: error).padding(.horizontal) }
                followUpPicker
                ForEach(model.agents) { m in
                    HStack(spacing: 0) {
                        Button { Task { await open(m.handle) } } label: { AgentRow(member: m, busy: opening == m.handle) }
                            .buttonStyle(.plain)
                            .disabled(opening != nil)
                        Button { editing = m } label: {
                            Image(systemName: "info.circle").font(.title3).foregroundStyle(Slack.muted).frame(width: 48, height: 56)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Edit \(m.display)")
                    }
                    .padding(.leading, 16).padding(.trailing, 4)
                }
                AddRow(title: "Add teammates") { adding = true }
                Text("Tag @handle in any channel, or tap an agent to DM it. Each agent keeps its own session per channel.")
                    .font(.footnote).foregroundStyle(Slack.muted).padding(16)
            }
        }
        .slackCanvas()
        .navigationTitle("Agents")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { Button("New agent", systemImage: "plus") { adding = true } }
        .refreshable { await model.refresh() }
        .navigationDestination(item: $opened) { ChannelScreen(channel: $0) }
        .sheet(item: $editing) { AgentEditor(member: $0) }
        .sheet(isPresented: $adding) { AgentEditor(member: nil) }
    }

    private func open(_ handle: String) async {
        opening = handle
        defer { opening = nil }
        do { opened = try await model.dm(with: handle); error = nil } catch { self.error = error.localizedDescription }
    }
}

struct AgentRow: View {
    let member: Member
    var busy = false

    var body: some View {
        HStack(spacing: 12) {
            Avatar(name: member.handle, size: 40).overlay { if busy { ProgressView() } }
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(member.display.isEmpty ? member.handle : member.display).font(.body.weight(.bold)).foregroundStyle(Slack.strong)
                }
                Text("@\(member.handle) · \(member.runsAs)").font(.subheadline).foregroundStyle(Slack.muted).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 8)
        .contentShape(.rect)
    }
}

extension Member {
    /// "Plan · inkling-2-mini · High"
    var runsAs: String {
        [agent.isEmpty ? "Build" : agent.capitalized,
         model.isEmpty ? "Default model" : String(model.split(separator: "/").last ?? ""),
         effort.capitalized].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// Create or edit an agent: who it is, what it runs as, where, and its role.
struct AgentEditor: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let member: Member?
    @State private var handle = ""
    @State private var display = ""
    @State private var agent = ""
    @State private var modelID = "inkling-gpu4/inkling-2-mini"
    @State private var effort = ""
    @State private var directory = ""
    @State private var persona = ""
    @State private var catalog: Catalog?
    @State private var error: String?
    @State private var saving = false

    private var efforts: [String] { catalog?.models.first { $0.id == modelID }?.efforts ?? [] }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack(spacing: 14) {
                        Avatar(name: handle.isEmpty ? "?" : handle, size: 52)
                        VStack(alignment: .leading, spacing: 6) {
                            TextField("handle", text: $handle)
                                .font(.headline)
                                .textInputAutocapitalization(.never).autocorrectionDisabled()
                                .disabled(member != nil)
                            TextField("Display name", text: $display).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 4)
                }
                Section {
                    Picker("Agent", selection: $agent) {
                        Text("Default").tag("")
                        ForEach(catalog?.agents ?? [], id: \.id) { Text($0.name.capitalized).tag($0.id) }
                    }
                    NavigationLink {
                        ModelPicker(catalog: catalog, selection: $modelID)
                    } label: {
                        LabeledContent("Model") {
                            Text(catalog?.models.first { $0.id == modelID }?.name ?? (modelID.isEmpty ? "Default" : modelID))
                                .lineLimit(1)
                        }
                    }
                    if !efforts.isEmpty {
                        Picker("Reasoning", selection: $effort) {
                            Text("Default").tag("")
                            ForEach(efforts, id: \.self) { Text($0.capitalized).tag($0) }
                        }
                    }
                } header: {
                    Text("Runs as")
                } footer: {
                    Text("The OpenCode agent, provider/model and reasoning effort for every turn this agent takes.")
                }
                Section("Folder") {
                    TextField("/home/ntlpt24/Master/Projects/workspace", text: $directory)
                        .font(.callout.monospaced())
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                }
                Section("Role") {
                    TextField("What this agent owns and how it works", text: $persona, axis: .vertical)
                        .lineLimit(4...12)
                }
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
            }
            .navigationTitle(member == nil ? "New Agent" : member!.display)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save", systemImage: "checkmark") { Task { await save() } }
                        .disabled(handle.count < 2 || saving)
                }
            }
            .onChange(of: modelID) { if !efforts.contains(effort) { effort = "" } }
            .task {
                if let m = member {
                    handle = m.handle; display = m.display; agent = m.agent; modelID = m.model
                    effort = m.effort; directory = m.directory; persona = m.persona
                }
                do { catalog = try await model.lumo.get("/api/catalog") } catch { self.error = error.localizedDescription }
            }
        }
    }

    private func save() async {
        saving = true
        defer { saving = false }
        do {
            let _: Done = try await model.lumo.post("/api/members", [
                "handle": handle, "display": display, "agent": agent, "model": modelID,
                "effort": effort, "directory": directory, "persona": persona,
            ])
            await model.refresh()
            dismiss()
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// Every model OpenCode offers, grouped by provider, searchable.
struct ModelPicker: View {
    @Environment(\.accent) private var accent
    let catalog: Catalog?
    @Binding var selection: String
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""

    var body: some View {
        let models = (catalog?.models ?? []).filter { query.isEmpty || $0.id.localizedCaseInsensitiveContains(query) || $0.name.localizedCaseInsensitiveContains(query) }
        let providers = Array(Set(models.map(\.provider))).sorted()
        List {
            ForEach(providers, id: \.self) { provider in
                Section(provider) {
                    ForEach(models.filter { $0.provider == provider }) { m in
                        Button {
                            selection = m.id
                            dismiss()
                        } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(m.name).foregroundStyle(.primary)
                                    if !m.efforts.isEmpty {
                                        Text("Reasoning: " + m.efforts.joined(separator: ", ")).font(.caption2).foregroundStyle(.secondary)
                                    }
                                }
                                Spacer()
                                if m.id == selection { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(accent) }
                            }
                            .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
        .overlay { if catalog == nil { ProgressView() } }
        .searchable(text: $query, prompt: "Search models")
        .navigationTitle("Model")
    }
}

struct SkillsView: View {
    @Environment(AppModel.self) private var model
    @State private var query = ""

    var body: some View {
        Loader(key: "skills") {
            let list: [Skill] = try await model.lumo.get("/api/skills")
            return list
        } content: { skills, _ in
            let shown = skills.filter { Slackish.matches(query, $0.name, $0.description) }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach([false, true], id: \.self) { workflow in
                        let list = shown.filter { $0.workflow == workflow }
                        if !list.isEmpty {
                            Text(workflow ? "Workflows" : "Skills").font(.headline.weight(.bold)).foregroundStyle(Slack.strong)
                                .padding(.horizontal, 16).padding(.top, 18).padding(.bottom, 6)
                            ForEach(list) { s in
                                HStack(alignment: .top, spacing: 12) {
                                    Image(systemName: workflow ? "arrow.triangle.branch" : "book.closed")
                                        .font(.system(size: 16, weight: .medium)).foregroundStyle(Slack.tabTint)
                                        .frame(width: 34, height: 34).background(Slack.chipOn, in: .rect(cornerRadius: 8))
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(s.name).font(.body.weight(.semibold)).foregroundStyle(Slack.strong)
                                        Text(s.description).font(.subheadline).foregroundStyle(Slack.muted).lineLimit(3)
                                    }
                                }
                                .padding(.horizontal, 16).padding(.vertical, 8)
                            }
                        }
                    }
                    if shown.isEmpty { ContentUnavailableView.search(text: query).padding(.top, 40) }
                }
            }
            .searchable(text: $query, prompt: "Search skills")
        }
        .slackCanvas()
        .navigationTitle("Skills")
        .navigationBarTitleDisplayMode(.inline)
    }
}

struct UsageView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Loader(key: "usage") {
            let list: [Usage] = try await model.lumo.get("/api/usage")
            return list
        } content: { usage, _ in
            ScrollView {
                VStack(spacing: 12) {
                    ForEach(usage) { u in UsageCard(usage: u) }
                    if usage.isEmpty {
                        ContentUnavailableView("No usage yet", systemImage: "gauge.with.needle", description: Text("Limits show up after the first AI call."))
                    }
                }
                .padding(16)
            }
        }
        .slackCanvas()
        .navigationTitle("AI usage")
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct UsageCard: View {
    let usage: Usage

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text(usage.provider).font(.headline.weight(.bold)).foregroundStyle(Slack.strong)
                if !usage.plan.isEmpty { TypeBadge(text: usage.plan) }
                Spacer()
            }
            if !usage.error.isEmpty { Text(usage.error).font(.caption).foregroundStyle(.red) }
            ForEach(usage.windows, id: \.name) { w in
                VStack(alignment: .leading, spacing: 5) {
                    HStack {
                        Text(w.name).font(.subheadline.weight(.semibold)).foregroundStyle(Slack.text)
                        Spacer()
                        Text("\(Int(w.used))%").font(.subheadline.monospacedDigit().weight(.bold))
                            .foregroundStyle(w.used > 80 ? Theme.closed : Slack.strong)
                    }
                    ProgressView(value: min(w.used, 100), total: 100).tint(w.used > 80 ? Theme.closed : Slack.send)
                    if !ago(w.reset).isEmpty {
                        Text("Resets \(timeLabel(w.reset))").font(.caption).foregroundStyle(Slack.muted)
                    }
                }
            }
        }
        .slackCard()
    }
}

struct FuelView: View {
    @Environment(AppModel.self) private var model
    @State private var hours = 24

    var body: some View {
        Loader(key: "\(hours)") {
            let f: Fuel = try await model.lumo.get("/api/fuel", ["hours": "\(hours)"])
            return f
        } content: { (f: Fuel, _) in
            FuelBody(f: f, hours: $hours)
        }
        .slackCanvas()
        .navigationTitle("Fuel")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// Tokens, calls and models over the last day, week or month, as Slack-style cards.
struct FuelBody: View {
    let f: Fuel
    @Binding var hours: Int

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 8) {
                    ForEach([(24, "24 hours"), (168, "7 days"), (720, "30 days")], id: \.0) { h, label in
                        SlackChip(title: label, on: hours == h) { hours = h }
                    }
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text("Tokens").font(.subheadline).foregroundStyle(Slack.muted)
                    Text(compact(f.tokens)).font(.system(size: 40, weight: .heavy, design: .rounded)).foregroundStyle(Slack.strong)
                    chart.frame(height: 140).padding(.top, 6)
                }
                .slackCard()
                LazyVGrid(columns: [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)], spacing: 10) {
                    stat("text.bubble", "Output tokens", compact(f.output))
                    stat("bolt", "Calls", "\(f.calls)")
                    stat("bolt.horizontal.circle", "Sessions", "\(f.sessions)")
                    stat("paperplane", "Prompts", "\(f.prompts)")
                    if f.cost > 0 { stat("dollarsign.circle", "Cost", f.cost.formatted(.currency(code: "USD"))) }
                }
                if !f.models.isEmpty {
                    Text("Models").font(.headline.weight(.bold)).foregroundStyle(Slack.strong).padding(.top, 6)
                    VStack(spacing: 14) {
                        ForEach(f.models) { m in
                            VStack(alignment: .leading, spacing: 5) {
                                HStack {
                                    Text(m.model).font(.subheadline.weight(.semibold)).foregroundStyle(Slack.text).lineLimit(1)
                                    Spacer()
                                    Text(compact(m.tokens)).font(.subheadline.monospacedDigit()).foregroundStyle(Slack.muted)
                                }
                                ProgressView(value: Double(m.tokens), total: Double(max(f.tokens, 1))).tint(Slack.send)
                                Text(Slackish.plural(m.calls, "call")).font(.caption).foregroundStyle(Slack.muted)
                            }
                        }
                    }
                    .slackCard()
                }
            }
            .padding(16)
        }
    }

    private func stat(_ symbol: String, _ title: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Image(systemName: symbol).font(.system(size: 17)).foregroundStyle(Slack.strong)
            Text(value).font(.title2.weight(.bold)).foregroundStyle(Slack.strong).lineLimit(1).minimumScaleFactor(0.6)
            Text(title).font(.subheadline).foregroundStyle(Slack.muted)
        }
        .slackCard()
    }

    private var chart: some View {
        let bars = Array(f.perHour.enumerated())
        return Chart(bars, id: \.offset) { (bar: EnumeratedSequence<[Int]>.Element) in
            BarMark(x: .value("Hour", bar.offset), y: .value("Tokens", bar.element))
                .foregroundStyle(Slack.lavender.gradient)
                .cornerRadius(2)
        }
        .chartXAxis(.hidden)
        .chartYAxis {
            AxisMarks { value in
                AxisGridLine()
                AxisValueLabel {
                    if let n = value.as(Int.self) { Text(compact(n)) }
                }
            }
        }
    }
}

func compact(_ n: Int) -> String {
    // en_GB so big counts read 1.2M / 3.4B, never lakh or crore from an Indian phone locale.
    n.formatted(.number.notation(.compactName).precision(.fractionLength(0...1)).locale(Locale(identifier: "en_GB")))
}


/// What a message to a busy agent does, on every surface: OpenCode's steer (default) or queue.
private struct FollowUp: Decodable { let followUp: String }

extension MembersView {
    var followUpPicker: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("When an agent is busy").font(.caption.weight(.semibold)).foregroundStyle(Slack.muted)
            Picker("When an agent is busy", selection: Binding(get: { followUp }, set: { v in Task { await setFollowUp(v) } })) {
                Text("Steer").tag("steer")
                Text("Queue").tag("queue")
            }
            .pickerStyle(.segmented)
            Text(followUp == "queue" ? "Your message waits and runs as the next turn." : "Your message joins the turn it is running, at its next step.")
                .font(.caption).foregroundStyle(Slack.muted)
        }
        .padding(.horizontal).padding(.vertical, 10)
        .task { if let f: FollowUp = try? await model.lumo.get("/api/settings/follow-up") { followUp = f.followUp } }
    }

    func setFollowUp(_ v: String) async {
        do {
            let f: FollowUp = try await model.lumo.post("/api/settings/follow-up", ["followUp": v])
            followUp = f.followUp
        } catch { self.error = error.localizedDescription }
    }
}
