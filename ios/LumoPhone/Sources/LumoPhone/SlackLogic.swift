import Foundation

// Pure, Foundation-only logic behind the Slack-style screens. No SwiftUI here, so the
// `ios/LumoLogic` test package can compile and test this file on Linux.

/// Anything shown as a conversation row: a channel or a DM.
protocol Conversation {
    var name: String { get }
    var dm: Bool { get }
    var unread: Int { get }
}

/// How Home orders its sections (the filter menu's "Sort by").
enum SortMode: String, CaseIterable, Sendable {
    case sections = "Sections"
    case alphabetical = "Alphabetical"
    case unreadFirst = "Unread first"
}

/// What Home shows (the filter menu's "Filter").
enum HomeFilter: String, CaseIterable, Sendable {
    case all = "All conversations"
    case unreads = "Unreads"
    case channels = "Channels"
}

/// Home's lists after sorting and filtering.
struct HomeLayout<C: Conversation> {
    var unreads: [C] = []
    var channels: [C] = []
    var dms: [C] = []
}

enum Slackish {
    /// The display name of a conversation: DMs are stored as `dm-<handle>`.
    static func title(name: String, dm: Bool) -> String {
        dm && name.hasPrefix("dm-") ? String(name.dropFirst(3)) : name
    }

    /// Splits conversations into Home's sections. With `unreadsOnTop`, unread ones move to the
    /// Unreads section and leave their own section, like Slack.
    static func layout<C: Conversation>(_ all: [C], sort: SortMode, filter: HomeFilter, unreadsOnTop: Bool) -> HomeLayout<C> {
        let shown = all.filter { c in
            switch filter {
            case .all: true
            case .unreads: c.unread > 0
            case .channels: !c.dm
            }
        }
        let ordered = shown.sorted { a, b in
            let ta = title(name: a.name, dm: a.dm).lowercased(), tb = title(name: b.name, dm: b.dm).lowercased()
            switch sort {
            case .sections, .alphabetical: return ta < tb
            case .unreadFirst: return (a.unread > 0 ? 0 : 1, ta) < (b.unread > 0 ? 0 : 1, tb)
            }
        }
        var out = HomeLayout<C>()
        // Channels keep their own section and show their own badge; only DMs move to Unreads.
        out.unreads = unreadsOnTop ? ordered.filter { $0.dm && $0.unread > 0 } : []
        out.channels = ordered.filter { !$0.dm }
        out.dms = ordered.filter { $0.dm && !(unreadsOnTop && $0.unread > 0) }
        return out
    }

    /// The menu subtitle under "Sort by": "Sections. Unreads on top."
    static func sortSummary(_ sort: SortMode, unreadsOnTop: Bool) -> String {
        sort.rawValue + "." + (unreadsOnTop ? " Unreads on top." : "")
    }

    // MARK: Mentions

    /// The `@word` being typed at the end of the draft, without the `@`, lowercased.
    /// Nil when the last word is not a mention.
    static func mentionQuery(_ draft: String) -> String? {
        guard let last = draft.split(omittingEmptySubsequences: false, whereSeparator: { $0 == " " || $0 == "\n" }).last,
              last.hasPrefix("@") else { return nil }
        return String(last.dropFirst()).lowercased()
    }

    /// Replaces the trailing `@query` with `@handle `.
    static func completeMention(_ draft: String, handle: String) -> String {
        guard let q = mentionQuery(draft) else { return draft + "@\(handle) " }
        return String(draft.dropLast(q.count + 1)) + "@\(handle) "
    }

    /// Handles or display names that start with the query (empty query matches all).
    static func mentionMatches(_ query: String, handles: [(handle: String, display: String)]) -> [String] {
        handles.filter { query.isEmpty || $0.handle.lowercased().hasPrefix(query) || $0.display.lowercased().hasPrefix(query) }
            .map(\.handle)
    }

    /// The slash command being typed when the whole draft starts with `/`.
    static func slashQuery(_ draft: String) -> String? {
        guard draft.hasPrefix("/"), !draft.contains(" "), !draft.contains("\n") else { return nil }
        return String(draft.dropFirst()).lowercased()
    }

