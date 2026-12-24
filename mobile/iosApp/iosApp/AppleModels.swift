import AVFoundation
import FoundationModels
import NaturalLanguage
import Observation
import Shared
import Speech

// Apple's models of this iPhone, lent to the core: what they are given never leaves it. The system delivers them: their
// download carries nothing of a meeting.
@MainActor
@Observable
final class AppleModels {
    enum Status {
        case ready, coming, off, unsupported
    }

    private(set) var speech = Status.coming
    private(set) var text = Status.coming
    private(set) var embedding = Status.coming

    @ObservationIgnored let offer = AppleOffer()
    @ObservationIgnored private var refreshing = false
    @ObservationIgnored private var offered: [String]?

    // At launch, then each time the app comes back: the user may have turned Apple Intelligence on meanwhile.
    func refresh() {
        guard !refreshing else { return }
        refreshing = true
        Task {
            text = Self.textStatus()
            // The speech model may take minutes to come: what is ready is offered before.
            speech = await Self.speechStatus()
            offerReady()
            if embedding != .ready { embedding = await AppleReader.prepare() }
            offerReady()
            if speech == .coming {
                speech = await Self.installSpeech()
                offerReady()
            }
            refreshing = false
        }
    }

    // Only when it changed: a new offer has the core look at all its work again.
    private func offerReady() {
        guard #available(iOS 26, *) else { return }
        let ear = speech == .ready ? AppleEar() : nil
        let pen = text == .ready ? ApplePen() : nil
        let reader = embedding == .ready ? AppleReader.shared : nil
        let names = [ear?.name, pen?.name, reader?.name].compactMap { $0 }
        guard names != offered else { return }
        offered = names
        offer.offer(speech: ear, text: pen, embedding: reader)
    }

    private static func textStatus() -> Status {
        guard #available(iOS 26, *) else { return .unsupported }
        let model = ApplePen.model
        switch model.availability {
        case .available: return model.supportsLocale(.app) ? .ready : .unsupported
        case .unavailable(.appleIntelligenceNotEnabled): return .off
        case .unavailable(.modelNotReady): return .coming
        case .unavailable: return .unsupported
        }
    }

    private static func speechStatus() async -> Status {
        guard #available(iOS 26, *), let transcriber = await AppleEar.transcriber(.app) else { return .unsupported }
        switch await AssetInventory.status(forModules: [transcriber]) {
        case .installed: return .ready
        case .unsupported: return .unsupported
        default: return .coming
        }
    }

    // Also when the model is on the iPhone already but not reserved for this app: the request then reserves it.
    private static func installSpeech() async -> Status {
        guard #available(iOS 26, *), let transcriber = await AppleEar.transcriber(.app) else { return .unsupported }
        do {
            try await AssetInventory.assetInstallationRequest(supporting: [transcriber])?.downloadAndInstall()
        } catch {
            // Offline, say: tried again when the app comes back.
            return .coming
        }
        return await speechStatus()
    }
}

// Written once by the task, read once it has signalled.
private final class Reply<T>: @unchecked Sendable {
    var value: T?
}

// The core waits for a reply on a thread of its own, never one of Swift's: blocking it holds no other task.
private func waiting<T>(_ work: @escaping @Sendable () async -> T) -> T {
    let reply = Reply<T>()
    let done = DispatchSemaphore(value: 0)
    Task.detached(priority: .userInitiated) {
        reply.value = await work()
        done.signal()
    }
    done.wait()
    return reply.value!
}

// SpeechAnalyzer: one window of the core per call.
@available(iOS 26, *)
private final class AppleEar: NSObject, AppleSpeech {
    let name = "apple-speech"

    static func transcriber(_ locale: Locale) async -> SpeechTranscriber? {
        guard SpeechTranscriber.isAvailable,
              let supported = await SpeechTranscriber.supportedLocale(equivalentTo: locale)
        else { return nil }
        return SpeechTranscriber(
            locale: supported, transcriptionOptions: [], reportingOptions: [], attributeOptions: [.audioTimeRange]
        )
    }

    func hear(sound: Data, language: String) -> AppleHeard {
        waiting {
            guard let transcriber = await Self.transcriber(Locale(identifier: language)) else {
                return AppleHeard(segments: nil, problem: .unavailable)
            }
            guard await AssetInventory.status(forModules: [transcriber]) == .installed else {
                return AppleHeard(segments: nil, problem: .unavailable)
            }
            do {
                return AppleHeard(segments: try await Self.heard(sound, by: transcriber), problem: nil)
            } catch {
                return AppleHeard(segments: nil, problem: .failed)
            }
        }
    }

