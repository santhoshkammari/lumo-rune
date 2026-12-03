import Foundation
import Testing
@testable import LumoLogic

struct C: Conversation, Equatable {
    let name: String
    var dm = false
    var unread = 0
}

var utc: Calendar {
    var c = Calendar(identifier: .gregorian)
    c.timeZone = TimeZone(identifier: "UTC")!
    return c
}

func at(_ y: Int, _ m: Int, _ d: Int, _ h: Int = 12, _ min: Int = 0) -> Date {
    utc.date(from: DateComponents(year: y, month: m, day: d, hour: h, minute: min))!
}

@Suite("Home sections")
struct HomeSectionTests {
    let all = [C(name: "temp"), C(name: "general", unread: 2), C(name: "dm-kiwi", dm: true),
               C(name: "dm-rbi", dm: true, unread: 1), C(name: "all-personal")]

    @Test func unreadsMoveToTop() {
        let l = Slackish.layout(all, sort: .sections, filter: .all, unreadsOnTop: true)
        #expect(l.unreads.map(\.name) == ["dm-rbi"])
        #expect(l.channels.map(\.name) == ["all-personal", "general", "temp"])
        #expect(l.dms.map(\.name) == ["dm-kiwi"])
    }

    @Test func unreadsStayInPlaceWhenOff() {
        let l = Slackish.layout(all, sort: .alphabetical, filter: .all, unreadsOnTop: false)
        #expect(l.unreads.isEmpty)
        #expect(l.channels.map(\.name) == ["all-personal", "general", "temp"])
        #expect(l.dms.map(\.name) == ["dm-kiwi", "dm-rbi"])
    }

    @Test func dmsNeverLandInChannels() {
        let dms = [C(name: "dm-zed", dm: true), C(name: "dm-amy", dm: true)]
        for filter in HomeFilter.allCases {
            let l = Slackish.layout(dms, sort: .alphabetical, filter: filter, unreadsOnTop: false)
            #expect(l.unreads.isEmpty)
            #expect(l.channels.isEmpty)
        }
    }

    @Test func unreadFirstSort() {
        let l = Slackish.layout(all, sort: .unreadFirst, filter: .channels, unreadsOnTop: false)
        #expect(l.channels.map(\.name) == ["general", "all-personal", "temp"])
        #expect(l.channels.contains { $0.dm } == false)
    }

    @Test(arguments: [(HomeFilter.unreads, 1), (.channels, 3), (.all, 3)])
    func filters(_ f: HomeFilter, _ count: Int) {
        let l = Slackish.layout(all, sort: .sections, filter: f, unreadsOnTop: false)
        #expect(l.channels.count == count)
    }

    @Test func sortSummary() {
        #expect(Slackish.sortSummary(.sections, unreadsOnTop: true) == "Sections. Unreads on top.")
        #expect(Slackish.sortSummary(.alphabetical, unreadsOnTop: false) == "Alphabetical.")
    }

    @Test func titles() {
        #expect(Slackish.title(name: "dm-kiwi", dm: true) == "kiwi")
        #expect(Slackish.title(name: "dm-kiwi", dm: false) == "dm-kiwi")
        #expect(Slackish.title(name: "general", dm: true) == "general")
    }
}

@Suite("Composer")
struct ComposerTests {
    @Test func mentionQuery() {
        #expect(Slackish.mentionQuery("@") == "")
        #expect(Slackish.mentionQuery("hi @Ki") == "ki")
        #expect(Slackish.mentionQuery("line\n@rb") == "rb")
        #expect(Slackish.mentionQuery("hi @kiwi ") == nil)
        #expect(Slackish.mentionQuery("mail a@b") == nil)
        #expect(Slackish.mentionQuery("") == nil)
    }

    @Test func completeMention() {
        #expect(Slackish.completeMention("hey @ki", handle: "kiwi") == "hey @kiwi ")
        #expect(Slackish.completeMention("@", handle: "rbi") == "@rbi ")
        #expect(Slackish.completeMention("hey ", handle: "rbi") == "hey @rbi ")
    }

    @Test func mentionMatchesHandleOrDisplay() {
        let people = [(handle: "kiwi", display: "Kiwi Lead"), (handle: "deepseek", display: "DeepSeek V4.1"), (handle: "rbi", display: "RBI")]
        #expect(Slackish.mentionMatches("", handles: people) == ["kiwi", "deepseek", "rbi"])
        #expect(Slackish.mentionMatches("de", handles: people) == ["deepseek"])
        #expect(Slackish.mentionMatches("kiwi l", handles: people) == ["kiwi"])
        #expect(Slackish.mentionMatches("zz", handles: people).isEmpty)
    }