    static func canSend(_ draft: String) -> Bool {
        !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// The name to create a channel with, or nil when the field is blank.
    static func channelName(_ typed: String) -> String? {
        let name = typed.trimmingCharacters(in: .whitespaces)
        return name.isEmpty ? nil : name
    }

    // MARK: Dates

    /// Unix seconds or milliseconds to a Date.
    static func date(_ unix: Double) -> Date {
        Date(timeIntervalSince1970: unix > 10_000_000_000 ? unix / 1000 : unix)
    }

    static func ordinal(_ n: Int) -> String {
        let suffix: String
        switch (n % 100, n % 10) {
        case (11...13, _): suffix = "th"
        case (_, 1): suffix = "st"
        case (_, 2): suffix = "nd"
        case (_, 3): suffix = "rd"
        default: suffix = "th"
        }
        return "\(n)\(suffix)"
    }

    /// Slack's date separator: "Today", "Yesterday", "Nov 28th", or "Nov 28th, 2025" for older years.
    static func dayLabel(_ d: Date, now: Date = Date(), calendar: Calendar = .current) -> String {
        if calendar.isDate(d, inSameDayAs: now) { return "Today" }
        if let y = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(d, inSameDayAs: y) { return "Yesterday" }
        let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        let c = calendar.dateComponents([.year, .month, .day], from: d)
        let base = "\(months[(c.month ?? 1) - 1]) \(ordinal(c.day ?? 1))"
        return c.year == calendar.component(.year, from: now) ? base : "\(base), \(c.year ?? 0)"
    }

    /// Indexes of messages that start a new day, with the label to show above them.
    /// Timestamps of 0 (unknown) never start a day.
    static func daySeparators(_ times: [Double], now: Date = Date(), calendar: Calendar = .current) -> [Int: String] {
        var out: [Int: String] = [:]
        var last: Date?
        for (i, t) in times.enumerated() where t > 0 {
            let d = date(t)
            if last.map({ !calendar.isDate($0, inSameDayAs: d) }) ?? true {
                out[i] = dayLabel(d, now: now, calendar: calendar)
            }
            last = d
        }
        return out
    }

    /// Whether a message folds under the one before it (same author within 5 minutes, same day).
    static func continues(prevAuthor: String?, prevAt: Double, author: String, at: Double, calendar: Calendar = .current) -> Bool {
        guard let prevAuthor, prevAuthor == author else { return false }
        if at == 0 || prevAt == 0 { return true }
        return abs(at - prevAt) < 300 && calendar.isDate(date(at), inSameDayAs: date(prevAt))
    }

    /// "7:41 AM": the time next to a message author.
    static func clock(_ unix: Double, calendar: Calendar = .current) -> String {
        guard unix > 0 else { return "" }
        let f = DateFormatter()
        f.calendar = calendar
        f.timeZone = calendar.timeZone
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "h:mm a"
        return f.string(from: date(unix))
    }

    /// The short time on a row ("9:41 AM" today, "Nov 28th" otherwise) used in Activity and DMs.
    static func shortStamp(_ unix: Double, now: Date = Date(), calendar: Calendar = .current) -> String {
        guard unix > 0 else { return "" }
        let d = date(unix)
        if calendar.isDate(d, inSameDayAs: now) { return clock(unix, calendar: calendar) }
        return dayLabel(d, now: now, calendar: calendar)
    }

    /// Who the human is waiting on for a reply: the DM's agent, or the agent @mentioned in the last
    /// message, while that message is the human's own and under 10 minutes old. `/clear` waits on no one.
    static func awaitedReply(lastAuthor: String?, lastBody: String, lastAt: Double, me: String, dmWith: String?,
                             agents: [String], now: Date = Date()) -> String? {
        guard let lastAuthor, lastAuthor.lowercased() == me.lowercased() else { return nil }
        if lastAt > 0, now.timeIntervalSince(date(lastAt)) > 600 { return nil }
        if lastBody.trimmingCharacters(in: .whitespaces).hasPrefix("/") { return nil }
        if let dmWith, agents.contains(dmWith) { return dmWith }
        for word in lastBody.split(whereSeparator: { $0 == " " || $0 == "\n" }) where word.hasPrefix("@") {
            let handle = word.dropFirst().trimmingCharacters(in: .punctuationCharacters).lowercased()
            if let agent = agents.first(where: { $0.lowercased() == handle }) { return agent }
        }
        return nil
    }

    // MARK: Labels

    static func plural(_ n: Int, _ word: String) -> String {
        "\(n) \(word)\(n == 1 ? "" : "s")"
    }

    static func replies(_ n: Int) -> String { n == 1 ? "1 reply" : "\(n) replies" }

    /// "1 member • 2 tabs" under a channel name.
    static func channelSubtitle(members: Int, tabs: Int) -> String {
        "\(plural(members, "member")) • \(plural(tabs, "tab"))"
    }

    // MARK: Activity

    enum ActivityFilter: String, CaseIterable, Sendable {
        case all = "All", dms = "DMs", mentions = "Mentions", threads = "Threads"
    }

    struct Item: Identifiable, Equatable, Sendable {
        var id: String { "\(channelID)-\(messageID)" }
        let channelID: Int
        let channelName: String
        let dm: Bool
        let unread: Bool
        let messageID: Int
        let author: String
        let body: String
        let at: Double
        let replies: Int
    }

    static func mentions(_ body: String, of handle: String) -> Bool {
        body.lowercased().contains("@\(handle.lowercased())") || body.lowercased().contains("@here") || body.lowercased().contains("@channel")
    }

    /// Activity: messages from others, newest first, filtered by chip and the Unreads pill.
    static func activity(_ items: [Item], filter: ActivityFilter, me: String, unreadsOnly: Bool) -> [Item] {
        items.filter { $0.author.lowercased() != me.lowercased() }
            .filter { !unreadsOnly || $0.unread }
            .filter { i in
                switch filter {
                case .all: true
                case .dms: i.dm
                case .mentions: mentions(i.body, of: me)
                case .threads: i.replies > 0
                }
            }
            .sorted { $0.at > $1.at }
    }

    /// The bold first line of an Activity row.
    static func activityTitle(_ i: Item, me: String) -> String {
        i.dm ? "\(title(name: i.channelName, dm: true)) and you" : "#\(i.channelName)"
    }

    /// The grey second line of an Activity row.
    static func activitySubtitle(_ i: Item, me: String) -> String {
        if i.replies > 0 { return i.dm ? "Thread in Direct Message" : "Thread in #\(i.channelName)" }
        if !i.dm && mentions(i.body, of: me) { return "Mention in #\(i.channelName)" }
        return i.dm ? "Direct Message" : "Message in #\(i.channelName)"
    }

    /// The newest message per conversation, for DM rows.
    static func latest(_ items: [Item]) -> [Int: Item] {
        var out: [Int: Item] = [:]
        for i in items where (out[i.channelID]?.at ?? -1) <= i.at { out[i.channelID] = i }
        return out
    }

    // MARK: Search

    /// Case- and diacritic-insensitive match on every word of the query.
    static func matches(_ query: String, _ fields: String...) -> Bool {
        let words = query.split(separator: " ").map(String.init)
        guard !words.isEmpty else { return true }
        let hay = fields.joined(separator: " ").folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
        return words.allSatisfy { hay.contains($0.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)) }
    }

