import AVFAudio
import CoreMedia
import Foundation
import Speech

/// On-device dictation for the composer's mic, the way Hex dictates on iPhone
/// (github.com/anomalyco/hex, MIT): the microphone feeds Apple's `SpeechAnalyzer` live, its
/// volatile results show as you speak, and ✓ finalizes and hands back the text. Audio never
/// leaves the phone and nothing is written to disk.
@MainActor @Observable
final class Dictation {
    enum Phase: Equatable {
        case idle
        /// Mic permission, the speech model (downloaded once) and the analyzer getting ready.
        case starting
        case recording
        /// ✓ tapped: the last words are being finalized.
        case finishing
        case failed(String)
    }

    private(set) var phase: Phase = .idle
    /// Settled words plus the tentative tail, for the live preview.
    private(set) var live = ""
    /// Recent loudness, 0...1 after auto-levelling, oldest first: one entry per wave column.
    private(set) var history: [Float] = Array(repeating: 0, count: Dictation.columns)

    static let columns = 44

    var active: Bool { phase != .idle }

    private var settled = ""
    private var volatile = ""
    private var engine: AVAudioEngine?
    private var feeder: Feeder?
    private var analyzer: SpeechAnalyzer?
    private var reading: Task<Void, Never>?
    private var autoLevel = AutoLevel()
    private var lastLevel = Date.distantPast
    /// Bumped by every start and cancel, so a stale start can't touch a newer session.
    private var generation = 0

    func start() async {
        guard phase == .idle || phase.isFailure else { return }
        generation += 1
        let gen = generation
        reset()
        phase = .starting
        do {
            guard await AVAudioApplication.requestRecordPermission() else {
                throw Failure("Microphone access is off. Turn it on in Settings › Lumo.")
            }
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.playAndRecord, mode: .spokenAudio, options: [.duckOthers, .defaultToSpeaker, .allowBluetoothHFP])
            try session.setActive(true)

            // Start listening at once; audio waits in the feeder while the analyzer gets ready.
            let engine = AVAudioEngine()
            let input = engine.inputNode
            let format = input.outputFormat(forBus: 0)
            guard format.sampleRate > 0 else { throw Failure("No microphone available.") }
            let feeder = Feeder(input: format) { [weak self] db in
                Task { @MainActor in self?.heard(db, gen: gen) }
            }
            feeder.install(on: input)
            engine.prepare()
            try engine.start()
            self.engine = engine
            self.feeder = feeder

            guard let locale = await DictationModel.locale() else {
                throw Failure("Dictation isn't available for this language.")
            }
            let transcriber = DictationModel.transcriber(locale)
            // The model is iOS's shared copy (the one Hex uses too): only a missing one downloads,
            // and only when Preferences › Dictation allows it.
            if await AssetInventory.status(forModules: [transcriber]) != .installed {
                guard DictationModel.autoDownload else {
                    throw Failure("The speech model isn't on this iPhone yet. Download it in Preferences › Dictation.")
                }
                if let install = try await AssetInventory.assetInstallationRequest(supporting: [transcriber]) {
                    try await install.downloadAndInstall()
                }
            }
            guard let best = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber]) else {
                throw Failure("Dictation can't read this microphone.")
            }
            let analyzer = SpeechAnalyzer(modules: [transcriber],
                                          options: SpeechAnalyzer.Options(priority: .userInitiated, modelRetention: .lingering))
            try await analyzer.prepareToAnalyze(in: best)
            guard gen == generation else { await analyzer.cancelAndFinishNow(); return }
            self.analyzer = analyzer
            reading = Task { [weak self] in
                do {
                    for try await result in transcriber.results {
                        self?.receive(String(result.text.characters), isFinal: result.isFinal)
                    }
                } catch {}
            }
            try await analyzer.start(inputSequence: feeder.stream)
            guard gen == generation else { return }
            feeder.ready(for: best)
            if phase == .starting { phase = .recording }
        } catch {
            guard gen == generation else { return }
            fail((error as? Failure)?.message ?? "Dictation failed: \(error.localizedDescription)")
        }
    }

    /// Stops listening, finalizes the last words and returns everything said ("" if nothing).
    func finish() async -> String {
        guard phase == .recording || phase == .starting else { return "" }
        let gen = generation
        phase = .finishing
        stopAudio()
        if let analyzer {
            try? await analyzer.finalizeAndFinishThroughEndOfInput()
        }
        await reading?.value
        guard gen == generation else { return "" }
        let text = (settled + volatile).trimmingCharacters(in: .whitespacesAndNewlines)
        reset()
        phase = .idle
        return text
    }

    /// Drops the recording: nothing is transcribed or kept.
    func cancel() {
        generation += 1
        stopAudio()
        if let analyzer { Task { await analyzer.cancelAndFinishNow() } }
        reading?.cancel()
        reset()
        phase = .idle
    }

    private func fail(_ message: String) {
        stopAudio()
        if let analyzer { Task { await analyzer.cancelAndFinishNow() } }
        reading?.cancel()
        reset()
        phase = .failed(message)
    }

    private func stopAudio() {
        feeder?.finish()
        if let engine {
            engine.inputNode.removeTap(onBus: 0)
            engine.stop()
        }
        engine = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    private func reset() {
        analyzer = nil
        reading = nil
        feeder = nil
        settled = ""
        volatile = ""
        live = ""
        autoLevel = AutoLevel()
        history = Array(repeating: 0, count: Self.columns)
    }

    private func receive(_ text: String, isFinal: Bool) {
        guard phase == .recording || phase == .starting || phase == .finishing else { return }
        if isFinal {
            settled = Self.join(settled, text)
            volatile = ""
        } else {
            volatile = text
        }
        live = Self.join(settled, volatile).trimmingCharacters(in: .whitespaces)
    }

    /// One loudness reading from the tap; the waves advance about 30 times a second.
    private func heard(_ db: Float, gen: Int) {
        guard gen == generation, phase == .recording || phase == .starting else { return }
        let now = Date()
        let dt = Float(min(0.25, now.timeIntervalSince(lastLevel)))
        guard dt >= 1.0 / 30 else { return }
        lastLevel = now
        let level = autoLevel.step(loudness: db, dt: dt)
        history.removeFirst()
        history.append(level)
    }

    static func join(_ a: String, _ b: String) -> String {
        guard !a.isEmpty, !b.isEmpty else { return a + b }
        if a.last!.isWhitespace || b.first!.isWhitespace { return a + b }
        return a + " " + b
    }

    struct Failure: Error {
        let message: String
        init(_ message: String) { self.message = message }
    }
}

