import SwiftUI

/// Dash, Slack-style: one simple list like the desktop, drop-down filters and search at the bottom, swipe right for done,
/// swipe left to move or edit, tap for the full task. Done tasks go to the archive and can come back.
struct DashView: View {
    @Environment(AppModel.self) private var model
    @State private var tasks: [DashTask] = []
    @State private var loaded = false
    @State private var error: String?
    @State private var archive = false
    @State private var group = "all"
    @State private var kind = "all"
    @State private var tag = "all"
    @State private var query = ""
    @State private var open: DashTask?
    @State private var undo: DashTask?
    @State private var capturing = false
    @FocusState private var searching: Bool

    static let kinds = [("today", "Today", "sun.max"), ("quick", "Quick", "bolt"), ("anytime", "Anytime", "tray")]

    static let groups = [("office", "Office", "briefcase"), ("personal", "Personal", "person")]

    private var tags: [String] { Set(tasks.flatMap(\.tagList)).sorted() }

    private var shown: [DashTask] {
        tasks.filter {
            (group == "all" || $0.group == group) && (kind == "all" || $0.kind == kind)
                && (tag == "all" || $0.tagList.contains(tag))
                && Slackish.matches(query, $0.title, $0.body, $0.tags)
        }
    }

    var body: some View {
        let list = shown
        List {
            if let error { ErrorPill(text: error).listRowBackground(Slack.background).listRowSeparator(.hidden) }
            if kind == "all" && !archive {
                ForEach(Self.kinds, id: \.0) { kind, title, symbol in
                    let part = list.filter { $0.kind == kind }
                    if !part.isEmpty {
                        Section { ForEach(part) { row($0) } } header: { header(title, symbol, part.count) }
                    }
                }
            } else {
                Section { ForEach(list) { row($0) } }
            }
            if loaded && list.isEmpty {
                ContentUnavailableView(archive ? "Nothing done yet" : tasks.isEmpty ? "All clear" : "Nothing matches",
                                       systemImage: archive ? "archivebox" : "checkmark.circle",
                                       description: Text(archive ? "Tasks you finish land here." : "Tap + to add a task or an idea."))
                    .listRowBackground(Slack.background).listRowSeparator(.hidden)
            } else if !loaded {
                ProgressView().frame(maxWidth: .infinity).padding(30).listRowBackground(Slack.background).listRowSeparator(.hidden)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .slackCanvas()
        .animation(.snappy, value: list.map(\.id))
        .navigationTitle(archive ? "Done" : "Dash")
        .navigationSubtitle(loaded ? Slackish.plural(tasks.count, archive ? "done task" : "open task") : "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button(archive ? "Open tasks" : "Done tasks", systemImage: archive ? "checklist" : "archivebox") {
                    archive.toggle()
                    group = "all"; kind = "all"; tag = "all"
                    loaded = false
                    Task { await load() }
                }
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            VStack(spacing: 4) {
                if capturing { QuickCapture(close: { capturing = false }) { await add($0, $1, $2, $3) } } else { topBar }
            }
            .frame(maxWidth: .infinity)
            .background(Slack.background)
        }
        .overlay(alignment: .bottom) {
            if let undo { undoToast(undo).padding(.bottom, 12) }
        }
        // Like a chat: the tab bar stays until you start typing, then the box takes its place.
        .toolbar(searching || capturing ? .hidden : .visible, for: .tabBar)
        .animation(.snappy, value: searching)
        .scrollDismissesKeyboard(.interactively)
        .animation(.snappy, value: capturing)
        .sheet(item: $open) { t in
            TaskDetail(task: t, archived: archive, saved: { await load() }, finish: { await finish(t) })
        }
        .refreshable { await load() }
        .task { await load() }
    }

    /// Search and filters at the top: the search field on top, segmented controls underneath.
    private var topBar: some View {
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass").foregroundStyle(Slack.muted)
                    TextField(archive ? "Search done tasks" : "Search tasks", text: $query)
                        .submitLabel(.search).foregroundStyle(Slack.strong).focused($searching)
                    if !query.isEmpty {
                        Button("Clear", systemImage: "xmark.circle.fill") { query = "" }
                            .labelStyle(.iconOnly).foregroundStyle(Slack.muted)
                    }
                }
                .padding(.horizontal, 14).frame(height: 44)
                .glassEffect(.regular, in: .capsule)
                if !archive {
                    Button("Add task", systemImage: "plus") { capturing = true }
                        .labelStyle(.iconOnly).font(.title3.weight(.semibold)).foregroundStyle(Slack.strong)
                        .frame(width: 44, height: 44)
                        .glassEffect(.regular.interactive(), in: .circle)
                }
            }
            Picker("When", selection: $kind) {
                Text("All").tag("all")
                Text("Today").tag("today")
                Text("Quick").tag("quick")
                Text("Anytime").tag("anytime")
            }
            .pickerStyle(.segmented)
            HStack(spacing: 8) {
                Picker("Group", selection: $group) {
                    Text("All").tag("all")
                    Label("Office", systemImage: "briefcase").tag("office")
                    Label("Personal", systemImage: "person").tag("personal")
                }
                .pickerStyle(.segmented)
                .frame(maxWidth: .infinity)
                if !tags.isEmpty {
                    filterMenu(tag == "all" ? "Tag" : "#\(tag)", "number", tag != "all") {
                        Picker("Tag", selection: $tag) {
                            Text("All tags").tag("all")
                            ForEach(tags, id: \.self) { t in Text("#\(t)").tag(t) }
                        }
                    }
                }
            }
        }
        .padding(.horizontal, 12).padding(.bottom, 8)
        .animation(.snappy, value: [group, kind, tag])
    }

    private func filterMenu<C: View>(_ title: String, _ symbol: String, _ on: Bool, @ViewBuilder _ content: () -> C) -> some View {
        Menu { content() } label: {
            HStack(spacing: 5) {
                Image(systemName: symbol).font(.footnote.weight(.semibold))
                Text(title).font(.subheadline.weight(.semibold))
                Image(systemName: "chevron.down").font(.caption2.weight(.bold))
            }
            .foregroundStyle(on ? Slack.strong : Slack.muted)
            .padding(.horizontal, 12).frame(height: 34)
            .glassEffect(.regular.interactive(), in: .capsule)
        }
    }

    private func header(_ title: String, _ symbol: String, _ count: Int) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).font(.subheadline.weight(.semibold))
            Text(title).font(.headline.weight(.bold))
            Text("\(count)").font(.subheadline).foregroundStyle(Slack.muted)
        }
        .foregroundStyle(Slack.strong)
        .textCase(nil)
    }

    private func row(_ t: DashTask) -> some View {
        Button { open = t } label: { DashRow(task: t, done: archive) }
            .buttonStyle(.plain)
            .listRowBackground(Slack.background)
            .listRowSeparator(.hidden)
            .listRowInsets(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                Button(archive ? "Undo" : "Done", systemImage: archive ? "arrow.uturn.backward" : "checkmark") { Task { await finish(t) } }
                    .tint(archive ? .gray : Color(white: 0.3))
            }
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                if !archive {
                    Button("Edit", systemImage: "pencil") { open = t }.tint(.gray)
                    if t.kind != "today" {
                        Button("Today", systemImage: "sun.max") { Task { await move(t, kind: "today") } }.tint(.orange)
                    } else {
                        Button("Later", systemImage: "tray") { Task { await move(t, kind: "anytime") } }.tint(.indigo)
                    }
                }
            }
            .contextMenu {
                Button(archive ? "Undo done" : "Mark done", systemImage: archive ? "arrow.uturn.backward" : "checkmark") { Task { await finish(t) } }
                Button("Open", systemImage: "doc.text") { open = t }
                Button("Copy", systemImage: "doc.on.doc") { UIPasteboard.general.string = t.title }
            }
    }

    private func undoToast(_ t: DashTask) -> some View {
        HStack(spacing: 12) {
            Image(systemName: "checkmark.circle.fill").foregroundStyle(Slack.strong)
            Text(t.title).lineLimit(1).foregroundStyle(Slack.strong)
            Spacer(minLength: 8)
            Button("Undo") { Task { await restore(t) } }.font(.body.weight(.bold)).foregroundStyle(Slack.link)
        }
        .font(.subheadline)
        .padding(.horizontal, 16).frame(height: 48)
        .glassEffect(.regular, in: .capsule)
        .padding(.horizontal, 16).padding(.bottom, 12)
        .transition(.move(edge: .bottom).combined(with: .opacity))
        .task(id: t.id) {
            try? await Task.sleep(for: .seconds(4))
            withAnimation(.snappy) { if undo?.id == t.id { undo = nil } }
        }
    }

    // MARK: Actions

    private func load() async {
        guard model.connected else { return }
        do {
            let fresh: [DashTask] = try await model.lumo.get("/api/tasks", ["archive": archive ? "1" : "0"])
            if fresh.map(\.id) != tasks.map(\.id) || fresh.map(\.updated) != tasks.map(\.updated) { tasks = fresh }
            loaded = true
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Done in the open list, back to open in the archive. Done offers an Undo for a few seconds.
    private func finish(_ t: DashTask) async {
        withAnimation(.snappy) { tasks.removeAll { $0.id == t.id } }
        do {
            try await model.lumo.run("/api/tasks/\(t.id)/\(archive ? "restore" : "archive")")
            if !archive { withAnimation(.snappy) { undo = t } }
        } catch {
            self.error = error.localizedDescription
            await load()
        }
    }

    private func restore(_ t: DashTask) async {
        withAnimation(.snappy) { undo = nil }
        do {
            try await model.lumo.run("/api/tasks/\(t.id)/restore")
        } catch {
            self.error = error.localizedDescription
        }
        await load()
    }

    private func move(_ t: DashTask, kind: String) async {
        do {
            let _: Output = try await model.lumo.post("/api/tasks/\(t.id)",
                                                      ["title": t.title, "body": t.body, "group": t.group, "kind": kind, "tags": t.tags])
        } catch {
            self.error = error.localizedDescription
        }
        await load()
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

/// One task: a check circle, the bold title, a line of the description, then group, when and tags.
struct DashRow: View {
    let task: DashTask
    let done: Bool

    /// No check circle: swipe right marks it done, swipe left moves or edits it.
    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text(task.title).font(.body.weight(.semibold)).foregroundStyle(done ? Slack.muted : Slack.strong)
                    .strikethrough(done, color: Slack.muted).lineLimit(2)
                HStack(spacing: 8) {
                    Label(task.group.capitalized, systemImage: task.group == "office" ? "briefcase" : "person")
                    Label(task.kind.capitalized, systemImage: DashView.kinds.first { $0.0 == task.kind }?.2 ?? "tray")
                    ForEach(task.tagList.prefix(3), id: \.self) { t in
                        Text(t == "idea" ? "💡 idea" : "#\(t)").foregroundStyle(t == "idea" ? Slack.lavender : Slack.link)
                    }
                }
                .font(.caption).foregroundStyle(Slack.muted).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .contentShape(.rect)
    }
}

/// The full task: edit title, description, group, when and tags; mark it done or bring it back.
struct TaskDetail: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let task: DashTask
    let archived: Bool
    let saved: @MainActor () async -> Void
    let finish: @MainActor () async -> Void
    @State private var title = ""
    @State private var detail = ""
    @State private var group = "personal"
    @State private var kind = "anytime"
    @State private var tags = ""
    @State private var busy = false
    @State private var posting = false
    @State private var error: String?

    private var changed: Bool {
        title != task.title || detail != task.body || group != task.group || kind != task.kind || tags != task.tagList.joined(separator: ", ")
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    TextField("Task", text: $title, axis: .vertical)
                        .font(.title2.weight(.heavy)).foregroundStyle(Slack.strong).lineLimit(1...4)
                    HStack(spacing: 8) {
                        Menu {
                            Picker("Group", selection: $group) {
                                Label("Personal", systemImage: "person").tag("personal")
                                Label("Office", systemImage: "briefcase").tag("office")
                            }
                        } label: { pill(group.capitalized, group == "office" ? "briefcase" : "person") }
                        Menu {
                            Picker("When", selection: $kind) {
                                ForEach(DashView.kinds, id: \.0) { Label($0.1, systemImage: $0.2).tag($0.0) }
                            }
                        } label: { pill(kind.capitalized, DashView.kinds.first { $0.0 == kind }?.2 ?? "tray") }
                        Spacer()
                        Text("#\(task.id)").font(.subheadline).foregroundStyle(Slack.muted)
                    }
                    field("Description") {
                        TextField("Add details, links, notes…", text: $detail, axis: .vertical)
                            .lineLimit(4...20).foregroundStyle(Slack.text)
                    }
                    field("Tags") {
                        TextField("idea, rbi, home", text: $tags).textInputAutocapitalization(.never).autocorrectionDisabled()
                            .foregroundStyle(Slack.text)
                    }
                    Button { Task { await beginStart() } } label: {
                        Label("Start", systemImage: "paperplane.fill")
                            .font(.body.weight(.bold)).foregroundStyle(Slack.strong)
                            .frame(maxWidth: .infinity, minHeight: 44)
                            .background(Slack.raised, in: .rect(cornerRadius: 10))
                    }
                    .buttonStyle(.plain)
                    .disabled(busy || title.trimmingCharacters(in: .whitespaces).isEmpty)
                    if !task.updated.isEmpty {
                        Label("Updated \(task.updated)", systemImage: "clock").font(.footnote).foregroundStyle(Slack.muted)
                    }
                    if let error { ErrorPill(text: error) }
                    Button { Task { await done() } } label: {
                        Label(archived ? "Move back to open" : "Mark as done", systemImage: archived ? "arrow.uturn.backward" : "checkmark")
                            .font(.body.weight(.bold)).foregroundStyle(Slack.onSend)
                            .frame(maxWidth: .infinity, minHeight: 50)
                            .background(Slack.green, in: .rect(cornerRadius: 10))
                    }
                    .buttonStyle(.plain)
                    Button { UIPasteboard.general.string = "#\(task.id) \(title)" } label: {
                        Label("Copy", systemImage: "doc.on.doc")
                            .font(.body.weight(.semibold)).foregroundStyle(Slack.link)
                            .frame(maxWidth: .infinity, minHeight: 44)
                    }
                    .buttonStyle(.plain)
                }
                .padding(20)
            }
            .scrollDismissesKeyboard(.interactively)
            .slackCanvas()
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Close", systemImage: "xmark") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save", systemImage: "checkmark") { Task { await save() } }
                        .disabled(!changed || busy || title.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            .onAppear {
                title = task.title; detail = task.body; group = task.group; kind = task.kind
                tags = task.tagList.joined(separator: ", ")
            }
        }
        .sheet(isPresented: $posting) {
            TaskStartPicker(task: task, title: title, detail: detail)
        }
        .presentationDetents([.large])
    }

    private func pill(_ text: String, _ symbol: String) -> some View {
        Label(text, systemImage: symbol)
            .font(.subheadline.weight(.semibold)).foregroundStyle(Slack.strong)
            .padding(.horizontal, 12).frame(height: 34)
            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Slack.outline))
    }

    private func field<C: View>(_ label: String, @ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).font(.subheadline.weight(.bold)).foregroundStyle(Slack.muted)
            content().slackCard(padding: 12)
        }
    }

    private func saveChanges() async -> Bool {
        guard !busy else { return false }
        busy = true
        defer { busy = false }
        do {
            let clean = tags.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
            let _: Output = try await model.lumo.post("/api/tasks/\(task.id)", ["title": title.trimmingCharacters(in: .whitespaces),
                                                                               "body": detail, "group": group, "kind": kind,
                                                                               "tags": clean.joined(separator: ",")])
            await saved()
            return true
        } catch {
            self.error = error.localizedDescription
            return false
        }
    }

    private func save() async {
        if await saveChanges() { dismiss() }
    }

    private func done() async {
        if changed {
            if !(await saveChanges()) { return }
        }
        await finish()
        dismiss()
    }

    /// Start the task on the board: persist edits first, then open the channel/agent picker.
    private func beginStart() async {
        if changed {
            if !(await saveChanges()) { return }
        }
        posting = true
    }
}

