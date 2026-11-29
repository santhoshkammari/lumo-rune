import SwiftUI

struct ChannelsView: View {
    @Environment(AppModel.self) private var model
    @State private var channels: [Channel] = []
    @State private var error: String?
    @State private var newChannel = false
    @State private var newName = ""

    var body: some View {
        NavigationStack {
            List {
                if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
                Section("Channels") {
                    ForEach(channels.filter { !$0.dm }) { channel in
                        NavigationLink(value: channel) { ChannelRow(channel: channel) }
                    }
                }
                Section("Direct messages") {
                    ForEach(channels.filter(\.dm)) { channel in
                        NavigationLink(value: channel) { ChannelRow(channel: channel) }
                    }
                }
            }
            .listStyle(.insetGrouped)
            .navigationTitle("Lumo")
            .navigationDestination(for: Channel.self) { ChannelView(channel: $0) }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("New channel", systemImage: "plus") { newChannel = true }
                }
            }
            .alert("New channel", isPresented: $newChannel) {
                TextField("name", text: $newName).textInputAutocapitalization(.never)
                Button("Create") { Task { await create() } }
                Button("Cancel", role: .cancel) {}
            }
            .refreshable { await load() }
            .task {
                while !Task.isCancelled {
                    await load()
                    try? await Task.sleep(for: .seconds(8))
                }
            }
        }
    }

    private func load() async {
        guard model.connected else { return }
        do {
            channels = try await model.lumo.get("/api/channels")
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func create() async {
        let name = newName.trimmingCharacters(in: .whitespaces)
        newName = ""
        guard !name.isEmpty else { return }
        do {
            let _: Done = try await model.lumo.post("/api/channels", ["name": name])
            await load()
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct ChannelRow: View {
    let channel: Channel

    var body: some View {
        HStack(spacing: 10) {
            if channel.dm {
                Avatar(name: channel.title, size: 26)
            } else {
                Image(systemName: "number")
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .frame(width: 26)
            }
            Text(channel.title)
                .fontWeight(channel.unread > 0 ? .bold : .regular)
            Spacer()
            if channel.unread > 0 {
                Text("\(channel.unread)")
                    .font(.caption2.weight(.bold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 7).padding(.vertical, 2)
                    .background(Theme.accent, in: Capsule())
            }
        }
    }
}

struct ChannelView: View {
    @Environment(AppModel.self) private var model
    let channel: Channel

    var body: some View {
        let lumo = model.lumo
        ConversationView(
            placeholder: channel.dm ? "Message \(channel.title)" : "Message #\(channel.name)  ·  @ an agent",
            load: {
                let list: [BoardMessage] = try await lumo.get("/api/channels/\(channel.id)/messages")
                return list.map { ChatLine(id: "\($0.id)", author: $0.author, body: $0.body, at: $0.at, detail: $0.replies > 0 ? "\($0.replies) replies" : "") }
            },
            send: { text in
                let _: Done = try await lumo.post("/api/channels/\(channel.id)/messages", ["body": text])
            }
        ) {
            if !channel.topic.isEmpty {
                Text(channel.topic)
                    .font(.footnote).foregroundStyle(.secondary)
                    .padding(.horizontal).padding(.top, 8)
            }
        }
        .navigationTitle(channel.dm ? channel.title : "#\(channel.name)")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            Menu("More", systemImage: "ellipsis") {
                Button("Clear channel", systemImage: "trash", role: .destructive) {
                    Task { try? await lumo.run("/api/channels/\(channel.id)/clear") }
                }
            }
        }
    }
}
