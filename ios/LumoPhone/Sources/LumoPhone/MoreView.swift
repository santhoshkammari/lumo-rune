import Charts
import SwiftUI

struct MoreView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 14) {
                        LumoMark(size: 56)
                        VStack(alignment: .leading, spacing: 3) {
                            Text("Lumo").font(.title3.weight(.bold))
                            HStack(spacing: 6) {
                                Circle().fill(model.reachable ? Theme.open : Color.secondary).frame(width: 8, height: 8)
                                Text(model.reachable ? "Connected to \(model.active?.name ?? "laptop")" : "Not reachable")
                            }
                            .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 4)
                }
                Section("Workspace") {
                    NavigationLink { MembersView() } label: { TileLabel(title: "Agents", symbol: "person.2.fill") }
                    NavigationLink { SkillsView() } label: { TileLabel(title: "Skills", symbol: "book.closed.fill") }
                    NavigationLink { UsageView() } label: { TileLabel(title: "AI usage", symbol: "gauge.with.needle.fill") }
                    NavigationLink { FuelView() } label: { TileLabel(title: "Fuel", symbol: "flame.fill") }
                }
                Section("Connections") {
                    NavigationLink { ConnectionsView() } label: {
                        TileLabel(title: "Connections", symbol: "laptopcomputer", value: model.active?.name ?? "")
                    }
                }
            }
            .canvas()
            .navigationTitle("More")
        }
    }
}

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
        .canvas()
        .navigationTitle("Connections")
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

struct ChatView: View {
    @Environment(AppModel.self) private var model
    @State private var generation = 0

    var body: some View {
        let lumo = model.lumo
        let generation = generation
        ConversationView(
            placeholder: "Ask Lumo anything",
            style: .bubbles,
            load: {
                let notes: [Note] = try await lumo.get("/api/chat")
                return notes.enumerated().map { ChatLine(id: "\(generation)-\($0.offset)", author: $0.element.author, body: $0.element.body, at: $0.element.at ?? 0) }
            },
            send: { text in let _: [Note] = try await lumo.post("/api/chat", ["body": text]) }
        )
        .id(generation)
        .canvas()
        .navigationTitle("Lumo")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            Button("New chat", systemImage: "square.and.pencil") {
                Task {
                    try? await lumo.run("/api/chat/new")
                    self.generation += 1
                }
            }
        }
    }
}

/// Board agents: each one runs as its own OpenCode agent, model and reasoning effort.
struct MembersView: View {
    @Environment(AppModel.self) private var model
    @State private var editing: Member?
    @State private var adding = false

    var body: some View {
        List {
            Section {
                ForEach(model.agents) { m in
                    Button { editing = m } label: { AgentRow(member: m) }
                        .buttonStyle(.plain)
                }
            } footer: {
                Text("Tag @handle in any channel or DM it. Each agent keeps its own session per channel.")
            }
        }
        .canvas()
        .navigationTitle("Agents")
        .toolbar {
            Button("New agent", systemImage: "plus") { adding = true }
        }
        .refreshable { await model.refresh() }
        .sheet(item: $editing) { AgentEditor(member: $0) }
        .sheet(isPresented: $adding) { AgentEditor(member: nil) }
    }
}

struct AgentRow: View {
    let member: Member