    @Test func slashQuery() {
        #expect(Slackish.slashQuery("/") == "")
        #expect(Slackish.slashQuery("/cl") == "cl")
        #expect(Slackish.slashQuery("/clear now") == nil)
        #expect(Slackish.slashQuery("hi /x") == nil)
    }

    @Test func canSend() {
        #expect(!Slackish.canSend(""))
        #expect(!Slackish.canSend("  \n "))
        #expect(Slackish.canSend("@"))
        // A slash command is a valid send.
        #expect(Slackish.canSend("/clear"))
    }

    @Test func completingMentionInMultiLineDraft() {
        // The query is the last @word, across a newline: everything before it stays.
        #expect(Slackish.completeMention("line1\n@ky", handle: "kiwi") == "line1\n@kiwi ")
        #expect(Slackish.completeMention("line1\n@kiwi", handle: "rbi") == "line1\n@rbi ")
    }

    @Test func whitespaceBeforeMentionStillCompletes() {
        // A draft that is all whitespace before the @ still resolves to an empty query.
        #expect(Slackish.mentionQuery("   @") == "")
        #expect(Slackish.completeMention("   @", handle: "rbi") == "   @rbi ")
    }

    @Test func channelNameTrimsAndRejectsBlank() {
        #expect(Slackish.channelName("  plan-budget ") == "plan-budget")
        #expect(Slackish.channelName("") == nil)
        #expect(Slackish.channelName("   ") == nil)
    }
}

@Suite("Dates")
struct DateTests {
    let now = at(2026, 12, 2, 15)

    @Test(arguments: [(1, "1st"), (2, "2nd"), (3, "3rd"), (4, "4th"), (11, "11th"), (12, "12th"), (13, "13th"), (21, "21st"), (22, "22nd"), (28, "28th"), (31, "31st")])
    func ordinals(_ n: Int, _ s: String) { #expect(Slackish.ordinal(n) == s) }

    @Test func dayLabels() {
        #expect(Slackish.dayLabel(at(2026, 12, 2, 1), now: now, calendar: utc) == "Today")
        #expect(Slackish.dayLabel(at(2026, 12, 1, 23), now: now, calendar: utc) == "Yesterday")
        #expect(Slackish.dayLabel(at(2026, 11, 28), now: now, calendar: utc) == "Nov 28th")
        #expect(Slackish.dayLabel(at(2025, 1, 3), now: now, calendar: utc) == "Jan 3rd, 2025")
    }

    @Test func separatorsOnDayChange() {
        let t = [at(2026, 11, 28, 9), at(2026, 11, 28, 10), at(2026, 12, 2, 8), at(2026, 12, 2, 9)].map(\.timeIntervalSince1970)
        #expect(Slackish.daySeparators(t, now: now, calendar: utc) == [0: "Nov 28th", 2: "Today"])
    }

    @Test func separatorsAcceptMillisAndSkipZero() {
        let t = [0, at(2026, 12, 1).timeIntervalSince1970 * 1000, at(2026, 12, 1, 13).timeIntervalSince1970]
        #expect(Slackish.daySeparators(t, now: now, calendar: utc) == [1: "Yesterday"])
    }

    @Test func continuation() {
        let a = at(2026, 12, 2, 9).timeIntervalSince1970
        #expect(Slackish.continues(prevAuthor: "kiwi", prevAt: a, author: "kiwi", at: a + 120, calendar: utc))
        #expect(!Slackish.continues(prevAuthor: "kiwi", prevAt: a, author: "kiwi", at: a + 600, calendar: utc))
        #expect(!Slackish.continues(prevAuthor: "rbi", prevAt: a, author: "kiwi", at: a + 10, calendar: utc))
        #expect(!Slackish.continues(prevAuthor: nil, prevAt: 0, author: "kiwi", at: a, calendar: utc))
        let late = at(2026, 12, 1, 23, 59).timeIntervalSince1970
        #expect(!Slackish.continues(prevAuthor: "kiwi", prevAt: late, author: "kiwi", at: late + 120, calendar: utc))
    }

    @Test func shortStamp() {
        #expect(Slackish.shortStamp(at(2026, 12, 2, 7, 41).timeIntervalSince1970, now: now, calendar: utc) == "7:41 AM")
        #expect(Slackish.shortStamp(at(2026, 11, 28).timeIntervalSince1970, now: now, calendar: utc) == "Nov 28th")
        #expect(Slackish.shortStamp(0, now: now, calendar: utc) == "")
        #expect(Slackish.clock(at(2025, 3, 1, 19, 5).timeIntervalSince1970, calendar: utc) == "7:05 PM")
    }
}

@Suite("Waiting for a reply")
struct AwaitedReplyTests {
    let now = at(2026, 12, 2, 15)
    var t: Double { now.timeIntervalSince1970 - 30 }
    let agents = ["kiwi", "rbi", "lumo"]