    private static func heard(_ sound: Data, by transcriber: SpeechTranscriber) async throws -> [AppleSegment] {
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber]),
              let buffer = try converted(sound, to: format)
        else { throw CocoaError(.featureUnsupported) }
        let analyzer = SpeechAnalyzer(modules: [transcriber])
        let results = Task {
            var segments: [AppleSegment] = []
            for try await result in transcriber.results { segments += sentences(of: result) }
            return segments
        }
        do {
            let (inputs, input) = AsyncStream.makeStream(of: AnalyzerInput.self)
            input.yield(AnalyzerInput(buffer: buffer))
            input.finish()
            try await analyzer.start(inputSequence: inputs)
            try await analyzer.finalizeAndFinishThroughEndOfInput()
            return try await results.value
        } catch {
            results.cancel()
            await analyzer.cancelAndFinishNow()
            throw error
        }
    }

    // A result runs until a long pause and may hold several sentences: each gets its own time, so an action points to
    // the one it came from.
    private static func sentences(of result: SpeechTranscriber.Result) -> [AppleSegment] {
        var segments: [AppleSegment] = []
        var said = ""
        var from: Double?
        var to = result.range.start.seconds
        func close() {
            let text = said.trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty {
                let start = from ?? to
                segments.append(AppleSegment(fromMs: milliseconds(start), toMs: milliseconds(max(start, to)), text: text))
            }
            said = ""
            from = nil
        }
        for run in result.text.runs {
            let word = String(result.text[run.range].characters)
            if let range = run[AttributeScopes.SpeechAttributes.TimeRangeAttribute.self] {
                from = from ?? range.start.seconds
                to = range.end.seconds
            }
            said += word
            if let last = word.trimmingCharacters(in: .whitespacesAndNewlines).last, ".?!…".contains(last) { close() }
        }
        close()
        return segments
    }

    private static func milliseconds(_ seconds: Double) -> Int64 {
        seconds.isFinite ? Int64(max(0, seconds) * 1_000) : 0
    }

    // From the core's sound, 16-bit at 16 kHz, to the format the model takes.
    private static func converted(_ sound: Data, to format: AVAudioFormat) throws -> AVAudioPCMBuffer? {
        let frames = AVAudioFrameCount(sound.count / 2)
        guard frames > 0,
              let core = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: true),
              let source = AVAudioPCMBuffer(pcmFormat: core, frameCapacity: frames),
              let samples = source.int16ChannelData
        else { return nil }
        sound.withUnsafeBytes { bytes in
            UnsafeMutableRawPointer(samples[0]).copyMemory(from: bytes.baseAddress!, byteCount: Int(frames) * 2)
        }
        source.frameLength = frames
        if core == format { return source }
        let room = AVAudioFrameCount(Double(frames) * format.sampleRate / core.sampleRate) + 1_024
        guard let converter = AVAudioConverter(from: core, to: format),
              let target = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: room)
        else { return nil }
        var given = false
        var failure: NSError?
        converter.convert(to: target, error: &failure) { _, status in
            status.pointee = given ? .endOfStream : .haveData
            defer { given = true }
            return given ? nil : source
        }
        if let failure { throw failure }
        return target
    }
}

// Foundation Models: the model on this iPhone, never Private Cloud Compute (product rule 1).
@available(iOS 26, *)
private final class ApplePen: NSObject, AppleText {
    // Made for text the user already has: the default guardrails refuse meetings on harmless subjects.
    static var model: SystemLanguageModel { SystemLanguageModel(guardrails: .permissiveContentTransformations) }

    let name = "apple-foundation"
    let contextTokens: Int32 = 4_096
    let replyTokens: Int32 = 1_024

    func write(system: String, prompt: String, replyTokens: Int32) -> AppleWritten {
        waiting {
            let model = Self.model
            guard model.isAvailable else { return AppleWritten(text: nil, problem: .unavailable) }
            let session = LanguageModelSession(model: model, instructions: system)
            let options = GenerationOptions(sampling: .greedy, maximumResponseTokens: Int(replyTokens))
            do {
                return AppleWritten(text: try await session.respond(to: prompt, options: options).content, problem: nil)
            } catch let error as LanguageModelSession.GenerationError {
                switch error {
                // iOS rations the model for an app in the background: the minutes wait.
                case .rateLimited, .assetsUnavailable, .concurrentRequests:
                    return AppleWritten(text: nil, problem: .unavailable)
                default:
                    return AppleWritten(text: nil, problem: .failed)
                }
            } catch {
                return AppleWritten(text: nil, problem: .failed)
            }
        }
    }
}

// NLContextualEmbedding gives a vector per token: their mean stands for the text.
private final class AppleReader: NSObject, AppleEmbedding, @unchecked Sendable {
    static let shared = NLContextualEmbedding(language: .french).map(AppleReader.init)

    let name: String
    private let model: NLContextualEmbedding

    private init(_ model: NLContextualEmbedding) {
        self.model = model
        name = "apple-embedding-\(model.modelIdentifier.suffix(40))-\(model.revision)"
    }

    static func prepare() async -> AppleModels.Status {
        guard let shared else { return .unsupported }
        if !shared.model.hasAvailableAssets {
            guard let result = try? await shared.model.requestAssets(), result == .available else { return .coming }
        }
        return (try? shared.model.load()) == nil ? .coming : .ready
    }

    func embed(texts: [String]) -> AppleEmbedded {
        var vectors: [[KotlinFloat]] = []
        for text in texts {
            guard let vector = mean(of: text) else { return AppleEmbedded(vectors: nil, problem: .failed) }
            vectors.append(vector)
        }
        return AppleEmbedded(vectors: vectors, problem: nil)
    }

    private func mean(of text: String) -> [KotlinFloat]? {
        guard let result = try? model.embeddingResult(for: text, language: .french) else { return nil }
        var sum = [Double](repeating: 0, count: model.dimension)
        var tokens = 0
        result.enumerateTokenVectors(in: text.startIndex..<text.endIndex) { vector, _ in
            for (index, value) in vector.enumerated() where index < sum.count { sum[index] += value }
            tokens += 1
            return true
        }
        guard tokens > 0 else { return nil }
        return sum.map { KotlinFloat(float: Float($0 / Double(tokens))) }
    }
}
