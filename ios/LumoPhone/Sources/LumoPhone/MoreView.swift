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
                                Circle().fill(model.reachable ? Theme.open : Color.orange).frame(width: 8, height: 8)
                                Text(model.reachable ? "Connected to \(model.active?.name ?? "laptop")" : "Not reachable")
                            }
                            .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 4)
                }
                Section("Workspace") {
                    NavigationLink { MembersView() } label: { TileLabel(title: "Agents", symbol: "person.2.fill", color: .blue) }
                    NavigationLink { SkillsView() } label: { TileLabel(title: "Skills", symbol: "book.closed.fill", color: .purple) }
                    NavigationLink { UsageView() } label: { TileLabel(title: "AI usage", symbol: "gauge.with.needle.fill", color: .green) }
                    NavigationLink { FuelView() } label: { TileLabel(title: "Fuel", symbol: "flame.fill", color: .orange) }
                }
                Section("Connections") {
                    NavigationLink { ConnectionsView() } label: {
                        TileLabel(title: "Connections", symbol: "laptopcomputer", color: .gray, value: model.active?.name ?? "")
                    }
                }
            }
            .navigationTitle("More")
        }
    }
}

/// Saved laptops: tap to switch, swipe to edit or delete.
struct ConnectionsView: View {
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
                            IconTile(symbol: "laptopcomputer", color: connection.id == model.active?.id ? Theme.accent : .gray)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(connection.name).foregroundStyle(.primary)
                                Text(connection.host).font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            if connection.id == model.active?.id {
                                Image(systemName: "checkmark").font(.body.weight(.semibold)).foregroundStyle(Theme.accent)
                            }
                        }
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .swipeActions {
                        Button("Delete", systemImage: "trash", role: .destructive) { remove(connection) }
                        Button("Edit", systemImage: "pencil") { editing = connection }.tint(.blue)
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

/// Dash, Reminders-style: tap the circle to finish a task.
struct DashView: View {
    @Environment(AppModel.self) private var model
    @State private var archive = false
    @State private var adding = false
    @State private var reload = 0
    @State private var group = "all"
    @State private var finishing: Set<Int> = []

    private let kinds: [(String, String, Color)] = [("today", "Today", .blue), ("quick", "Quick", .orange), ("anytime", "Anytime", .gray)]

    var body: some View {
        Loader(key: "\(archive)-\(reload)") {
            let list: [DashTask] = try await model.lumo.get("/api/tasks", ["archive": archive ? "1" : "0"])
            return list
        } content: { all, refresh in
            let tasks = all.filter { group == "all" || $0.group == group }
            List {
                Section {
                    Picker("Group", selection: $group) {
                        Text("All").tag("all"); Text("Office").tag("office"); Text("Personal").tag("personal")
                    }
                    .pickerStyle(.segmented)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
                }
                ForEach(kinds, id: \.0) { kind, title, color in
                    let list = tasks.filter { $0.kind == kind }
                    if !list.isEmpty {
                        Section {
                            ForEach(list) { task in row(task, color: color, refresh: refresh) }
                        } header: {
                            Text(title).font(.title3.weight(.bold)).foregroundStyle(color).textCase(nil)
                        }
                    }
                }
                let other = tasks.filter { task in !kinds.contains { $0.0 == task.kind } }
                if !other.isEmpty {
                    Section("Other") { ForEach(other) { row($0, color: .gray, refresh: refresh) } }
                }
                if tasks.isEmpty {
                    ContentUnavailableView(archive ? "Archive is empty" : "All done", systemImage: archive ? "archivebox" : "checkmark.circle")
                        .listRowBackground(Color.clear)
                }
            }
        }
        .navigationTitle(archive ? "Archive" : "Dash")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button(archive ? "Tasks" : "Archive", systemImage: archive ? "checklist" : "archivebox") { archive.toggle() }
            }
            if !archive {
                ToolbarItem(placement: .bottomBar) {
                    Button { adding = true } label: {
                        Label("New Task", systemImage: "plus.circle.fill").labelStyle(.titleAndIcon).font(.body.weight(.semibold))
                    }
                }
                ToolbarSpacer(.flexible, placement: .bottomBar)
            }
        }
        .sheet(isPresented: $adding) { AddTaskView { reload += 1 } }
    }

    private func row(_ task: DashTask, color: Color, refresh: @escaping @MainActor () async -> Void) -> some View {
        let done = finishing.contains(task.id) != archive
        return HStack(alignment: .top, spacing: 12) {
            Button {
                Task {
                    withAnimation(.snappy) { _ = finishing.insert(task.id) }
                    try? await model.lumo.run("/api/tasks/\(task.id)/\(archive ? "restore" : "archive")")
                    try? await Task.sleep(for: .milliseconds(350))
                    await refresh()
                    finishing.remove(task.id)
                }
            } label: {
                Image(systemName: done ? "largecircle.fill.circle" : "circle")
                    .font(.title2)
                    .foregroundStyle(done ? color : Color.secondary.opacity(0.6))
                    .contentTransition(.symbolEffect(.replace))
            }
            .buttonStyle(.plain)
            .sensoryFeedback(.success, trigger: finishing.contains(task.id))
            TaskRow(task: task)
        }
    }
}

