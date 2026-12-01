import SwiftUI

/// Dash: capture a task or an idea from the bar at your thumb, filter with chips, swipe to finish.
struct DashView: View {
    @Environment(\.accent) private var accent
    @Environment(AppModel.self) private var model
    @State private var tasks: [DashTask] = []
    @State private var loaded = false
    @State private var error: String?
    @State private var archive = false
    @State private var when: String?
    @State private var group: String?
    @State private var tag: String?
    @State private var query = ""
    @State private var finishing: Set<Int> = []

    static let kinds = [("today", "Today", "sun.max"), ("quick", "Quick", "bolt"), ("anytime", "Anytime", "tray")]

    private var tags: [String] {
        let all = tasks.flatMap { $0.tagList }
        return Array(Set(all)).sorted { a, b in (a == "idea" ? 0 : 1, a) < (b == "idea" ? 0 : 1, b) }
    }

    private var shown: [DashTask] {
        tasks.filter { t in
            (when == nil || t.kind == when) && (group == nil || t.group == group) && (tag == nil || t.tagList.contains(tag!))
                && (query.isEmpty || "\(t.title) \(t.body) \(t.tags)".localizedCaseInsensitiveContains(query))
        }
    }

    var body: some View {
        List {
            Section {
                ScrollView(.horizontal) {
                    HStack(spacing: 8) {
                        ForEach(Self.kinds, id: \.0) { kind, title, symbol in
                            FilterPill(title: title, symbol: symbol, count: tasks.count { $0.kind == kind }, on: when == kind) { when = when == kind ? nil : kind }
                        }
                        Divider().frame(height: 20)
                        FilterPill(title: "Office", symbol: "briefcase", count: nil, on: group == "office") { group = group == "office" ? nil : "office" }
                        FilterPill(title: "Personal", symbol: "person", count: nil, on: group == "personal") { group = group == "personal" ? nil : "personal" }
                        ForEach(tags, id: \.self) { t in
                            FilterPill(title: t == "idea" ? "Ideas" : "#\(t)", symbol: t == "idea" ? "lightbulb" : nil, count: nil, on: tag == t) { tag = tag == t ? nil : t }
                        }
                    }
                    .padding(.horizontal, 16).padding(.vertical, 2)
                }
                .scrollIndicators(.hidden)
                .listRowInsets(EdgeInsets())
                .listRowBackground(Color.clear)
            }
            if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
            ForEach(Self.kinds, id: \.0) { kind, title, _ in
                let list = shown.filter { $0.kind == kind }
                if !list.isEmpty {
                    Section {
                        ForEach(list) { row($0) }
                    } header: {
                        HStack {
                            Text(title).font(.headline).foregroundStyle(.primary)
                            Text("\(list.count)").font(.subheadline).foregroundStyle(.secondary)
                        }
                        .textCase(nil)
                    }
                }
            }
            if loaded && shown.isEmpty {
                ContentUnavailableView(archive ? "Archive is empty" : tasks.isEmpty ? "All clear" : "Nothing matches",
                                       systemImage: archive ? "archivebox" : "checkmark.circle",
                                       description: Text(archive ? "" : "Type below to capture a task or an idea."))
                    .listRowBackground(Color.clear)
            }
        }
        .animation(.snappy, value: shown.map(\.id))
        .scrollDismissesKeyboard(.immediately)
        .simultaneousGesture(TapGesture().onEnded { UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil) })
        .navigationTitle(archive ? "Archive" : "Dash")
        .navigationSubtitle(archive ? "" : "\(tasks.count) open")
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .automatic), prompt: "Search tasks")
        .toolbar {
            if !archive {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu("New", systemImage: "plus") {
                        Button("New task", systemImage: "checklist") { model.captureIdea = false; model.capturing = true }
                        Button("New idea", systemImage: "lightbulb") { model.captureIdea = true; model.capturing = true }
                    }
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button(archive ? "Open tasks" : "Archive", systemImage: archive ? "checklist" : "archivebox") {
                    archive.toggle()
                    Task { await load() }
                }
            }
        }
        .safeAreaInset(edge: .bottom) {
            if model.capturing && !archive { QuickCapture { title, group, kind, idea in await add(title, group, kind, idea) } }
        }
        .toolbar(model.capturing ? .hidden : .visible, for: .tabBar)
        .animation(.snappy, value: model.capturing)
        .refreshable { await load() }
        .task { await load() }
    }

    private func row(_ task: DashTask) -> some View {
        let done = finishing.contains(task.id)
        return HStack(alignment: .top, spacing: 12) {
            Button { Task { await finish(task) } } label: {
                Image(systemName: done != archive ? "checkmark.circle.fill" : "circle")
                    .font(.title3)
                    .foregroundStyle(done != archive ? accent : Color.secondary.opacity(0.5))
                    .contentTransition(.symbolEffect(.replace))
            }
            .buttonStyle(.plain)
            .sensoryFeedback(.success, trigger: done)
            TaskRow(task: task)
        }
        .opacity(done ? 0.4 : 1)
        .swipeActions(edge: .leading, allowsFullSwipe: true) {
            Button(archive ? "Restore" : "Done", systemImage: archive ? "arrow.uturn.backward" : "checkmark") { Task { await finish(task) } }
                .tint(accent)
        }
        .contextMenu {
            Button(archive ? "Restore" : "Done", systemImage: archive ? "arrow.uturn.backward" : "checkmark") { Task { await finish(task) } }
            Button("Copy", systemImage: "doc.on.doc") { UIPasteboard.general.string = task.title }
        }
    }

    private func load() async {
        guard model.connected else { return }
        do {
            tasks = try await model.lumo.get("/api/tasks", ["archive": archive ? "1" : "0"])
            loaded = true
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func finish(_ task: DashTask) async {
        withAnimation(.snappy) { _ = finishing.insert(task.id) }
        do {
            try await model.lumo.run("/api/tasks/\(task.id)/\(archive ? "restore" : "archive")")
            try? await Task.sleep(for: .milliseconds(300))
            withAnimation(.snappy) { tasks.removeAll { $0.id == task.id } }
        } catch {
            self.error = error.localizedDescription
        }
        finishing.remove(task.id)
    }

    private func add(_ title: String, _ group: String, _ kind: String, _ idea: Bool) async {
        do {
            let _: Output = try await model.lumo.post("/api/tasks", ["title": title, "group": group, "kind": kind, "tags": idea ? "idea" : ""])
            await load()
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// A filter capsule: lavender when on, quiet grey when off.
struct FilterPill: View {
    @Environment(\.accent) private var accent
    let title: String
    let symbol: String?
    let count: Int?
    let on: Bool
    let tap: () -> Void

    var body: some View {
        Button(action: tap) {
            HStack(spacing: 5) {
                if let symbol { Image(systemName: symbol).font(.caption.weight(.semibold)) }
                Text(title).font(.subheadline.weight(.medium))
                if let count, count > 0 { Text("\(count)").font(.caption.weight(.semibold)).opacity(0.7) }
            }
            .foregroundStyle(on ? Color.primary : Color.secondary)
            .padding(.horizontal, 13).padding(.vertical, 7)
            .background(Color(uiColor: on ? .systemGray3 : .tertiarySystemFill), in: .capsule)
            .overlay(Capsule().strokeBorder(Color.primary.opacity(on ? 0.25 : 0.06)))
        }
        .buttonStyle(.plain)
        .sensoryFeedback(.selection, trigger: on)
    }
}

/// The capture bar at the bottom: type, pick office/personal and when, mark as an idea, return to add.
/// The keyboard stays up so ideas can go in one after another.
/// Sits in the tab bar's accessory slot, so it shares one line with the collapsed tab button.
struct DashAccessory: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        HStack(spacing: 4) {
            Button { open(idea: false) } label: {
                HStack(spacing: 10) {
                    Image(systemName: "plus").fontWeight(.semibold)
                    Text("New task").foregroundStyle(.secondary)
                    Spacer()
                }
                .padding(.leading, 16)
                .frame(maxHeight: .infinity)
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            Button { open(idea: true) } label: {
                Image(systemName: "lightbulb").fontWeight(.semibold).frame(width: 44, height: 36).contentShape(.rect)
            }
            .buttonStyle(.plain)
            .padding(.trailing, 6)
        }
    }

    private func open(idea: Bool) {
        model.captureIdea = idea
        model.capturing = true
    }
}

struct QuickCapture: View {
    @Environment(\.accent) private var accent
    @Environment(AppModel.self) private var model
    let add: @MainActor (String, String, String, Bool) async -> Void
    @AppStorage("dashGroup") private var group = "personal"
    @AppStorage("dashKind") private var kind = "anytime"
    @State private var title = ""
    @State private var idea = false
    @FocusState private var focused: Bool

    var body: some View {
        let text = title.trimmingCharacters(in: .whitespacesAndNewlines)
        VStack(spacing: 8) {
            if focused {
                HStack(spacing: 8) {
                    Menu {
                        Picker("Group", selection: $group) {
                            Label("Personal", systemImage: "person").tag("personal")
                            Label("Office", systemImage: "briefcase").tag("office")
                        }
                    } label: { option(group.capitalized, group == "office" ? "briefcase" : "person", true) }
                    Menu {
                        Picker("When", selection: $kind) {
                            ForEach(DashView.kinds, id: \.0) { Label($0.1, systemImage: $0.2).tag($0.0) }
                        }
                    } label: { option(kind.capitalized, DashView.kinds.first { $0.0 == kind }?.2 ?? "tray", true) }
                    Button { idea.toggle() } label: { option("Idea", idea ? "lightbulb.fill" : "lightbulb", idea) }
                        .buttonStyle(.plain)
                    Spacer()
                    Button { focused = false } label: { option("Close", "keyboard.chevron.compact.down", false) }
                        .buttonStyle(.plain)
                }
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
            HStack(alignment: .bottom, spacing: 10) {
                TextField(idea ? "Capture an idea" : "New task", text: $title, axis: .vertical)
                    .lineLimit(1...4)
                    .focused($focused)
                    .submitLabel(.done)
                    .onSubmit { submit(text) }
                    .padding(.horizontal, 16).padding(.vertical, 12)
                    .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 23))
                Button { submit(text) } label: {
                    Image(systemName: "arrow.up").font(.body.weight(.bold)).frame(width: 30, height: 30)
                }
                .buttonStyle(.glass)
                .foregroundStyle(.primary)
                .buttonBorderShape(.circle)
                .disabled(text.isEmpty)
                .opacity(text.isEmpty ? 0.45 : 1)
            }
        }
        .animation(.snappy(duration: 0.2), value: focused)
        .padding(.horizontal).padding(.bottom, 8)
        .onAppear {
            idea = model.captureIdea
            focused = true
        }
        .onChange(of: focused) { if !focused { model.capturing = false } }
    }

    private func option(_ title: String, _ symbol: String, _ on: Bool) -> some View {
        Label(title, systemImage: symbol)
            .font(.footnote.weight(.semibold))
            .foregroundStyle(on ? accent : .secondary)
            .padding(.horizontal, 11).padding(.vertical, 6)
            .glassEffect(.regular, in: .capsule)
    }

    private func submit(_ text: String) {
        guard !text.isEmpty else {
            focused = false
            return
        }
        title = ""
        let (g, k, i) = (group, kind, idea)
        Task { await add(text, g, k, i) }
        focused = true
    }
}

struct TaskRow: View {
    @Environment(\.accent) private var accent
    let task: DashTask

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(task.title).font(.body)
            if !task.body.isEmpty {
                Text(task.body).font(.caption).foregroundStyle(.secondary).lineLimit(2)
            }
            HStack(spacing: 6) {
                Image(systemName: task.group == "office" ? "briefcase" : "person")
                Text(task.group.capitalized)
                ForEach(task.tagList, id: \.self) { t in
                    if t == "idea" { Label("Idea", systemImage: "lightbulb").foregroundStyle(accent) } else { Text("#\(t)") }
                }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        }
    }
}