/// The capture bar at the bottom: type, pick office/personal and when, mark as an idea, return to add.
/// The keyboard stays up so tasks can go in one after another.
struct QuickCapture: View {
    let close: () -> Void
    let add: @MainActor (String, String, String, Bool) async -> Void
    @AppStorage("dashGroup") private var group = "personal"
    @AppStorage("dashKind") private var kind = "anytime"
    @State private var title = ""
    @State private var idea = false
    @FocusState private var focused: Bool

    var body: some View {
        let text = title.trimmingCharacters(in: .whitespacesAndNewlines)
        VStack(spacing: 8) {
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
            HStack(alignment: .bottom, spacing: 10) {
                TextField(idea ? "Capture an idea" : "New task", text: $title, axis: .vertical)
                    .lineLimit(1...4)
                    .focused($focused)
                    .submitLabel(.done)
                    .onSubmit { submit(text) }
                    .padding(.horizontal, 16).padding(.vertical, 12)
                    .glassEffect(.regular.interactive(), in: .rect(cornerRadius: 23))
                Button { submit(text) } label: {
                    Image(systemName: "arrow.up").font(.body.weight(.bold)).foregroundStyle(Slack.onSend).frame(width: 40, height: 40)
                        .background(text.isEmpty ? Slack.muted.opacity(0.4) : Slack.send, in: .circle)
                }
                .buttonStyle(.plain)
                .disabled(text.isEmpty)
            }
        }
        .padding(.horizontal).padding(.bottom, 8)
        .onAppear { focused = true }
        .onChange(of: focused) { if !focused { close() } }
    }