    @Test func dmWaitsOnTheAgent() {
        #expect(Slackish.awaitedReply(lastAuthor: "santhosh", lastBody: "hi", lastAt: t, me: "santhosh", dmWith: "rbi", agents: agents, now: now) == "rbi")
    }

    @Test func channelWaitsOnTheMentionedAgent() {
        #expect(Slackish.awaitedReply(lastAuthor: "santhosh", lastBody: "can you check, @Kiwi?", lastAt: t, me: "santhosh", dmWith: nil, agents: agents, now: now) == "kiwi")
        #expect(Slackish.awaitedReply(lastAuthor: "santhosh", lastBody: "mail a@kiwi", lastAt: t, me: "santhosh", dmWith: nil, agents: agents, now: now) == nil)
        #expect(Slackish.awaitedReply(lastAuthor: "santhosh", lastBody: "@nobody hi", lastAt: t, me: "santhosh", dmWith: nil, agents: agents, now: now) == nil)
    }

    @Test func noWaitWhenTheyAnsweredOrItIsOld() {
        #expect(Slackish.awaitedReply(lastAuthor: "rbi", lastBody: "done", lastAt: t, me: "santhosh", dmWith: "rbi", agents: agents, now: now) == nil)
        #expect(Slackish.awaitedReply(lastAuthor: "santhosh", lastBody: "hi", lastAt: t - 3600, me: "santhosh", dmWith: "rbi", agents: agents, now: now) == nil)
        #expect(Slackish.awaitedReply(lastAuthor: nil, lastBody: "", lastAt: 0, me: "santhosh", dmWith: "rbi", agents: agents, now: now) == nil)
        #expect(Slackish.awaitedReply(lastAuthor: "santhosh", lastBody: "/clear", lastAt: t, me: "santhosh", dmWith: "rbi", agents: agents, now: now) == nil)
    }
}

@Suite("Labels")
struct LabelTests {
    @Test func channelSubtitle() {
        #expect(Slackish.channelSubtitle(members: 1, tabs: 2) == "1 member • 2 tabs")
        #expect(Slackish.channelSubtitle(members: 3, tabs: 1) == "3 members • 1 tab")
        #expect(Slackish.replies(1) == "1 reply")
        #expect(Slackish.replies(4) == "4 replies")
    }
}

@Suite("Activity")
struct ActivityTests {
    func item(_ ch: String, dm: Bool = false, unread: Bool = false, id: Int, author: String, body: String = "hi", at: Double, replies: Int = 0) -> Slackish.Item {
        Slackish.Item(channelID: ch.hashValue, channelName: ch, dm: dm, unread: unread, messageID: id, author: author, body: body, at: at, replies: replies)
    }

    var items: [Slackish.Item] {
        [item("general", id: 1, author: "santhosh", at: 1),
         item("general", id: 2, author: "kiwi", body: "done @santhosh", at: 5),
         item("dm-rbi", dm: true, unread: true, id: 3, author: "rbi", at: 3),
         item("lumo", id: 4, author: "pr", at: 4, replies: 2),
         item("lumo", id: 5, author: "build", body: "@here deploy", at: 2)]
    }

    @Test func excludesMeAndSortsNewest() {
        let r = Slackish.activity(items, filter: .all, me: "santhosh", unreadsOnly: false)
        #expect(r.map(\.messageID) == [2, 4, 3, 5])
    }

    @Test(arguments: [(Slackish.ActivityFilter.dms, [3]), (.mentions, [2, 5]), (.threads, [4])])
    func chips(_ f: Slackish.ActivityFilter, _ ids: [Int]) {
        #expect(Slackish.activity(items, filter: f, me: "santhosh", unreadsOnly: false).map(\.messageID) == ids)
    }

    @Test func unreadsPill() {
        #expect(Slackish.activity(items, filter: .all, me: "Santhosh", unreadsOnly: true).map(\.messageID) == [3])
    }

