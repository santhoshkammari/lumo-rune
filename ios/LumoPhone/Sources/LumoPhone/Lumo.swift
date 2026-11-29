import Foundation

struct Channel: Decodable, Identifiable, Hashable {
    let id: Int
    let name: String
    let topic: String
    let dm: Bool
    let unread: Int
}

struct Message: Decodable, Identifiable {
    let id: Int
    let author: String
    let body: String
    let at: Double
}

struct LumoError: LocalizedError {
    let errorDescription: String?
}

/// Talks to `lumo serve` on the laptop: `GET /api/channels`, `GET`/`POST /api/channels/<id>/messages`.
struct Lumo {
    let server: String
    let token: String

    func channels() async throws -> [Channel] {
        try await request("GET", "/api/channels")
    }

    func messages(_ channel: Int) async throws -> [Message] {
        try await request("GET", "/api/channels/\(channel)/messages")
    }

    func send(_ channel: Int, _ body: String) async throws {
        struct Posted: Decodable { let id: Int }
        let _: Posted = try await request("POST", "/api/channels/\(channel)/messages", body: ["body": body])
    }

    private func request<T: Decodable>(_ method: String, _ path: String, body: [String: String]? = nil) async throws -> T {
        guard let url = URL(string: server.trimmingCharacters(in: .whitespaces) + path) else {
            throw LumoError(errorDescription: "Bad server address")
        }
        var req = URLRequest(url: url, timeoutInterval: 10)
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