struct TaskRow: View {
    let task: DashTask

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(task.title).font(.body)
            if !task.body.isEmpty {
                Text(task.body).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            }
            HStack(spacing: 6) {
                Chip(text: task.group, color: task.group == "office" ? .blue : .pink)
                ForEach(task.tags.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }, id: \.self) {
                    Chip(text: "#\($0)")
                }
                Spacer()
                Text("\(task.id)").font(.caption2.monospaced()).foregroundStyle(.tertiary)
            }
        }
    }
}

struct AddTaskView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let added: () -> Void
    @State private var title = ""
    @State private var group = "office"
    @State private var kind = "anytime"
    @State private var error: String?
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            Form {
                TextField("Title", text: $title, axis: .vertical).focused($focused)
                Section {
                    Picker("Group", selection: $group) { Text("Office").tag("office"); Text("Personal").tag("personal") }
                    Picker("When", selection: $kind) { Text("Quick").tag("quick"); Text("Today").tag("today"); Text("Anytime").tag("anytime") }
                }
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
            }
            .navigationTitle("New Task")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add", systemImage: "checkmark") { Task { await add() } }
                        .disabled(title.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            .onAppear { focused = true }
        }
        .presentationDetents([.medium])
    }

    private func add() async {
        do {
            let _: Output = try await model.lumo.post("/api/tasks", ["title": title, "group": group, "kind": kind])
            added()
            dismiss()
        } catch {
            self.error = error.localizedDescription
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

struct MembersView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Loader(key: "members") {
            let list: [Member] = try await model.lumo.get("/api/members")
            return list.filter { $0.kind == "agent" }
        } content: { members, _ in
            List(members) { m in
                HStack(alignment: .top, spacing: 12) {
                    Avatar(name: m.handle, size: 44)
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(alignment: .firstTextBaseline) {
                            Text(m.display).font(.body.weight(.semibold))
                            Text("@\(m.handle)").font(.caption).foregroundStyle(.secondary)
                        }
                        if !m.persona.isEmpty { Text(m.persona).font(.caption).foregroundStyle(.secondary).lineLimit(3) }
                        HStack(spacing: 6) {
                            if !m.model.isEmpty { Chip(text: m.model, color: Theme.accent) }
                            if !m.directory.isEmpty { Chip(text: (m.directory as NSString).lastPathComponent) }
                        }
                    }
                }
                .padding(.vertical, 4)
            }
        }
        .navigationTitle("Agents")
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
                                    IconTile(symbol: workflow ? "arrow.triangle.branch" : "book.closed.fill", color: workflow ? .teal : .purple)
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
        .navigationTitle("Skills")
    }
}

struct UsageView: View {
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
                                    .tint(w.used > 80 ? .red : w.used > 50 ? Theme.accent : .green)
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
        .navigationTitle("Fuel")
    }
}

struct FuelBody: View {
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
                            ProgressView(value: Double(m.tokens), total: Double(max(f.tokens, 1))).tint(Theme.accent)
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
                .foregroundStyle(Theme.accent.gradient)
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
