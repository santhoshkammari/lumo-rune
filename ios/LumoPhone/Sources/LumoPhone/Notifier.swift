import BackgroundTasks
import SwiftUI
import UserNotifications

/// Notification settings. Everything is on by default; Preferences → Notifications changes it.
enum NotifyKey {
    static let enabled = "notify.enabled"
    static let dm = "notify.dm"
    static let mention = "notify.mention"
    static let channel = "notify.channel"
    static let automation = "notify.automation"
    static let automationFailed = "notify.automationFailed"
    static let agentNew = "notify.agentNew"
    static let tasksDue = "notify.tasksDue"
    static let tasksHour = "notify.tasksHour"
    static let offline = "notify.offline"
    static let preview = "notify.preview"
    static let sound = "notify.sound"
    static let badge = "notify.badge"
    static let quiet = "notify.quiet"
    static let quietFrom = "notify.quietFrom"
    static let quietTo = "notify.quietTo"
    static let muted = "notify.muted"
    static let since = "notify.since"

    static func on(_ key: String) -> Bool { UserDefaults.standard.object(forKey: key) as? Bool ?? true }
    static func hour(_ key: String, _ fallback: Int) -> Int { UserDefaults.standard.object(forKey: key) as? Int ?? fallback }
}

/// One thing worth a banner (`GET /api/notify`).
struct NotifyEvent: Decodable, Sendable {
    let kind: String
    let title: String
    let body: String
    var channel: Int?
    var author: String?
    let at: Double
    let id: String
}

struct NotifyFeed: Decodable, Sendable {
    let now: Double
    let events: [NotifyEvent]
}

/// Turns server events into local notifications: while the app is open (every refresh) and in
/// background app refresh. Taps open the channel the banner came from.
@MainActor final class Notifier: NSObject, UNUserNotificationCenterDelegate {
    static let shared = Notifier()
    static let refreshID = "com.santhosh.LumoPhone.refresh"

    weak var model: AppModel?
    private var knownAgents: Set<String>?
    private var failures = 0

    func start(_ model: AppModel) {
        self.model = model
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        center.requestAuthorization(options: [.alert, .sound, .badge]) { _, _ in }
        if UserDefaults.standard.object(forKey: NotifyKey.since) == nil {
            UserDefaults.standard.set(Date().timeIntervalSince1970, forKey: NotifyKey.since)
        }
    }

    /// Checks the server once and posts whatever passes the settings.
    func check(_ model: AppModel) async {
        guard model.connected, NotifyKey.on(NotifyKey.enabled) else { return }
        let since = UserDefaults.standard.double(forKey: NotifyKey.since)
        do {
            let feed: NotifyFeed = try await model.lumo.get("/api/notify", ["since": String(since)])
            failures = 0
            UserDefaults.standard.set(feed.now, forKey: NotifyKey.since)
            for e in feed.events where allowed(e, model) { post(e) }
        } catch {
            failures += 1
            if failures == 3 && NotifyKey.on(NotifyKey.offline) {
                post(NotifyEvent(kind: "offline", title: "Lumo server unreachable",
                                 body: "Can't reach \(model.active?.host ?? "the laptop"). Agents may be stuck until it's back.",
                                 at: Date().timeIntervalSince1970, id: "offline"))
            }
        }
        newAgents(model)
        if let tasks: [DashTask] = try? await model.lumo.get("/api/tasks", ["archive": "0"]) {
            scheduleTasks(count: tasks.filter { $0.kind == "today" }.count)
        }
        if NotifyKey.on(NotifyKey.badge) {
            try? await UNUserNotificationCenter.current().setBadgeCount(model.channels.reduce(0) { $0 + $1.unread })
        }
    }

