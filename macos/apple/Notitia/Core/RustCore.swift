import Foundation
import NotitiaCore
import NotitiaKit

/// Le cœur Rust, par le Swift qu'UniFFI génère (cible `NotitiaCore`, écrite par `build-core.sh`).
/// Hors du fil principal : le cœur appelle l'app depuis ses propres fils, et les appels bloquent.
nonisolated final class RustCore: MeetingCore, @unchecked Sendable {
    // Écrit à l'ouverture et à la fermeture, lu à chaque appel : celui du micro vient de son propre fil.
    private let lock = NSLock()
    private var opened: Bridge?

    init() {}

    private func bridge() throws -> Bridge {
        guard let bridge = lock.withLock({ opened }) else { throw CoreFailure.broken }
        return bridge
    }

    func open(directory: String, key: Data?, onEvent: @escaping @Sendable (String) -> Void) throws {
        let bridge = try read { try Bridge.open(directory: directory, key: key, listener: Listener(onEvent)) }
        lock.withLock { opened = bridge }
    }

    func close() {
        // Lâché hors du verrou : le cœur attend la fin de ses fils avant de rendre le dossier.
        var closing = lock.withLock {
            defer { opened = nil }
            return opened
        }
        closing = nil
        _ = closing
    }

    func meeting(_ id: String) throws -> String {
        try read { try bridge().meeting(id: id) }
    }

    func apply(_ request: String) throws {
        try read { try bridge().apply(request: request) }
    }

    func hear(track: UInt8, pcm: Data) {
        lock.withLock { opened }?.hear(track: track, pcm: pcm)
    }

    func sound(_ id: String, fromMs: UInt64, lengthMs: UInt64) throws -> Data {
        try read { try bridge().sound(id: id, fromMs: fromMs, lengthMs: lengthMs) }
    }

    func offer(_ offered: String, engines: any CoreEngines) throws {
        try read { try bridge().offer(offered: offered, engines: Engines(engines)) }
    }

    /// Tout ce qui n'est pas un refus du cœur est une panne du pont, par exemple une panique du cœur.
    private func read<T>(_ call: () throws -> T) throws -> T {
        do {
            return try call()
        } catch let error as BridgeError {
            switch error {
            case .NotFound: throw CoreFailure.notFound
            case .Unreadable: throw CoreFailure.unreadable
            case .Invalid: throw CoreFailure.invalid
            }
        } catch {
            throw CoreFailure.broken
        }
    }
}

nonisolated private final class Listener: BridgeListener {
    private let told: @Sendable (String) -> Void

    init(_ told: @escaping @Sendable (String) -> Void) {
        self.told = told
    }

    func onEvent(event: String) {
        told(event)
    }
}

nonisolated private final class Engines: BridgeEngines {
    private let engines: any CoreEngines

    init(_ engines: any CoreEngines) {
        self.engines = engines
    }

    func run(engine: String, request: String, sound: Data) -> String {
        engines.run(engine: engine, request: request, sound: sound)
    }
}
