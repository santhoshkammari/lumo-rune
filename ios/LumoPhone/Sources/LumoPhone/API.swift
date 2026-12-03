import Foundation

struct LumoError: LocalizedError {
    let errorDescription: String?
}

/// Talks to `lumo serve` on the laptop. Every value goes up as a string; the server reads
/// query parameters and JSON bodies the same way.
struct Lumo: Sendable {
    let server: String
    let token: String

    func get<T: Decodable & Sendable>(_ path: String, _ query: [String: String] = [:]) async throws -> T {
        try await request("GET", path, query: query, body: nil)
    }

    func post<T: Decodable & Sendable>(_ path: String, _ body: [String: String] = [:]) async throws -> T {
        try await request("POST", path, query: [:], body: body)
    }

    func run(_ path: String, _ body: [String: String] = [:]) async throws {
        let _: Done = try await post(path, body)
    }

    private func request<T: Decodable & Sendable>(_ method: String, _ path: String, query: [String: String], body: [String: String]?) async throws -> T {
        guard var parts = URLComponents(string: server.trimmingCharacters(in: .whitespaces) + path) else {
            throw LumoError(errorDescription: "Bad server address")
        }
        if !query.isEmpty {
            parts.queryItems = query.sorted { $0.key < $1.key }.map { URLQueryItem(name: $0.key, value: $0.value) }
        }
        guard let url = parts.url else { throw LumoError(errorDescription: "Bad server address") }
        var req = URLRequest(url: url, timeoutInterval: 90)
        req.httpMethod = method
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        if let body {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try JSONEncoder().encode(body)
        }
        let (data, response) = try await URLSession.shared.data(for: req)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        guard status == 200 else {
            let message = (try? JSONDecoder().decode([String: String].self, from: data))?["error"] ?? "HTTP \(status)"
            throw LumoError(errorDescription: message)
        }
        return try JSONDecoder().decode(T.self, from: data)
    }
}

/// Any JSON reply whose content we don't need.
struct Done: Decodable, Sendable {}

// MARK: Board

struct Channel: Decodable, Identifiable, Hashable, Sendable {
    let id: Int
    let name: String
    let topic: String
    let dm: Bool
    let unread: Int
    var working = false

    init(id: Int, name: String, topic: String, dm: Bool, unread: Int, working: Bool = false) {
        self.id = id
        self.name = name
        self.topic = topic
        self.dm = dm
        self.unread = unread
        self.working = working
    }

    enum CodingKeys: String, CodingKey { case id, name, topic, dm, unread, working }
    init(from c: Decoder) throws {
        let c = try c.container(keyedBy: CodingKeys.self)
        id = try c.decode(Int.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        topic = try c.decode(String.self, forKey: .topic)
        dm = try c.decode(Bool.self, forKey: .dm)
        unread = try c.decode(Int.self, forKey: .unread)
        working = try c.decodeIfPresent(Bool.self, forKey: .working) ?? false
    }

    var title: String { dm ? String(name.dropFirst(3)) : name }
}

struct BoardMessage: Decodable, Identifiable, Equatable, Sendable {
    let id: Int
    let author: String
    let body: String
    let at: Double
    let replies: Int
}

struct Member: Decodable, Identifiable, Equatable, Sendable {
    let handle: String
    let kind: String
    let display: String
    let persona: String
    let model: String
    let directory: String
    var agent = ""
    var effort = ""

    var id: String { handle }

    enum CodingKeys: String, CodingKey { case handle, kind, display, persona, model, directory, agent, effort }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        handle = try c.decode(String.self, forKey: .handle)
        kind = try c.decode(String.self, forKey: .kind)
        display = try c.decode(String.self, forKey: .display)
        persona = try c.decode(String.self, forKey: .persona)
        model = try c.decode(String.self, forKey: .model)
        directory = try c.decode(String.self, forKey: .directory)
        agent = try c.decodeIfPresent(String.self, forKey: .agent) ?? ""
        effort = try c.decodeIfPresent(String.self, forKey: .effort) ?? ""
    }
}

/// What an agent can run as, from OpenCode.
struct Catalog: Decodable, Sendable {
    struct Agent: Decodable, Identifiable, Sendable { let id: String; let name: String }
    struct Model: Decodable, Identifiable, Sendable { let id: String; let name: String; let provider: String; let efforts: [String] }
    let agents: [Agent]
    let models: [Model]
}

struct Note: Decodable, Sendable {
    let author: String
    let body: String
    let at: Double?
}

// MARK: Code

struct Repo: Decodable, Identifiable, Hashable, Sendable {
    let path: String
    let name: String

    var id: String { path }
}

struct Worktree: Decodable, Identifiable, Hashable, Sendable {
    let path: String
    let branch: String?
    let head: String
    let dirty: Int

    var id: String { path }
    var label: String { branch ?? String(head.prefix(8)) }
}

struct Change: Decodable, Identifiable, Hashable, Sendable {
    let path: String
    let staged: Bool
    let unstaged: Bool
    let code: String

    var id: String { path }
}

/// One commit, as `/api/commits` lists it.
struct Commit: Decodable, Identifiable, Hashable, Sendable {
    let sha: String
    let subject: String
    let author: String
    let when: String

    var id: String { sha }
}

struct Patch: Decodable, Sendable {
    let patch: String
    let stat: String?
}

struct Output: Decodable, Sendable {
    let output: String
}

struct LocalPR: Decodable, Identifiable, Hashable, Sendable {
    let id: Int
    let status: String
    let source: String
    let target: String
    let title: String
}

struct GitHubItem: Decodable, Identifiable, Hashable, Sendable {
    let number: Int
    let title: String
    let state: String
    let author: String
    let body: String
    let url: String
    let head: String
    let base: String

    var id: Int { number }
}

struct GitHubSync: Decodable, Sendable {
    let github: String?
    let prs: [GitHubItem]
    let issues: [GitHubItem]
    let error: String?
}

// MARK: Agents

struct Session: Decodable, Identifiable, Hashable, Sendable {
    let id: String
    let title: String
    let directory: String
    let updated: Double
    let status: String
    let model: String
    let agent: String
}

struct ToolCall: Decodable, Sendable {
    let name: String
    let title: String
    let status: String
}

struct SessionMessage: Decodable, Identifiable, Sendable {
    let id: String
    let role: String
    let text: String
    let tools: [ToolCall]
}

struct Transcript: Decodable, Sendable {
    let messages: [SessionMessage]
    let working: Bool
}

// MARK: Home

struct DashTask: Decodable, Identifiable, Sendable {
    let id: Int
    let group: String
    let title: String
    let body: String
    let kind: String
    let tags: String
    let updated: String

    var tagList: [String] { tags.split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty } }
}

struct Skill: Decodable, Identifiable, Sendable {
    let name: String
    let description: String
    let workflow: Bool

    var id: String { name }
}

struct UsageWindow: Decodable, Sendable {
    let name: String
    let used: Double
    let reset: Double
}

struct Usage: Decodable, Identifiable, Sendable {
    let provider: String
    let plan: String
    let error: String
    let windows: [UsageWindow]

    var id: String { provider }
}

struct ModelUse: Decodable, Identifiable, Sendable {
    let model: String
    let tokens: Int
    let calls: Int

    var id: String { model }
}

struct Fuel: Decodable, Sendable {
    let hours: Int
    let tokens: Int
    let output: Int
    let calls: Int
    let cost: Double
    let sessions: Int
    let prompts: Int
    let models: [ModelUse]
    let perHour: [Int]
}

struct OpenedDM: Decodable, Sendable {
    let id: Int
}