    private func allowed(_ e: NotifyEvent, _ model: AppModel) -> Bool {
        if let c = e.channel, c == model.viewing { return false }
        if let c = e.channel, Self.muted.contains(c) { return false }
        if quietNow && e.kind != "automation_failed" { return false }
        switch e.kind {
        case "dm": return NotifyKey.on(NotifyKey.dm)
        case "mention": return NotifyKey.on(NotifyKey.mention)
        case "channel": return NotifyKey.on(NotifyKey.channel)
        case "automation": return NotifyKey.on(NotifyKey.automation)
        case "automation_failed": return NotifyKey.on(NotifyKey.automationFailed)
        default: return true
        }
    }

    private var quietNow: Bool {
        guard UserDefaults.standard.bool(forKey: NotifyKey.quiet) else { return false }
        let h = Calendar.current.component(.hour, from: Date())
        let from = NotifyKey.hour(NotifyKey.quietFrom, 22), to = NotifyKey.hour(NotifyKey.quietTo, 8)
        return from <= to ? (h >= from && h < to) : (h >= from || h < to)
    }

    static var muted: Set<Int> {
        get { Set((UserDefaults.standard.array(forKey: NotifyKey.muted) as? [Int]) ?? []) }
        set { UserDefaults.standard.set(Array(newValue), forKey: NotifyKey.muted) }
    }

    private func newAgents(_ model: AppModel) {
        let now = Set(model.agents.map(\.handle))
        defer { if !now.isEmpty { knownAgents = now } }
        guard let known = knownAgents, NotifyKey.on(NotifyKey.agentNew) else { return }
        for h in now.subtracting(known) {
            let name = model.member(h).map { $0.display.isEmpty ? $0.handle : $0.display } ?? h
            post(NotifyEvent(kind: "agent", title: "New agent: \(name)", body: "It's in Direct messages now.",
                             at: Date().timeIntervalSince1970, id: "agent-\(h)"))
        }
    }

    private func post(_ e: NotifyEvent) {
        let content = UNMutableNotificationContent()
        content.title = e.title
        content.body = NotifyKey.on(NotifyKey.preview) || e.channel == nil ? e.body : "New message"
        if NotifyKey.on(NotifyKey.sound) { content.sound = .default }
        content.threadIdentifier = e.channel.map { "c\($0)" } ?? e.kind
        if let c = e.channel { content.userInfo = ["channel": c] }
        content.interruptionLevel = e.kind == "dm" || e.kind == "mention" || e.kind == "automation_failed" ? .timeSensitive : .active
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: e.id, content: content, trigger: nil))
    }

    /// A morning reminder with today's Dash to-dos, rescheduled on every refresh.
    func scheduleTasks(count: Int) {
        let center = UNUserNotificationCenter.current()
        center.removePendingNotificationRequests(withIdentifiers: ["tasks-due"])
        guard NotifyKey.on(NotifyKey.enabled), NotifyKey.on(NotifyKey.tasksDue), count > 0 else { return }
        let content = UNMutableNotificationContent()
        content.title = "Today in Dash"
        content.body = "\(count) to-do\(count == 1 ? "" : "s") due today."
        if NotifyKey.on(NotifyKey.sound) { content.sound = .default }
        var when = DateComponents()
        when.hour = NotifyKey.hour(NotifyKey.tasksHour, 9)
        center.add(UNNotificationRequest(identifier: "tasks-due", content: content,
                                         trigger: UNCalendarNotificationTrigger(dateMatching: when, repeats: false)))
    }

    static func scheduleBackground() {
        let req = BGAppRefreshTaskRequest(identifier: refreshID)
        req.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        try? BGTaskScheduler.shared.submit(req)
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async
        -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        let id = response.notification.request.content.userInfo["channel"] as? Int
        await MainActor.run {
            guard let model, let id else { return }
            if let c = model.channels.first(where: { $0.id == id }) {
                model.tab = "home"
                model.go = .channel(c)
            }
        }
    }
}

