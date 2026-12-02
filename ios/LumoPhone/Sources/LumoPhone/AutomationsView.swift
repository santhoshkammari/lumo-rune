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

    var project: String { (directory as NSString).lastPathComponent }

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
            if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
            if let note {
                Label(note, systemImage: "checkmark.circle.fill").font(.subheadline).foregroundStyle(Slack.green)
                    .listRowBackground(Color.clear)
            }
            if let items {
                let active = items.filter { $0.status == "active" }
                let paused = items.filter { $0.status == "paused" }
                let done = items.filter { $0.status == "done" }
                summary(active: active.count, paused: paused.count, failed: items.filter { $0.lastOutcome == "failed" }.count)
                if items.isEmpty {
                    ContentUnavailableView("No automations yet", systemImage: "clock.arrow.2.circlepath",
                                           description: Text("Tap + and describe one, like “every morning at 9, summarize open PRs”."))
                        .listRowBackground(Color.clear)
                }
                section("Running", active)
                section("Paused", paused)
                if !done.isEmpty {
                    Section {
                        DisclosureGroup(isExpanded: $showDone) {
                            ForEach(done) { row($0) }
                        } label: {
                            Text("Finished · \(done.count)").font(.subheadline.weight(.semibold)).foregroundStyle(Slack.muted)
                        }
                    }
                }
            } else if error == nil {
                ProgressView().frame(maxWidth: .infinity).listRowBackground(Color.clear)
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Slack.background)
        .navigationTitle("Automations")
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
        HStack(spacing: 10) {
            stat("\(active)", "running", Slack.green)
            stat("\(paused)", "paused", .orange)
            stat("\(failed)", "failed last run", failed > 0 ? .red : Slack.muted)
        }
        .listRowBackground(Color.clear)
        .listRowInsets(EdgeInsets())
    }

    private func stat(_ n: String, _ label: String, _ color: Color) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(n).font(.title2.weight(.bold)).foregroundStyle(color)
            Text(label).font(.caption).foregroundStyle(Slack.muted)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .slackCard(padding: 12)
    }

    @ViewBuilder private func section(_ title: String, _ rows: [Automation]) -> some View {
        if !rows.isEmpty {
            Section(title) { ForEach(rows) { row($0) } }
        }
    }

    private func row(_ a: Automation) -> some View {
        NavigationLink(value: a) {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: a.symbol).font(.system(size: 17)).foregroundStyle(a.status == "active" ? Slack.link : Slack.muted)
                    .frame(width: 30, height: 30).background(Slack.line, in: .rect(cornerRadius: 8))
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(a.name).font(.body.weight(.semibold)).foregroundStyle(Slack.strong).lineLimit(1)
                        if a.lastOutcome == "failed" { Image(systemName: "exclamationmark.triangle.fill").font(.caption).foregroundStyle(.red) }
                    }
                    Text(a.when).font(.caption).foregroundStyle(Slack.text).lineLimit(1)
                    Text(a.what).font(.caption).foregroundStyle(Slack.muted).lineLimit(2)
                    HStack(spacing: 8) {
                        if a.status == "active", let next = Automation.relative(a.nextDueAt) { Text("next \(next)") }
                        Text("\(a.runCount) run\(a.runCount == 1 ? "" : "s")")
                        Text(a.project)
                    }
                    .font(.caption2).foregroundStyle(Slack.muted)
                }
            }
            .padding(.vertical, 2)
        }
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
                Text(item.what).font(item.action.type == "prompt" ? .body : .system(size: 13, design: .monospaced))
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
