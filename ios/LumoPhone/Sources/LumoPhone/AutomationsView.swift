import SwiftUI

/// One OpenCode automation (`GET /api/automations`).
struct Automation: Decodable, Sendable, Identifiable, Hashable {
    struct Trigger: Decodable, Sendable, Hashable {
        let type: String
        var at: String?
        var every: String?
        var cron: String?
        var server: String?
        var event: String?
    }
    struct Action: Decodable, Sendable, Hashable {
        let type: String
        var prompt: String?
        var command: String?
        var code: String?
    }
    struct Times: Decodable, Sendable, Hashable { let created: Double; let updated: Double }
    let id: String
    let name: String
    let directory: String
    let trigger: Trigger
    let tz: String
    let action: Action
    let status: String
    var nextDueAt: Double?
    let runCount: Int
    var lastRunAt: Double?
    var lastOutcome: String?
    var lastOutput: String?
    let time: Times

    var when: String {
        switch trigger.type {
        case "at": return "Once · " + (trigger.at.flatMap(Self.date) ?? trigger.at ?? "")
        case "every": return "Every " + (trigger.every ?? "")
        case "cron": return "Cron · " + (trigger.cron ?? "")
        default: return "On \(trigger.event ?? "event")" + (trigger.server.map { " · \($0)" } ?? "")
        }
    }

    var what: String {
        switch action.type {
        case "prompt": return action.prompt ?? ""
        case "shell": return "$ " + (action.command ?? "")
        default: return action.code ?? ""
        }
    }

    var symbol: String {
        switch action.type {
        case "prompt": return "text.bubble"
        case "shell": return "terminal"
        default: return "curlybraces"
        }
    }

    var project: String { Self.tidy(directory) }