extension Dictation.Phase {
    var isFailure: Bool { if case .failed = self { true } else { false } }
}

/// The settings and the speech model behind dictation. Apple keeps speech models in one
/// system-wide store (`AssetInventory`), shared by every app that uses `SpeechAnalyzer`, Hex
/// included: if Hex already installed a language, Lumo uses that copy and nothing downloads.
enum DictationModel {
    static let enabledKey = "dictation.enabled"
    static let localeKey = "dictation.locale"
    static let autoDownloadKey = "dictation.autoDownload"
    static let previewKey = "dictation.preview"

    static var autoDownload: Bool { UserDefaults.standard.object(forKey: autoDownloadKey) as? Bool ?? true }

    /// The picked language ("" = the phone's), resolved to one the speech model supports.
    static func locale(_ id: String? = nil) async -> Locale? {
        let id = id ?? UserDefaults.standard.string(forKey: localeKey) ?? ""
        let wanted = id.isEmpty ? Locale.current : Locale(identifier: id)
        if let l = await SpeechTranscriber.supportedLocale(equivalentTo: wanted) { return l }
        return id.isEmpty ? await SpeechTranscriber.supportedLocale(equivalentTo: Locale(identifier: "en-US")) : nil
    }

    static func transcriber(_ locale: Locale) -> SpeechTranscriber {
        SpeechTranscriber(locale: locale, transcriptionOptions: [],
                          reportingOptions: [.volatileResults, .fastResults], attributeOptions: [])
    }

    static func status(_ locale: Locale) async -> AssetInventory.Status {
        await AssetInventory.status(forModules: [transcriber(locale)])
    }

    /// Downloads the language's model into iOS's shared store, reporting 0...1.
    static func download(_ locale: Locale, progress: @escaping @MainActor (Double) -> Void) async throws {
        guard let request = try await AssetInventory.assetInstallationRequest(supporting: [transcriber(locale)]) else { return }
        let watch = Task { @MainActor in
            while !Task.isCancelled {
                progress(request.progress.fractionCompleted)
                try? await Task.sleep(for: .milliseconds(200))
            }
        }
        defer { watch.cancel() }
        try await request.downloadAndInstall()
    }

    static func supported() async -> [Locale] {
        await SpeechTranscriber.supportedLocales.sorted { name($0) < name($1) }
    }

    static func name(_ l: Locale) -> String {
        Locale.current.localizedString(forIdentifier: l.identifier) ?? l.identifier
    }
}

/// Hex's auto-level (`DotScopeAutoLevel`): follows the room's noise floor and the speaker's
/// peaks, so quiet and loud voices both fill the waves.
struct AutoLevel {
    var peak: Float = -30
    var room: Float = -55

