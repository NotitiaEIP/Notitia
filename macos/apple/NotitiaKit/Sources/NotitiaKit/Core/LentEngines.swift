import Foundation

/// Un moteur de l'app prêté au cœur, qui décide seul quand s'en servir (docs/adr/0010-moteurs.md).
public struct LentEngine: Sendable {
    public enum Kind: Equatable, Sendable {
        /// `longestMs` : le plus long son accepté en une fois.
        case speech(longestMs: Int)
        /// `contextTokens` compte la demande et la réponse.
        case text(contextTokens: Int, replyTokens: Int)
        case embedding
    }

    public enum Request: Equatable, Sendable {
        /// `sound` : 16 bits petit-boutiste, 16 kHz, un canal.
        case transcribe(sound: Data, language: String, previous: String)
        case complete(system: String, prompt: String, replyTokens: Int)
        case embed(texts: [String])
    }

    public enum Reply: Equatable, Sendable {
        case heard([Heard])
        case written(String)
        case embedded([[Double]])
        /// Pas là pour l'instant : le cœur attend l'offre suivante, la réunion ne perd rien.
        case unavailable
        case failed
    }

    public struct Heard: Equatable, Sendable {
        public var fromMs: Int
        public var toMs: Int
        public var text: String

        public init(fromMs: Int, toMs: Int, text: String) {
            self.fromMs = fromMs
            self.toMs = toMs
            self.text = text
        }
    }

    public var name: String
    public var kind: Kind
    public var run: @Sendable (Request) async -> Reply

    public init(name: String, kind: Kind, run: @escaping @Sendable (Request) async -> Reply) {
        self.name = name
        self.kind = kind
        self.run = run
    }
}

/// Ce que le cœur appelle : lit sa demande, fait travailler le moteur, écrit la réponse. Ne lève jamais.
final class Lending: CoreEngines {
    private let engines: [String: LentEngine]
    private let patience: TimeInterval
    private let onUnavailable: @Sendable () -> Void
    let offer: String

    /// `patience` : au-delà, le moteur est tenu pour bloqué. Le cœur attend la réponse, il attendrait toujours.
    ///
    /// `models` : ceux que le cœur fait tourner lui-même, avant les moteurs prêtés, car il prend le premier qui marche.
    init(_ engines: [LentEngine], models: [OfferedModel] = [], patience: TimeInterval = 600, onUnavailable: @escaping @Sendable () -> Void) {
        self.engines = Dictionary(engines.map { ($0.name, $0) }, uniquingKeysWith: { first, _ in first })
        self.patience = patience
        self.onUnavailable = onUnavailable
        let offered = engines.map { engine -> [String: Any] in
            // Aucun moteur du Mac ne passe par le réseau (règle produit 1).
            var entry: [String: Any] = ["name": engine.name, "remote": false]
            switch engine.kind {
            case .speech(let longestMs):
                entry["kind"] = "speech"
                entry["longestMs"] = longestMs
            case .text(let contextTokens, let replyTokens):
                entry["kind"] = "text"
                entry["contextTokens"] = contextTokens
                entry["replyTokens"] = replyTokens
            case .embedding:
                entry["kind"] = "embedding"
            }
            return entry
        }
        // Sans `remote` ni `longestMs` : le cœur refuserait toute l'offre (docs/adr/0018, point 3).
        let own = models.map { model -> [String: Any] in
            ["kind": "speech", "name": model.name, "runtime": model.runtime, "model": model.path, "build": model.build]
        }
        offer = Self.json(own + offered)
    }

    /// Sur un fil du cœur, jamais sur ceux de Swift Concurrency : l'attendre ici ne bloque aucune tâche.
    func run(engine: String, request: String, sound: Data) -> String {
        guard let engine = engines[engine], let request = Self.read(request, sound: sound) else {
            return Self.json(["type": "failed"])
        }
        let answer = Answer()
        let work = Task.detached(priority: .userInitiated) {
            answer.give(await engine.run(request))
        }
        guard let reply = answer.wait(patience) else {
            work.cancel()
            return Self.json(["type": "failed"])
        }
        if reply == .unavailable { onUnavailable() }
        return Self.write(reply)
    }

    static func read(_ text: String, sound: Data) -> LentEngine.Request? {
        guard let object = try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any] else { return nil }
        switch object["type"] as? String {
        case "transcribe":
            return .transcribe(sound: sound, language: object["language"] as? String ?? "fr", previous: object["previous"] as? String ?? "")
        case "complete":
            guard let system = object["system"] as? String, let prompt = object["prompt"] as? String else { return nil }
            return .complete(system: system, prompt: prompt, replyTokens: object["replyTokens"] as? Int ?? 1024)
        case "embed":
            return (object["texts"] as? [String]).map { .embed(texts: $0) }
        default:
            return nil
        }
    }

    static func write(_ reply: LentEngine.Reply) -> String {
        switch reply {
        case .heard(let segments):
            json(["type": "heard", "segments": segments.map { ["fromMs": $0.fromMs, "toMs": $0.toMs, "text": $0.text] as [String: Any] }])
        case .written(let text): json(["type": "written", "text": text])
        case .embedded(let vectors): json(["type": "embedded", "vectors": vectors])
        case .unavailable: json(["type": "unavailable"])
        case .failed: json(["type": "failed"])
        }
    }

    private static func json(_ object: Any) -> String {
        // Un nombre infini ferait lever une exception Objective-C, que Swift ne rattrape pas.
        guard JSONSerialization.isValidJSONObject(object),
              let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return #"{"type":"failed"}"# }
        return String(decoding: data, as: UTF8.self)
    }

    /// La réponse, donnée par une tâche et attendue par un fil.
    private final class Answer: @unchecked Sendable {
        private let lock = NSLock()
        private let given = DispatchSemaphore(value: 0)
        private var reply: LentEngine.Reply?

        func give(_ reply: LentEngine.Reply) {
            lock.withLock { self.reply = reply }
            given.signal()
        }

        func wait(_ patience: TimeInterval) -> LentEngine.Reply? {
            guard given.wait(timeout: .now() + patience) == .success else { return nil }
            return lock.withLock { reply }
        }
    }
}
