import Foundation

/// Pourquoi le cœur a refusé un appel. Aucun cas ne porte de texte de réunion.
public enum CoreFailure: Error, Equatable, Sendable {
    /// Pas de réunion de ce nom, ou plus d'audio.
    case notFound
    case unreadable
    /// Une demande que le cœur ne sait pas lire, ou une clé qui ne fait pas 32 octets.
    case invalid
    /// Le pont lui-même est en panne, ou le cœur n'est pas ouvert.
    case broken
}

/// Le cœur Rust (`core/`), tel que l'app l'appelle. `RustCore`, dans l'app, passe par le Swift qu'UniFFI génère ;
/// les tests en donnent un faux. Ce qui traverse est du JSON (docs/adr/0004-pont-json.md), sauf le son et la clé.
///
/// Toutes ces fonctions bloquent : elles s'appellent hors du fil principal, une à la fois, sauf `hear`.
public protocol MeetingCore: Sendable {
    /// `onEvent` est appelé depuis les fils du cœur : il ne doit jamais rappeler le cœur, qui s'attendrait lui-même.
    func open(directory: String, key: Data?, onEvent: @escaping @Sendable (String) -> Void) throws
    /// Rend le dossier : un autre `open` est ensuite possible.
    func close()
    /// La réunion entière, transcription comprise.
    func meeting(_ id: String) throws -> String
    func apply(_ request: String) throws
    /// Le son du micro, en 16 bits petit-boutiste à 16 kHz. Rend la main tout de suite.
    func hear(track: UInt8, pcm: Data)
    /// Le son d'une réunion, dans la même forme, une minute au plus par appel.
    func sound(_ id: String, fromMs: UInt64, lengthMs: UInt64) throws -> Data
    /// Prête au cœur les moteurs de l'app, à la place des précédents.
    func offer(_ offered: String, engines: any CoreEngines) throws
}

/// Les moteurs de l'app, vus par le cœur (docs/adr/0010). Appelé sur un fil du cœur, qui attend la réponse.
public protocol CoreEngines: Sendable {
    func run(engine: String, request: String, sound: Data) -> String
}