/// Preferences → Notifications: what, when and how.
struct NotificationSettings: View {
    @Environment(AppModel.self) private var model
    @AppStorage(NotifyKey.enabled) private var enabled = true
    @AppStorage(NotifyKey.dm) private var dm = true
    @AppStorage(NotifyKey.mention) private var mention = true
    @AppStorage(NotifyKey.channel) private var channel = true
    @AppStorage(NotifyKey.automation) private var automation = true
    @AppStorage(NotifyKey.automationFailed) private var automationFailed = true
    @AppStorage(NotifyKey.agentNew) private var agentNew = true
    @AppStorage(NotifyKey.tasksDue) private var tasksDue = true
    @AppStorage(NotifyKey.tasksHour) private var tasksHour = 9
    @AppStorage(NotifyKey.offline) private var offline = true
    @AppStorage(NotifyKey.preview) private var preview = true
    @AppStorage(NotifyKey.sound) private var sound = true
    @AppStorage(NotifyKey.badge) private var badge = true
    @AppStorage(NotifyKey.quiet) private var quiet = false
    @AppStorage(NotifyKey.quietFrom) private var quietFrom = 22
    @AppStorage(NotifyKey.quietTo) private var quietTo = 8
    @State private var muted = Notifier.muted
    @State private var status: UNAuthorizationStatus?

    var body: some View {
        Form {
            if status == .denied {
                Section {
                    Button("Notifications are off for Lumo in iOS Settings. Open Settings") {
                        if let url = URL(string: UIApplication.openNotificationSettingsURLString) { UIApplication.shared.open(url) }
                    }
                }
            }
            Section {
                Toggle("Allow notifications", isOn: $enabled)
            } footer: {
                Text("Lumo checks the laptop while the app is open and in the background whenever iOS allows it (roughly every 15 minutes or more).")
            }
            if enabled {
                Section("Messages") {
                    Toggle("Direct messages", isOn: $dm)
                    Toggle("Mentions of you, @all or @here", isOn: $mention)
                    Toggle("Every agent message in channels", isOn: $channel)
                }
                Section("Work") {
                    Toggle("Automation ran", isOn: $automation)
                    Toggle("Automation failed", isOn: $automationFailed)
                    Toggle("New agent created", isOn: $agentNew)
                    Toggle("Laptop server unreachable", isOn: $offline)
                }
                Section("Dash") {
                    Toggle("Morning reminder of today's to-dos", isOn: $tasksDue)
                    if tasksDue { hourPicker("Remind at", $tasksHour) }
                }
                Section {
                    Toggle("Quiet hours", isOn: $quiet)
                    if quiet {
                        hourPicker("From", $quietFrom)
                        hourPicker("To", $quietTo)
                    }
                } header: { Text("When") } footer: {
                    Text("During quiet hours only failed automations come through.")
                }
                Section("Style") {
                    Toggle("Show message text", isOn: $preview)
                    Toggle("Sound", isOn: $sound)
                    Toggle("Unread count on the app icon", isOn: $badge)
                }
                if !model.channels.isEmpty {
                    Section {
                        ForEach(model.channels) { c in
                            Toggle(isOn: Binding(get: { !muted.contains(c.id) }, set: { on in
                                if on { muted.remove(c.id) } else { muted.insert(c.id) }
                                Notifier.muted = muted
                            })) {
                                Text(c.dm ? c.title : "#\(c.name)")
                            }
                        }
                    } header: { Text("Channels and DMs") } footer: { Text("Turn one off to mute it.") }
                }
            }
        }
        .navigationTitle("Notifications")
        .navigationBarTitleDisplayMode(.inline)
        .task { status = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus }
        .onChange(of: badge) { _, on in if !on { Task { try? await UNUserNotificationCenter.current().setBadgeCount(0) } } }
    }

    private func hourPicker(_ title: String, _ value: Binding<Int>) -> some View {
        Picker(title, selection: value) {
            ForEach(0..<24, id: \.self) { h in
                Text(Calendar.current.date(bySettingHour: h, minute: 0, second: 0, of: Date())!.formatted(date: .omitted, time: .shortened)).tag(h)
            }
        }
    }
}
