import SwiftUI

struct MoreView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        NavigationStack {
            List {
                Section {
                    NavigationLink { DashView() } label: { Label("Dash", systemImage: "checklist") }
                    NavigationLink { ChatView() } label: { Label("Chat with Lumo", systemImage: "bubble.left.and.text.bubble.right") }
                }
                Section("Settings") {
                    NavigationLink { MembersView() } label: { Label("Agents", systemImage: "person.2") }
                    NavigationLink { SkillsView() } label: { Label("Skills", systemImage: "book.closed") }
                    NavigationLink { UsageView() } label: { Label("AI usage", systemImage: "gauge.with.dots.needle.67percent") }
                    NavigationLink { FuelView() } label: { Label("Fuel", systemImage: "flame") }
                }
                Section("Connection") {
                    LabeledContent("Laptop", value: model.server)
                    Button("Disconnect", role: .destructive) { model.token = "" }
                }
            }
            .navigationTitle("More")
        }
    }
}

struct DashView: View {
    @Environment(AppModel.self) private var model
    @State private var archive = false
    @State private var adding = false
    @State private var reload = 0

    var body: some View {
        Loader(key: "\(archive)-\(reload)") {
            let list: [DashTask] = try await model.lumo.get("/api/tasks", ["archive": archive ? "1" : "0"])
            return list
        } content: { tasks, refresh in
            List {
                ForEach(["today", "quick", "anytime"], id: \.self) { kind in
                    let group = tasks.filter { $0.kind == kind }
                    if !group.isEmpty {
                        Section(kind.capitalized) {
                            ForEach(group) { task in
                                TaskRow(task: task)
                                    .swipeActions {
                                        Button(archive ? "Restore" : "Done") {
                                            Task {
                                                try? await model.lumo.run("/api/tasks/\(task.id)/\(archive ? "restore" : "archive")")
                                                await refresh()
                                            }
                                        }
                                        .tint(archive ? .blue : .green)
                                    }
                            }
                        }
                    }
                }
                let other = tasks.filter { !["today", "quick", "anytime"].contains($0.kind) }
                if !other.isEmpty {
                    Section("Other") { ForEach(other) { TaskRow(task: $0) } }
                }
            }
        }
        .navigationTitle(archive ? "Archive" : "Dash")
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button(archive ? "Tasks" : "Archive", systemImage: archive ? "tray" : "archivebox") { archive.toggle() }
                Button("Add", systemImage: "plus") { adding = true }
            }
        }
        .sheet(isPresented: $adding) { AddTaskView { reload += 1 } }
    }
}

struct TaskRow: View {
    let task: DashTask

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(task.title).font(.callout)
            HStack(spacing: 6) {
                StatusChip(text: task.group)
                ForEach(task.tags.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }, id: \.self) {
                    Text($0).font(.caption2).foregroundStyle(.secondary)
                }
                Spacer()
                Text("#\(task.id)").font(.caption2.monospaced()).foregroundStyle(.tertiary)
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

