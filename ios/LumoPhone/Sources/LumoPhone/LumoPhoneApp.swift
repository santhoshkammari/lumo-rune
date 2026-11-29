import SwiftUI

@main
struct LumoPhoneApp: App {
    var body: some Scene {
        WindowGroup {
            ChannelsView()
        }
    }
}

struct ChannelsView: View {
    @AppStorage("server") private var server = "http://192.168.1.52:7744"
    @AppStorage("token") private var token = ""
    @State private var channels: [Channel] = []
    @State private var error: String?
    @State private var showSettings = false

    var body: some View {
        NavigationStack {
            List {
                if let error {
                    Text(error).foregroundStyle(.red)
                }
                ForEach(channels) { channel in
                    NavigationLink(value: channel) {
                        HStack {
                            Text(channel.dm ? "@" + channel.name.replacingOccurrences(of: "dm-", with: "") : "#" + channel.name)
                            Spacer()
                            if channel.unread > 0 {
                                Text("\(channel.unread)").font(.caption).padding(4).background(.blue, in: Capsule()).foregroundStyle(.white)
                            }
                        }
                    }
                }
            }
            .navigationTitle("Lumo")
            .navigationDestination(for: Channel.self) { ChannelView(channel: $0, lumo: lumo) }
            .toolbar {
                Button("Settings", systemImage: "gear") { showSettings = true }
            }
            .refreshable { await load() }
            .task { await load() }
            .sheet(isPresented: $showSettings, onDismiss: { Task { await load() } }) {
                SettingsView(server: $server, token: $token)
            }
        }
    }

    private var lumo: Lumo { Lumo(server: server, token: token) }

    private func load() async {
        if token.isEmpty {
            showSettings = true
            return
        }
        do {
            channels = try await lumo.channels()
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}

struct SettingsView: View {
    @Binding var server: String
    @Binding var token: String
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Section("Laptop") {
                    TextField("http://192.168.1.52:7744", text: $server)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                    TextField("Token from lumo serve", text: $token)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                }
            }
            .navigationTitle("Connect")
            .toolbar { Button("Done") { dismiss() } }
        }
    }
}

struct ChannelView: View {
    let channel: Channel
    let lumo: Lumo
    @State private var messages: [Message] = []
    @State private var draft = ""
    @State private var error: String?

    var body: some View {
        VStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 12) {
                        ForEach(messages) { message in
                            VStack(alignment: .leading, spacing: 2) {
                                Text(message.author).font(.caption.bold()).foregroundStyle(.secondary)
                                Text(LocalizedStringKey(message.body)).textSelection(.enabled)
                            }
                            .id(message.id)
                        }
                    }
                    .padding()
                }
                .onChange(of: messages.last?.id) { _, last in
                    if let last { proxy.scrollTo(last, anchor: .bottom) }
                }
            }
            if let error {
                Text(error).font(.caption).foregroundStyle(.red).padding(.horizontal)
            }
            HStack {
                TextField("Message #\(channel.name)", text: $draft, axis: .vertical)
                    .textFieldStyle(.roundedBorder)
                    .lineLimit(1...5)
                Button("Send") { Task { await send() } }
                    .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .padding()
        }
        .navigationTitle(channel.name)
        .navigationBarTitleDisplayMode(.inline)
        .task {
            while !Task.isCancelled {
                await load()
                try? await Task.sleep(for: .seconds(3))
            }
        }
    }

    private func load() async {
        do {
            messages = try await lumo.messages(channel.id)
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    private func send() async {
        let body = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft = ""
        do {
            try await lumo.send(channel.id, body)
            await load()
        } catch {
            draft = body
            self.error = error.localizedDescription
        }
    }
}
