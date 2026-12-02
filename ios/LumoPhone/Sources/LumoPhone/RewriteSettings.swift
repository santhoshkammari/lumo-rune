import SwiftUI

/// `GET/POST /api/settings/rewrite`: what the ✨ button in the message box runs on.
struct RewriteConfig: Decodable, Sendable, Equatable {
    var enabled: Bool
    var member: String
    var model: String
    var agent: String
    var prompt: String
    let defaultPrompt: String
}

/// Preferences › Rewrite: turn the ✨ button on or off and choose who rewrites, on which model,
/// with which prompt. Saved on the laptop, so every phone and channel uses the same settings.
struct RewriteSettingsView: View {
    @Environment(AppModel.self) private var model
    @AppStorage(RewriteSettingsView.enabledKey) private var enabledCache = true
    static let enabledKey = "rewrite.enabled"

    @State private var config: RewriteConfig?
    @State private var saved: RewriteConfig?
    @State private var catalog: Catalog?
    @State private var error: String?
    @State private var saving = false

    var body: some View {
        Form {
            if let binding = Binding($config) {
                content(binding)
            } else if let error {
                ErrorPill(text: error).listRowBackground(Color.clear)
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }
        }
        .navigationTitle("Rewrite")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                Button("Save", systemImage: "checkmark") { Task { await save() } }
                    .disabled(config == nil || config == saved || saving)
            }
        }
        .task { await load() }
    }

    @ViewBuilder private func content(_ c: Binding<RewriteConfig>) -> some View {
        Section {
            Toggle("Rewrite button in the message box", isOn: c.enabled)
        } footer: {
            Text("✨ next to the message box suggests a cleaner version of your draft. It never sends; tap the suggestion to use it.")
        }
        if c.wrappedValue.enabled {
            Section {
                Picker("Agent", selection: c.member) {
                    Text("The agent you're writing to").tag("")
                    ForEach(model.agents, id: \.handle) { m in
                        Text(m.display.isEmpty ? m.handle : m.display).tag(m.handle)
                    }
                }
                NavigationLink {
                    ModelPicker(catalog: catalog, selection: c.model)
                } label: {
                    LabeledContent("Model") {
                        Text(modelName(c.wrappedValue.model)).lineLimit(1)
                    }
                }
                if !c.wrappedValue.model.isEmpty {
                    Button("Use the agent's own model") { c.wrappedValue.model = "" }
                }
                Picker("OpenCode agent", selection: c.agent) {
                    Text("The agent's own").tag("")
                    ForEach(catalog?.agents ?? [], id: \.id) { Text($0.name.capitalized).tag($0.id) }
                }
            } header: {
                Text("Runs on")
            } footer: {
                Text("Pick a fast, cheap model here; rewrites are short. Empty choices follow the agent's own settings.")
            }
            Section {
                TextEditor(text: Binding(
                    get: { c.wrappedValue.prompt.isEmpty ? c.wrappedValue.defaultPrompt : c.wrappedValue.prompt },
                    set: { c.wrappedValue.prompt = $0 == c.wrappedValue.defaultPrompt ? "" : $0 }
                ))
                .font(.callout.monospaced())
                .frame(minHeight: 260)
                if !c.wrappedValue.prompt.isEmpty {
                    Button("Reset to the default prompt", role: .destructive) { c.wrappedValue.prompt = "" }
                }
            } header: {
                Text(c.wrappedValue.prompt.isEmpty ? "Prompt (default)" : "Prompt (custom)")
            } footer: {
                Text("Your draft is added after the prompt as `Text: \"…\"`. The model must answer with JSON: {\"text\": \"…\"}.")
            }
        }
        if let error { ErrorPill(text: error).listRowBackground(Color.clear) }
    }

    private func modelName(_ id: String) -> String {
        if id.isEmpty { return "The agent's own" }
        return catalog?.models.first { $0.id == id }?.name ?? id
    }

    private func load() async {
        do {
            let c: RewriteConfig = try await model.lumo.get("/api/settings/rewrite")
            config = c
            saved = c
            enabledCache = c.enabled
        } catch {
            self.error = error.localizedDescription
        }
        catalog = try? await model.lumo.get("/api/catalog")
    }

    private func save() async {
        guard let c = config else { return }
        saving = true
        defer { saving = false }
        do {
            let out: RewriteConfig = try await model.lumo.post("/api/settings/rewrite", [
                "enabled": c.enabled ? "true" : "false", "member": c.member, "model": c.model,
                "agent": c.agent, "prompt": c.prompt,
            ])
            config = out
            saved = out
            enabledCache = out.enabled
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }
}