    var body: some View {
        NavigationStack {
            Form {
                TextField("What needs doing", text: $title, axis: .vertical)
                Picker("Group", selection: $group) { Text("Office").tag("office"); Text("Personal").tag("personal") }
                    .pickerStyle(.segmented)
                Picker("Type", selection: $kind) { Text("Quick").tag("quick"); Text("Today").tag("today"); Text("Anytime").tag("anytime") }
                    .pickerStyle(.segmented)
                if let error { ErrorPill(text: error) }
            }
            .navigationTitle("New task")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Add") { Task { await add() } }
                        .buttonStyle(.glassProminent)
                        .disabled(title.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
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
        ConversationView(
            placeholder: "Ask Lumo anything",
            load: {
                let notes: [Note] = try await lumo.get("/api/chat")
                return notes.enumerated().map { ChatLine(id: "\(generation)-\($0.offset)", author: $0.element.author, body: $0.element.body, at: $0.element.at ?? 0) }
            },
            send: { text in let _: [Note] = try await lumo.post("/api/chat", ["body": text]) }
        )
        .id(generation)
        .navigationTitle("Chat")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            Button("New chat", systemImage: "square.and.pencil") {
                Task {
                    try? await lumo.run("/api/chat/new")
                    generation += 1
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
                    Avatar(name: m.handle)
                    VStack(alignment: .leading, spacing: 3) {
                        HStack { Text(m.display).font(.callout.weight(.semibold)); Text("@\(m.handle)").font(.caption).foregroundStyle(.secondary) }
                        if !m.persona.isEmpty { Text(m.persona).font(.caption).foregroundStyle(.secondary).lineLimit(3) }
                        if !m.model.isEmpty { Text(m.model).font(.caption2.monospaced()).foregroundStyle(.tertiary) }
                    }
                }
            }
        }
        .navigationTitle("Agents")
    }
}

struct SkillsView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Loader(key: "skills") {
            let list: [Skill] = try await model.lumo.get("/api/skills")
            return list
        } content: { skills, _ in
            List {
                ForEach([false, true], id: \.self) { workflow in
                    Section(workflow ? "Workflows" : "Skills") {
                        ForEach(skills.filter { $0.workflow == workflow }) { s in
                            VStack(alignment: .leading, spacing: 2) {
                                Text(s.name).font(.callout.monospaced().weight(.semibold))
                                Text(s.description).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                            }
                        }
                    }
                }
            }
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
                VStack(alignment: .leading, spacing: 8) {
                    HStack { Text(u.provider).font(.headline); Spacer(); Text(u.plan).font(.caption).foregroundStyle(.secondary) }
                    if !u.error.isEmpty { Text(u.error).font(.caption).foregroundStyle(.red) }
                    ForEach(u.windows, id: \.name) { w in
                        VStack(alignment: .leading, spacing: 2) {
                            HStack {
                                Text(w.name).font(.caption)
                                Spacer()
                                Text("\(Int(w.used))% · resets \(timeLabel(w.reset))").font(.caption2).foregroundStyle(.secondary)
                            }
                            ProgressView(value: min(w.used, 100), total: 100)
                                .tint(w.used > 80 ? .red : w.used > 50 ? Theme.accent : .green)
                        }
                    }
                }
                .padding(.vertical, 4)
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
        } content: { f, _ in
            List {
                Section {
                    Picker("Range", selection: $hours) { Text("24h").tag(24); Text("7d").tag(168); Text("30d").tag(720) }
                        .pickerStyle(.segmented)
                }
                Section {
                    LabeledContent("Tokens", value: compact(f.tokens))
                    LabeledContent("Output", value: compact(f.output))
                    LabeledContent("Calls", value: "\(f.calls)")
                    LabeledContent("Sessions", value: "\(f.sessions)")
                    LabeledContent("Prompts", value: "\(f.prompts)")
                    if f.cost > 0 { LabeledContent("Cost", value: String(format: "$%.2f", f.cost)) }
                }
                Section("Per hour") { Sparkbars(values: f.perHour).frame(height: 60) }
                Section("Models") {
                    ForEach(f.models) { m in
                        LabeledContent(m.model, value: "\(compact(m.tokens)) · \(m.calls) calls").font(.callout)
                    }
                }
            }
        }
        .navigationTitle("Fuel")
    }
}

func compact(_ n: Int) -> String {
    switch n {
    case 1_000_000_000...: String(format: "%.1fB", Double(n) / 1e9)
    case 1_000_000...: String(format: "%.1fM", Double(n) / 1e6)
    case 1_000...: String(format: "%.1fK", Double(n) / 1e3)
    default: "\(n)"
    }
}

struct Sparkbars: View {
    let values: [Int]

    var body: some View {
        let top = Double(values.max() ?? 1).nonZero
        GeometryReader { geo in
            HStack(alignment: .bottom, spacing: 1) {
                ForEach(Array(values.enumerated()), id: \.offset) { _, v in
                    RoundedRectangle(cornerRadius: 1.5)
                        .fill(Theme.accent.gradient)
                        .frame(height: max(1, geo.size.height * Double(v) / top))
                }
            }
        }
    }
}

extension Double {
    var nonZero: Double { self == 0 ? 1 : self }
}