    var body: some View {
        HStack(spacing: 12) {
            Avatar(name: member.handle, size: 40)
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(member.display).font(.body.weight(.semibold))
                    Text("@\(member.handle)").font(.caption).foregroundStyle(.secondary)
                }
                Text(member.runsAs).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
        }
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
            .canvas()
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
        .canvas()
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
            let shown = skills.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) || $0.description.localizedCaseInsensitiveContains(query) }
            List {
                ForEach([false, true], id: \.self) { workflow in
                    let list = shown.filter { $0.workflow == workflow }
                    if !list.isEmpty {
                        Section(workflow ? "Workflows" : "Skills") {
                            ForEach(list) { s in
                                HStack(alignment: .top, spacing: 12) {
                                    IconTile(symbol: workflow ? "arrow.triangle.branch" : "book.closed.fill")
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(s.name).font(.callout.weight(.semibold))
                                        Text(s.description).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            .searchable(text: $query)
        }
        .canvas()
        .navigationTitle("Skills")
    }
}

struct UsageView: View {
    @Environment(\.accent) private var accent
    @Environment(AppModel.self) private var model

    var body: some View {
        Loader(key: "usage") {
            let list: [Usage] = try await model.lumo.get("/api/usage")
            return list
        } content: { usage, _ in
            List(usage) { u in
                Section {
                    if !u.error.isEmpty { Text(u.error).font(.caption).foregroundStyle(.red) }
                    ScrollView(.horizontal) {
                        HStack(spacing: 18) {
                            ForEach(u.windows, id: \.name) { w in
                                VStack(spacing: 6) {
                                    Gauge(value: min(w.used, 100), in: 0...100) {
                                        EmptyView()
                                    } currentValueLabel: {
                                        Text("\(Int(w.used))").font(.system(.body, design: .rounded).weight(.bold))
                                    }
                                    .gaugeStyle(.accessoryCircularCapacity)
                                    .tint(w.used > 80 ? Theme.closed : accent)
                                    Text(w.name).font(.caption.weight(.semibold))
                                    Text(ago(w.reset).isEmpty ? "" : "resets \(timeLabel(w.reset))").font(.caption2).foregroundStyle(.secondary)
                                }
                                .frame(minWidth: 84)
                            }
                        }
                        .padding(.vertical, 4)
                    }
                    .scrollIndicators(.hidden)
                } header: {
                    HStack { Text(u.provider); Spacer(); Text(u.plan) }
                }
            }
        }
        .canvas()
        .navigationTitle("AI usage")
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
        .canvas()
        .navigationTitle("Fuel")
    }
}

struct FuelBody: View {
    @Environment(\.accent) private var accent
    let f: Fuel
    @Binding var hours: Int

    var body: some View {
        List {
            Section {
                Picker("Range", selection: $hours) { Text("24 hours").tag(24); Text("7 days").tag(168); Text("30 days").tag(720) }
                    .pickerStyle(.segmented)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
            }
            Section {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Tokens").font(.caption).foregroundStyle(.secondary)
                    Text(compact(f.tokens)).font(.system(.largeTitle, design: .rounded).weight(.bold))
                    chart.frame(height: 140)
                }
                .padding(.vertical, 6)
            }
            Section {
                LabeledContent("Output tokens", value: compact(f.output))
                LabeledContent("Calls", value: "\(f.calls)")
                LabeledContent("Sessions", value: "\(f.sessions)")
                LabeledContent("Prompts", value: "\(f.prompts)")
                if f.cost > 0 { LabeledContent("Cost", value: f.cost.formatted(.currency(code: "USD"))) }
            }
            if !f.models.isEmpty {
                Section("Models") {
                    ForEach(f.models) { m in
                        VStack(alignment: .leading, spacing: 4) {
                            HStack {
                                Text(m.model).font(.callout.weight(.medium)).lineLimit(1)
                                Spacer()
                                Text(compact(m.tokens)).font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                            }
                            ProgressView(value: Double(m.tokens), total: Double(max(f.tokens, 1))).tint(accent)
                            Text("\(m.calls) calls").font(.caption2).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
    }

    private var chart: some View {
        let bars = Array(f.perHour.enumerated())
        return Chart(bars, id: \.offset) { (bar: EnumeratedSequence<[Int]>.Element) in
            BarMark(x: .value("Hour", bar.offset), y: .value("Tokens", bar.element))
                .foregroundStyle(accent.gradient)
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
    n.formatted(.number.notation(.compactName).precision(.fractionLength(0...1)))
}