    mutating func step(loudness: Float, dt: Float, release: Float = 3, noiseFloor: Float = -60) -> Float {
        let db = max(loudness, -120)
        func follow(_ value: inout Float, _ target: Float, _ time: Float) {
            value += (target - value) * (1 - exp(-dt / max(time, 1e-3)))
        }
        follow(&room, db, db < room ? 0.30 : 6.0)
        let lowest = max(room, noiseFloor) + 16
        if db > peak { follow(&peak, db, 0.04) } else { follow(&peak, lowest, release) }
        peak = max(peak, lowest)
        let low = max(max(room, noiseFloor) + 5, peak - 24)
        return min(1, max(0, (db - low) / max(peak - low, 1)))
    }
}

/// Lives on the audio thread: measures each mic buffer's loudness and, once the analyzer's
/// format is known, converts the audio and hands it to the analyzer. Audio that arrives before
/// then waits here (up to 8 s).
final class Feeder: @unchecked Sendable {
    let stream: AsyncStream<AnalyzerInput>
    private let continuation: AsyncStream<AnalyzerInput>.Continuation
    private let inputFormat: AVAudioFormat
    private let loudness: @Sendable (Float) -> Void
    private let lock = NSLock()
    private var target: AVAudioFormat?
    private var converter: AVAudioConverter?
    private var pending: [AVAudioPCMBuffer] = []
    private var pendingFrames: AVAudioFramePosition = 0
    private var fed: AVAudioFramePosition = 0
    private var done = false

    init(input: AVAudioFormat, loudness: @escaping @Sendable (Float) -> Void) {
        inputFormat = input
        self.loudness = loudness
        (stream, continuation) = AsyncStream.makeStream(of: AnalyzerInput.self, bufferingPolicy: .unbounded)
    }

    /// Built outside the main actor: iOS calls the tap on its own audio thread.
    nonisolated func install(on node: AVAudioInputNode) {
        node.installTap(onBus: 0, bufferSize: 1024, format: inputFormat) { [self] buffer, _ in
            take(buffer)
        }
    }

    func ready(for format: AVAudioFormat) {
        lock.lock(); defer { lock.unlock() }
        guard !done else { return }
        target = format
        converter = format == inputFormat ? nil : AVAudioConverter(from: inputFormat, to: format)
        let held = pending
        pending = []
        held.forEach(feed)
    }

    func finish() {
        lock.lock(); defer { lock.unlock() }
        done = true
        pending = []
        continuation.finish()
    }

    private func take(_ buffer: AVAudioPCMBuffer) {
        loudness(Self.decibels(buffer))
        lock.lock(); defer { lock.unlock() }
        guard !done else { return }
        if target == nil {
            guard pendingFrames < AVAudioFramePosition(inputFormat.sampleRate * 8), let copy = Self.copy(buffer) else { return }
            pending.append(copy)
            pendingFrames += AVAudioFramePosition(copy.frameLength)
        } else {
            feed(buffer)
        }
    }

    /// Converts (if needed) and yields; called with the lock held.
    private func feed(_ buffer: AVAudioPCMBuffer) {
        guard let target else { return }
        var out = buffer
        if let converter {
            let ratio = target.sampleRate / inputFormat.sampleRate
            let capacity = AVAudioFrameCount((Double(buffer.frameLength) * ratio).rounded(.up) + 32)
            guard let converted = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else { return }
            var given = false
            var error: NSError?
            converter.convert(to: converted, error: &error) { _, status in
                if given { status.pointee = .noDataNow; return nil }
                given = true
                status.pointee = .haveData
                return buffer
            }
            guard error == nil, converted.frameLength > 0 else { return }
            out = converted
        }
        let start = CMTime(value: fed, timescale: CMTimeScale(target.sampleRate))
        fed += AVAudioFramePosition(out.frameLength)
        continuation.yield(AnalyzerInput(buffer: out, bufferStartTime: start))
    }

    private static func copy(_ b: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
        guard let c = AVAudioPCMBuffer(pcmFormat: b.format, frameCapacity: b.frameLength) else { return nil }
        c.frameLength = b.frameLength
        let src = UnsafeMutableAudioBufferListPointer(b.mutableAudioBufferList)
        let dst = UnsafeMutableAudioBufferListPointer(c.mutableAudioBufferList)
        for (s, d) in zip(src, dst) {
            guard let sp = s.mData, let dp = d.mData else { continue }
            memcpy(dp, sp, Int(min(s.mDataByteSize, d.mDataByteSize)))
        }
        return c
    }

    private static func decibels(_ b: AVAudioPCMBuffer) -> Float {
        let n = Int(b.frameLength)
        guard n > 0, let data = b.floatChannelData?[0] else { return -120 }
        var sum: Float = 0
        for i in 0..<n { sum += data[i] * data[i] }
        let rms = (sum / Float(n)).squareRoot()
        return rms > 0 ? 20 * log10(rms) : -120
    }
}
