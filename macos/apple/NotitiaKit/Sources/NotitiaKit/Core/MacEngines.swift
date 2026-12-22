import Foundation
import FoundationModels
import NaturalLanguage

/// Les moteurs de ce Mac, prêtés au cœur : SpeechAnalyzer, Apple Intelligence et les plongements de phrases du système.
/// Tous travaillent sur l'appareil, aucun n'utilise le réseau.
public enum MacEngines {
    /// Ce que l'utilisateur a choisi, lu à chaque passage : un réglage changé vaut dès la phrase suivante.
    public final class Choices: @unchecked Sendable {
        public struct Values: Equatable, Sendable {
            public var localeID: String
            /// Mots à privilégier : les tags de la note qu'on enregistre.
            public var contextualStrings: [String]
            public var transcriptionEngineID: String

            public init(localeID: String, contextualStrings: [String] = [], transcriptionEngineID: String) {
                self.localeID = localeID
                self.contextualStrings = contextualStrings
                self.transcriptionEngineID = transcriptionEngineID
            }
        }

        private let lock = NSLock()
        private var values: Values

        public init(_ values: Values) { self.values = values }

        public var current: Values {
            get { lock.withLock { values } }
            set { lock.withLock { values = newValue } }
        }
    }

    /// `writesMinutes` : faux si l'utilisateur a choisi le moteur local, qui ne sait pas suivre une consigne. Les comptes
    /// rendus attendent alors, rien n'est perdu.
    public static func all(_ choices: Choices, writesMinutes: Bool) -> [LentEngine] {
        var engines = [speech(choices)]
        if writesMinutes, case .available = SystemLanguageModel.default.availability { engines.append(text()) }
        if NLEmbedding.sentenceEmbedding(for: .french) != nil { engines.append(embedding()) }
        return engines
    }

    // MARK: Transcription

    static let longestMs = 60_000

    private static func speech(_ choices: Choices) -> LentEngine {
        let demo = DemoEar()
        return LentEngine(name: "apple-speech", kind: .speech(longestMs: longestMs)) { request in
            guard case .transcribe(let sound, _, _) = request else { return .failed }
            let chosen = choices.current
            let chunk = AudioChunk(samples: PCM16.samples(sound), sampleRate: PCM16.sampleRate)
            if chosen.transcriptionEngineID == DemoTranscriptionEngine.descriptorValue.id {
                return .heard(await demo.hear(for: chunk.duration))
            }
            let engine = AppleSpeechTranscriptionEngine(contextualStrings: chosen.contextualStrings)
            do {
                var order: [UUID] = []
                var latest: [UUID: TranscriptSegment] = [:]
                // Même taille de blocs que le micro.
                let chunks = stride(from: 0, to: chunk.samples.count, by: 4096).map { offset in
                    AudioChunk(samples: Array(chunk.samples[offset..<min(offset + 4096, chunk.samples.count)]),
                               sampleRate: chunk.sampleRate, time: Double(offset) / chunk.sampleRate)
                }
                for try await segment in engine.transcribe(audio: AudioFileReader.stream(chunks), locale: Locale(identifier: chosen.localeID)) {
                    if latest[segment.id] == nil { order.append(segment.id) }
                    latest[segment.id] = segment
                }
                return .heard(heard(order.compactMap { latest[$0] }))
            } catch is AppleSpeechError {
                // Modèle à installer, langue ou Mac non pris en charge : la réunion attend au lieu de perdre un passage.
                return .unavailable
            } catch {
                return .failed
            }
        }
    }

    static func heard(_ segments: [TranscriptSegment]) -> [LentEngine.Heard] {
        segments.filter { !$0.text.isEmpty && $0.start.isFinite && $0.end.isFinite }.map { segment in
            let from = max(0, Int((segment.start * 1000).rounded()))
            return LentEngine.Heard(fromMs: from, toMs: max(from, Int((segment.end * 1000).rounded())), text: segment.text)
        }
    }

    /// Le moteur de démonstration, passage après passage : il reprend son texte où il l'avait laissé.
    actor DemoEar {
        private var next = 0

        func hear(for duration: TimeInterval) -> [LentEngine.Heard] {
            let script = DemoTranscriptionEngine.defaultScript
            var heard: [LentEngine.Heard] = []
            var time = 0.0
            repeat {
                let sentence = script[next % script.count]
                let length = Double(sentence.split(separator: " ").count) / 2.6
                next += 1
                heard.append(LentEngine.Heard(fromMs: Int(time * 1000), toMs: Int(min(time + length, duration) * 1000), text: sentence))
                time += length
            } while time < duration
            return heard
        }
    }

    // MARK: Compte rendu

    static let replyTokens = 1024

    private static func text() -> LentEngine {
        let context = max(SystemLanguageModel.default.contextSize, replyTokens * 2)
        return LentEngine(name: "apple-foundation", kind: .text(contextTokens: context, replyTokens: replyTokens)) { request in
            guard case .complete(let system, let prompt, let replyTokens) = request else { return .failed }
            guard case .available = SystemLanguageModel.default.availability else { return .unavailable }
            do {
                // Une session par demande : le cœur découpe lui-même les longues réunions.
                let session = LanguageModelSession(instructions: system)
                let options = GenerationOptions(temperature: 0, maximumResponseTokens: replyTokens)
                return .written(try await session.respond(to: prompt, options: options).content)
            } catch LanguageModelSession.GenerationError.assetsUnavailable, LanguageModelSession.GenerationError.rateLimited {
                return .unavailable
            } catch {
                return .failed
            }
        }
    }

    // MARK: Recherche par le sens

    private static func embedding() -> LentEngine {
        // Le nom porte la version du modèle : le cœur refait son index si macOS en change.
        let revision = NLEmbedding.currentSentenceEmbeddingRevision(for: .french)
        return LentEngine(name: "apple-sentence-fr-\(revision)", kind: .embedding) { request in
            guard case .embed(let texts) = request else { return .failed }
            guard let model = NLEmbedding.sentenceEmbedding(for: .french) else { return .unavailable }
            return .embedded(texts.map { text in
                if let vector = model.vector(for: text.lowercased()), vector.contains(where: { $0 != 0 }) { return vector }
                // Une phrase sans aucun mot connu : un vecteur neutre, plutôt que de refuser tout le lot.
                return [1] + Array(repeating: 0, count: max(0, model.dimension - 1))
            })
        }
    }
}

/// Le son tel que le cœur l'échange : 16 bits petit-boutiste, 16 kHz, un canal.
public enum PCM16 {
    public static let sampleRate = 16_000.0

    public static func samples(_ data: Data) -> [Float] {
        let bytes = [UInt8](data)
        return stride(from: 0, to: bytes.count - 1, by: 2).map { index in
            Float(Int16(bitPattern: UInt16(bytes[index]) | UInt16(bytes[index + 1]) << 8)) / 32_768
        }
    }

    public static func data(_ samples: UnsafeBufferPointer<Int16>) -> Data {
        var data = Data(capacity: samples.count * 2)
        for sample in samples {
            let bits = UInt16(bitPattern: sample)
            data.append(UInt8(truncatingIfNeeded: bits))
            data.append(UInt8(truncatingIfNeeded: bits >> 8))
        }
        return data
    }
}