    @Test func titlesAndSubtitles() {
        let dmThread = item("dm-claude", dm: true, id: 9, author: "claude", at: 1, replies: 1)
        #expect(Slackish.activityTitle(dmThread, me: "santhosh") == "claude and you")
        #expect(Slackish.activitySubtitle(dmThread, me: "santhosh") == "Thread in Direct Message")
        #expect(Slackish.activityTitle(items[1], me: "santhosh") == "#general")
        #expect(Slackish.activitySubtitle(items[1], me: "santhosh") == "Mention in #general")
        #expect(Slackish.activitySubtitle(items[2], me: "santhosh") == "Direct Message")
        #expect(Slackish.activitySubtitle(items[3], me: "santhosh") == "Thread in #lumo")
    }

    @Test func latestPerConversation() {
        let l = Slackish.latest(items)
        #expect(l["general".hashValue]?.messageID == 2)
        #expect(l["lumo".hashValue]?.messageID == 4)
        #expect(l.count == 3)
    }
}

@Suite("Search")
struct SearchTests {
    @Test func matching() {
        #expect(Slackish.matches("", "anything"))
        #expect(Slackish.matches("rbi rel", "rbi-release", "topic"))
        #expect(Slackish.matches("CAFE", "café menu"))
        #expect(!Slackish.matches("kiwi zz", "kiwi"))
    }

    @Test func recents() {
        var r: [String] = []
        r = Slackish.pushRecent(r, "kiwi")
        r = Slackish.pushRecent(r, "rbi")
        r = Slackish.pushRecent(r, "KIWI")
        r = Slackish.pushRecent(r, "   ")
        #expect(r == ["KIWI", "rbi"])
        let many = (0..<20).reduce([String]()) { Slackish.pushRecent($0, "q\($1)", limit: 8) }
        #expect(many.count == 8 && many.first == "q19")
    }

    @Test func voiceBodyRejectsSilence() {
        #expect(Slackish.voiceBody("") == nil)
        #expect(Slackish.voiceBody("  \n ") == nil)
        #expect(Slackish.voiceBody("  hello kiwi  ") == "hello kiwi")
    }

    @Test func voiceAgentTargetsKiwiDM() {
        #expect(Slackish.voiceAgent == "kiwi")
        #expect(Slackish.title(name: "dm-\(Slackish.voiceAgent)", dm: true) == "kiwi")
    }

    @Test func sidebarAgentsKeepKiwiFirstAndPinsApart() {
        let all = ["zed", "kiwi", "ana", "bo"]
        let plain = Slackish.sidebarAgents(all, pinned: [])
        #expect(plain.pinned.isEmpty)
        #expect(plain.rest == ["kiwi", "zed", "ana", "bo"])
        let pinned = Slackish.sidebarAgents(all, pinned: ["bo", "zed", "ghost"])
        #expect(pinned.pinned == ["zed", "bo"])
        #expect(pinned.rest == ["kiwi", "ana"])
        #expect(Slackish.sidebarAgents(all, pinned: ["kiwi"]).rest == ["kiwi", "zed", "ana", "bo"])
        #expect(Slackish.sidebarAgents(["ana"], pinned: []).rest == ["ana"])
    }

    /// How a task is announced: task + id + title first, then detail, then how to read and close it.
    @Test func startBodyNamesTheTaskAndRejectsBlank() {
        let how = "Dash task #7 — read it with `dash show 7`, post progress with `dash comment 7 \"...\"`, and when it is done run `dash archive 7 -c \"done: <what and where>\"`."
        #expect(Slackish.startBody(title: "", detail: "notes", id: 7) == nil)
        #expect(Slackish.startBody(title: "  ", detail: "", id: 7) == nil)
        #expect(Slackish.startBody(title: "Ship it", detail: "", id: 7) == "Task #7: Ship it\n\(how)")
        #expect(Slackish.startBody(title: "Ship it", detail: "  ", id: 7) == "Task #7: Ship it\n\(how)")
        #expect(Slackish.startBody(title: "Ship it", detail: "notes here", id: 7) == "Task #7: Ship it\nnotes here\n\(how)")
        #expect(Slackish.startBody(title: "  Ship it  ", detail: "", id: 7) == "Task #7: Ship it\n\(how)")
        #expect(Slackish.startBody(title: "A \"quoted\" title", detail: "", id: 12)
                == "Task #12: A \"quoted\" title\nDash task #12 — read it with `dash show 12`, post progress with `dash comment 12 \"...\"`, and when it is done run `dash archive 12 -c \"done: <what and where>\"`.")
    }
}
