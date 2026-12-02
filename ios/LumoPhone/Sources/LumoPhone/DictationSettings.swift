import AVFAudio
import Speech
import SwiftUI

/// Preferences › Dictation: the composer's mic, its language, and the speech model, which lives in
/// iOS's shared store (an app like Hex that installed it already means nothing to download).
struct DictationSettings: View {
    @AppStorage(DictationModel.enabledKey) private var enabled = true
    @AppStorage(DictationModel.localeKey) private var localeID = ""
    @AppStorage(DictationModel.autoDownloadKey) private var autoDownload = true
    @AppStorage(DictationModel.previewKey) private var preview = true
    @State private var languages: [Locale] = []
    @State private var resolved: Locale?
    @State private var status: AssetInventory.Status?
    @State private var downloading: Double?
    @State private var error: String?
    @State private var mic = AVAudioApplication.shared.recordPermission

    var body: some View {
        Form {
            Section {
                Toggle("Microphone in the message box", isOn: $enabled)
            } footer: {
                Text("A mic left of Send in every channel, DM and agent chat. Tap it, speak, and tap ✓ to put the words in the box. Audio is transcribed on this iPhone and never leaves it.")
            }
            if enabled {
                if mic == .denied {
                    Section {
                        Button("Microphone access is off for Lumo. Open Settings") {
                            if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                        }
                    }
                }
                Section("Language") {
                    Picker("Dictation language", selection: $localeID) {
                        Text("Phone language").tag("")
                        ForEach(languages, id: \.identifier) { l in
                            Text(DictationModel.name(l)).tag(l.identifier)
                        }
                    }
                }
                Section {
                    LabeledContent("Speech model", value: statusText)
                    if let downloading {
                        ProgressView(value: downloading)
                    } else if status == .supported, let resolved {
                        Button("Download \(DictationModel.name(resolved))") { Task { await download(resolved) } }
                    }
                    Toggle("Download automatically when needed", isOn: $autoDownload)
                    if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                } header: {
                    Text("Speech model")
                } footer: {
                    Text("iOS keeps one copy of each speech model for all apps. If Hex (or another dictation app) already installed this language, Lumo uses that same copy, so nothing is downloaded twice.")
                }
                Section {
                    Toggle("Show words while speaking", isOn: $preview)
                }
            }
        }
        .navigationTitle("Dictation")
        .navigationBarTitleDisplayMode(.inline)
        .task { languages = await DictationModel.supported() }
        .task(id: localeID) { await refresh() }
        .onAppear { mic = AVAudioApplication.shared.recordPermission }
    }

    private var statusText: String {
        if downloading != nil { return "Downloading…" }
        guard let status else { return resolved == nil && !languages.isEmpty ? "Not available" : "Checking…" }
        switch status {
        case .installed: return "Installed (shared)"
        case .downloading: return "Downloading…"
        case .supported: return "Not installed"
        case .unsupported: return "Not available"
        @unknown default: return "Unknown"
        }
    }

    private func refresh() async {
        error = nil
        resolved = await DictationModel.locale(localeID)
        status = if let resolved { await DictationModel.status(resolved) } else { .unsupported }
    }

    private func download(_ locale: Locale) async {
        downloading = 0
        defer { downloading = nil }
        do {
            try await DictationModel.download(locale) { downloading = $0 }
        } catch {
            self.error = error.localizedDescription
        }
        await refresh()
    }
}
