import Foundation

/// Un modèle que le cœur fait tourner lui-même, depuis un fichier que l'app lui donne (docs/adr/0018).
public struct OfferedModel: Equatable, Sendable {
    public var name: String
    public var runtime: String
    public var path: String
    /// Change à chaque installation de l'app : un modèle refusé pour l'avoir fait tomber est alors réessayé.
    public var build: String
}

/// Whisper, l'IA de Notitia qui transcrit : les fichiers que le cœur connaît (`core/src/engine/known.rs`), cherchés dans
/// l'app, où le build les met, puis dans le dossier de l'app. L'app ne télécharge rien.
public struct NotitiaModels: Sendable {
    /// Le préféré d'abord : le cœur prend le suivant s'il en refuse un.
    static let known = [
        (name: "whisper-small-q8_0", file: "ggml-small-q8_0.bin"),
        (name: "whisper-small-q5_1", file: "ggml-small-q5_1.bin"),
        (name: "whisper-large-v3-turbo-q5_0", file: "ggml-large-v3-turbo-q5_0.bin"),
    ]

    private let folders: [URL]
    private let build: String

    public init(folders: [URL], build: String) {
        self.folders = folders
        self.build = build
    }

    /// Sans aucun fichier, le préféré quand même : le cœur dit alors qu'il manque, et les réglages le montrent.
    public func offered() -> [OfferedModel] {
        let found = Self.known.compactMap { model in
            folders.map { $0.appending(path: model.file).path(percentEncoded: false) }
                .first { FileManager.default.fileExists(atPath: $0) }
                .map { OfferedModel(name: model.name, runtime: "whisper", path: $0, build: build) }
        }
        guard found.isEmpty, let folder = folders.first, let preferred = Self.known.first else { return found }
        return [OfferedModel(name: preferred.name, runtime: "whisper",
                             path: folder.appending(path: preferred.file).path(percentEncoded: false), build: build)]
    }

    public static func isNotitia(_ engine: String) -> Bool { known.contains { $0.name == engine } }
}

/// Qui transcrit en ce moment, tel que le cœur l'annonce.
public struct SpeechStatus: Equatable, Sendable {
    /// Le moteur que le cœur a choisi ; `nil` : aucun, les réunions attendent.
    public var engine: String?
    /// Pourquoi le modèle de Notitia ne sert pas (`missing`, `unreadable`, `unsupported`, `failed`, `crashed`).
    public var refusal: String?

    public init(engine: String? = nil, refusal: String? = nil) {
        self.engine = engine
        self.refusal = refusal
    }

    public var isNotitia: Bool { engine.map(NotitiaModels.isNotitia) ?? false }
}