    /// Home folder paths shortened to ~ so prompts read on a phone.
    static func tidy(_ text: String) -> String { text.replacingOccurrences(of: #"/home/[^/\s]+"#, with: "~", options: .regularExpression) }

    static func date(_ iso: String) -> String? {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        guard let d = f.date(from: iso) ?? ISO8601DateFormatter().date(from: iso) else { return nil }
        return d.formatted(date: .abbreviated, time: .shortened)
    }

    static func relative(_ ms: Double?) -> String? {
        guard let ms else { return nil }
        return Date(timeIntervalSince1970: ms / 1000).formatted(.relative(presentation: .named))
    }
}

/// Automations: what is scheduled, what ran, what failed. Pause, resume or delete with a swipe;
/// describe a new one in plain words and kiwi creates it with OpenCode's automation tool.
struct AutomationsView: View {
    @Environment(AppModel.self) private var model
    @State private var items: [Automation]?
    @State private var error: String?
    @State private var creating = false
    @State private var note: String?
    @State private var showDone = false

    var body: some View {
        List {
            if let error { ErrorPill(text: error).plainRow() }
            if let note {
                Label(note, systemImage: "checkmark.circle.fill").font(.subheadline).foregroundStyle(Slack.green).plainRow()
            }
            if let items {
                let active = items.filter { $0.status == "active" }
                let paused = items.filter { $0.status == "paused" }
                let done = items.filter { $0.status == "done" }
                summary(active: active.count, paused: paused.count, failed: items.filter { $0.lastOutcome == "failed" }.count)
                    .plainRow(top: 4, bottom: 8)
                if items.isEmpty {
                    ContentUnavailableView("No automations yet", systemImage: "clock.arrow.2.circlepath",
                                           description: Text("Tap + and describe one, like “every morning at 9, summarize open PRs”."))
                        .plainRow()
                }
                group("Running", active)
                group("Paused", paused)
                if !done.isEmpty {
                    Button { withAnimation(.easeInOut(duration: 0.2)) { showDone.toggle() } } label: {
                        HStack {
                            header("Finished · \(done.count)")
                            Spacer()
                            Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Slack.muted)
                                .rotationEffect(.degrees(showDone ? 90 : 0))
                        }
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .plainRow(top: 14, bottom: 6)
                    if showDone { ForEach(done) { card($0) } }
                }
            } else if error == nil {
                ProgressView().frame(maxWidth: .infinity).padding(.top, 40).plainRow()
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .slackCanvas()
        .navigationTitle("Automations")
        .navigationBarTitleDisplayMode(.inline)
        .navigationDestination(for: Automation.self) { AutomationDetail(item: $0) { await load() } }
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("New automation", systemImage: "plus") { creating = true }
            }
        }
        .sheet(isPresented: $creating) {
            NewAutomationSheet { request in
                let _: [String: Int] = try await model.lumo.post("/api/automations", ["request": request])
                note = "Kiwi is creating it. It shows up here in a moment."
                Task { try? await Task.sleep(for: .seconds(20)); await load(); note = nil }
            }
            .presentationDetents([.medium, .large])
        }
        .refreshable { await load() }
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(10))
            }
        }
    }

    private func summary(active: Int, paused: Int, failed: Int) -> some View {
        HStack(spacing: 0) {
            stat(active, "Running", Slack.green)
            Divider().frame(height: 32)
            stat(paused, "Paused", paused > 0 ? .orange : Slack.muted)
            Divider().frame(height: 32)
            stat(failed, "Failed", failed > 0 ? .red : Slack.muted)
        }
        .slackCard(padding: 12)
    }

    private func stat(_ n: Int, _ label: String, _ color: Color) -> some View {
        VStack(spacing: 2) {
            Text("\(n)").font(.title3.weight(.bold)).foregroundStyle(n > 0 ? color : Slack.muted)
            Text(label).font(.caption).foregroundStyle(Slack.muted)
        }
        .frame(maxWidth: .infinity)
    }

    private func header(_ title: String) -> some View {
        Text(title.uppercased()).font(.caption.weight(.semibold)).tracking(0.6).foregroundStyle(Slack.muted)
    }

    @ViewBuilder private func group(_ title: String, _ rows: [Automation]) -> some View {
        if !rows.isEmpty {
            header(title).plainRow(top: 14, bottom: 6)
            ForEach(rows) { card($0) }
        }
    }

    private func card(_ a: Automation) -> some View {
        let tint: Color = a.lastOutcome == "failed" ? .red : a.status == "active" ? Slack.green : a.status == "paused" ? .orange : Slack.muted
        return ZStack {
            NavigationLink(value: a) { EmptyView() }.opacity(0)
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 10) {
                    Image(systemName: a.symbol).font(.system(size: 15, weight: .medium)).foregroundStyle(tint)
                        .frame(width: 32, height: 32).background(tint.opacity(0.15), in: .rect(cornerRadius: 9))
                    VStack(alignment: .leading, spacing: 1) {
                        Text(a.name).font(.body.weight(.semibold)).foregroundStyle(Slack.strong).lineLimit(1)
                        Text(a.when).font(.caption).foregroundStyle(Slack.muted).lineLimit(1)
                    }
                    Spacer(minLength: 4)
                    Image(systemName: "chevron.right").font(.caption.weight(.semibold)).foregroundStyle(Slack.muted)
                }
                Text(Automation.tidy(a.what)).font(.subheadline).foregroundStyle(Slack.text).lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                HStack(spacing: 6) {
                    if a.status == "active", let next = Automation.relative(a.nextDueAt) {
                        chip("clock", "Next \(next)", Slack.green)
                    } else if a.status == "paused" {
                        chip("pause.fill", "Paused", .orange)
                    }
                    if a.lastOutcome == "failed" { chip("exclamationmark.triangle.fill", "Last run failed", .red) }
                    chip("arrow.clockwise", a.runCount == 0 ? "Not run yet" : "\(a.runCount) run\(a.runCount == 1 ? "" : "s")", Slack.muted)
                    Spacer(minLength: 0)
                }
            }
            .slackCard(padding: 14)
        }
        .plainRow(top: 5, bottom: 5)
        .swipeActions(edge: .trailing) {
            Button("Delete", systemImage: "trash", role: .destructive) { Task { await act(a, "delete") } }
            if a.status == "active" {
                Button("Pause", systemImage: "pause") { Task { await act(a, "pause") } }.tint(.orange)
            } else if a.status == "paused" {
                Button("Resume", systemImage: "play") { Task { await act(a, "resume") } }.tint(.green)
            }
        }
        .contextMenu {
            if a.status == "active" { Button("Pause", systemImage: "pause") { Task { await act(a, "pause") } } }
            if a.status == "paused" { Button("Resume", systemImage: "play") { Task { await act(a, "resume") } } }
            Button("Copy", systemImage: "doc.on.doc") { UIPasteboard.general.string = a.what }
            Button("Delete", systemImage: "trash", role: .destructive) { Task { await act(a, "delete") } }
        }
    }

    private func chip(_ symbol: String, _ text: String, _ color: Color) -> some View {
        Label(text, systemImage: symbol).labelStyle(.titleAndIcon)
            .font(.caption2.weight(.medium)).foregroundStyle(color).lineLimit(1)
            .padding(.horizontal, 8).padding(.vertical, 4)
            .background(color.opacity(0.13), in: .capsule)
    }

    private func act(_ a: Automation, _ op: String) async {
        do {
            let _: Done = try await model.lumo.post("/api/automations/\(a.id)/\(op)")
            await load()
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func load() async {
        do {
            let list: [Automation] = try await model.lumo.get("/api/automations")
            if list != items { items = list }
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

private extension View {
    /// A full-width List row with no separator or background, so cards sit on the canvas.
    func plainRow(top: CGFloat = 0, bottom: CGFloat = 0) -> some View {
        listRowInsets(EdgeInsets(top: top, leading: 16, bottom: bottom, trailing: 16))
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
    }
}

struct AutomationDetail: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let item: Automation
    let changed: () async -> Void
    @State private var error: String?
    @State private var confirmDelete = false

    var body: some View {
        List {
            if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
            Section {
                LabeledContent("Status", value: item.status.capitalized)
                LabeledContent("When", value: item.when)
                if let next = Automation.relative(item.nextDueAt), item.status == "active" { LabeledContent("Next run", value: next) }
                LabeledContent("Runs", value: "\(item.runCount)")
                if let last = Automation.relative(item.lastRunAt) { LabeledContent("Last run", value: last + (item.lastOutcome.map { " · \($0)" } ?? "")) }
                LabeledContent("Project", value: item.project)
                LabeledContent("Time zone", value: item.tz)
            }
            Section(item.action.type == "prompt" ? "Prompt" : item.action.type == "shell" ? "Command" : "Code") {
                Text(Automation.tidy(item.what)).font(item.action.type == "prompt" ? .body : .system(size: 13, design: .monospaced))
                    .textSelection(.enabled)
            }
            if let out = item.lastOutput, !out.isEmpty {
                Section("Last output") {
                    Text(out).font(.system(size: 12, design: .monospaced)).textSelection(.enabled)
                }
            }
            Section {
                if item.status == "active" {
                    Button("Pause", systemImage: "pause.circle") { Task { await act("pause") } }
                } else if item.status == "paused" {
                    Button("Resume", systemImage: "play.circle") { Task { await act("resume") } }
                }
                Button("Delete automation", systemImage: "trash", role: .destructive) { confirmDelete = true }
            }
        }
        .scrollContentBackground(.hidden)
        .background(Slack.background)
        .navigationTitle(item.name)
        .navigationBarTitleDisplayMode(.inline)
        .confirmationDialog("Delete \(item.name)?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { Task { await act("delete"); dismiss() } }
        }
    }

    private func act(_ op: String) async {
        do {
            let _: Done = try await model.lumo.post("/api/automations/\(item.id)/\(op)")
            await changed()
            if op != "delete" { dismiss() }
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct NewAutomationSheet: View {
    @Environment(\.dismiss) private var dismiss
    let create: (String) async throws -> Void
    @State private var text = ""
    @State private var busy = false
    @State private var error: String?
    @FocusState private var focused: Bool

    private let examples = [
        "Every weekday at 9am, summarize open PRs and failing tests in #general",
        "Every 30 minutes, check if the GPU4 embedding service on 7997 is up; tell me only if it's down",
        "In 2 hours, remind me to review the RBI release",
        "Every night at 11pm, run the test suite and post the numbers",
    ]

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("What should run, and when?", text: $text, axis: .vertical)
                        .lineLimit(3...8).focused($focused)
                } footer: {
                    Text("Kiwi turns this into an OpenCode automation (a timer, schedule or cron).")
                }
                Section("Ideas") {
                    ForEach(examples, id: \.self) { e in
                        Button(e) { text = e }.font(.subheadline).foregroundStyle(Slack.text)
                    }
                }
                if let error { Text(error).foregroundStyle(.red) }
            }
            .navigationTitle("New automation")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if busy { ProgressView() } else {
                        Button("Create") {
                            busy = true
                            Task {
                                defer { busy = false }
                                do { try await create(text); dismiss() } catch { self.error = error.localizedDescription }
                            }
                        }
                        .disabled(text.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
            }
            .onAppear { focused = true }
        }
    }
}