    /// Recent searches: newest first, unique (ignoring case), at most `limit`.
    static func pushRecent(_ list: [String], _ query: String, limit: Int = 8) -> [String] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return list }
        return Array(([q] + list.filter { $0.lowercased() != q.lowercased() }).prefix(limit))
    }

    /// The Home mic is a direct line to Kiwi: speech becomes a message in this agent's DM.
    static let voiceAgent = "kiwi"

    /// Speech-to-text before sending: trim once, and send nothing when it was silence.
    static func voiceBody(_ said: String) -> String? {
        let body = said.trimmingCharacters(in: .whitespacesAndNewlines)
        return canSend(body) ? body : nil
    }

    /// The sidebar's agent lists: pinned agents (a Pinned section, only when there are some), then
    /// everyone else with the main agent always first. A handle that no longer exists (deleted) drops out.
    static func sidebarAgents(_ handles: [String], pinned: Set<String>, main: String = voiceAgent) -> (pinned: [String], rest: [String]) {
        let top = handles.filter { $0 != main && pinned.contains($0) }
        let rest = handles.filter { $0 != main && !pinned.contains($0) }
        return (top, (handles.contains(main) ? [main] : []) + rest)
    }

    /// The body of a Start message from a Dash card: the task and its id on the first line, the
    /// optional detail, then how to read and close the task, so the agent knows what it is working on.
    static func startBody(title: String, detail: String, id: Int) -> String? {
        let t = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canSend(t) else { return nil }
        var lines = ["Task #\(id): \(t)"]
        let d = detail.trimmingCharacters(in: .whitespacesAndNewlines)
        if !d.isEmpty { lines.append(d) }
        lines.append("Dash task #\(id) — read it with `dash show \(id)`, post progress with `dash comment \(id) \"...\"`, and when it is done run `dash archive \(id) -c \"done: <what and where>\"`.")
        return lines.joined(separator: "\n")
    }

}