    private func option(_ title: String, _ symbol: String, _ on: Bool) -> some View {
        Label(title, systemImage: symbol)
            .font(.footnote.weight(.semibold))
            .foregroundStyle(on ? Slack.strong : Slack.muted)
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

/// Starting a task: post it to a channel or directly to an agent's DM, so the work begins on the board.
struct TaskStartPicker: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let task: DashTask
    let title: String
    let detail: String
    @State private var busy = false
    @State private var error: String?

    private var message: String? { Slackish.startBody(title: title, detail: detail, id: task.id) }
    private var channels: [Channel] { model.channels.filter { !$0.dm } }

    var body: some View {
        NavigationStack {
            List {
                if !channels.isEmpty {
                    Section("Channels") {
                        ForEach(channels) { c in
                            Button { Task { await post(channel: c) } } label: {
                                Label("#\(c.name)", systemImage: "number")
                                    .foregroundStyle(Slack.strong)
                            }
                            .buttonStyle(.plain).disabled(busy)
                        }
                    }
                }
                if !model.agents.isEmpty {
                    Section("Agents — direct message") {
                        ForEach(model.agents) { a in
                            Button { Task { await post(agent: a) } } label: {
                                HStack(spacing: 12) {
                                    if let mascot = model.mascot(a.handle) {
                                        Text(mascot).font(.title2)
                                    } else {
                                        Image(systemName: "person.crop.circle.fill").font(.title2).foregroundStyle(Slack.muted)
                                    }
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(a.display.isEmpty ? a.handle : a.display)
                                            .font(.body.weight(.semibold)).foregroundStyle(Slack.strong)
                                        Text("@\(a.handle)").font(.footnote).foregroundStyle(Slack.muted)
                                    }
                                    Spacer()
                                }
                            }
                            .buttonStyle(.plain).disabled(busy)
                        }
                    }
                }
                if channels.isEmpty && model.agents.isEmpty {
                    Text("No channels or agents to post to.").font(.body).foregroundStyle(Slack.muted)
                }
                if let error {
                    ErrorPill(text: error).listRowSeparator(.hidden)
                }
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .slackCanvas()
            .navigationTitle("Post this task")
            .navigationSubtitle("#\(task.id) · \(title)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", systemImage: "xmark") { dismiss() } }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func post(channel c: Channel) async {
        guard !busy, let body = message else { return }
        busy = true
        defer { busy = false }
        do {
            let _: Done = try await model.lumo.post("/api/channels/\(c.id)/messages", ["body": body])
            dismiss()
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func post(agent a: Member) async {
        guard !busy, let body = message else { return }
        busy = true
        defer { busy = false }
        do {
            let c = try await model.dm(with: a.handle)
            let _: Done = try await model.lumo.post("/api/channels/\(c.id)/messages", ["body": body])
            dismiss()
        } catch {
            self.error = error.localizedDescription
        }
    }
}
