import Foundation
import Observation

/// Le cœur tel que l'app Mac le tient : ouvert une fois, appelé dans l'ordre hors du fil principal, ses événements
/// lus dans l'ordre où il les dit. Les vues lisent cet état ; aucune règle ne vit ici.
@MainActor
@Observable
public final class CoreSession {
    public enum Opening: Equatable, Sendable {
        case closed, opening, open
        case failed(CoreFailure)
    }

    /// Ce qui a changé, pour qui range les réunions dans la base de l'app.
    public enum Change: Equatable, Sendable {
        case listed
        case changed(CoreMeeting)
        case removed([String])
        case trashed(Set<String>)
        case recorder(CoreRecorderState)
    }

    public enum SearchReply: Equatable, Sendable {
        case found(CoreFound)
        case answer(CoreAnswer)
    }

    public private(set) var opening = Opening.closed
    /// Faux sans clé dans le trousseau : les réunions s'ouvrent, mais rien ne s'enregistre.
    public private(set) var canRecord = false
    /// Toutes les réunions, la plus récente d'abord, sans leur transcription.
    public private(set) var meetings: [CoreMeeting] = []
    /// Où en est chaque réunion qui n'est pas prête.
    public private(set) var stages: [String: CoreStage] = [:]
    public private(set) var unsaved: Set<String> = []
    public private(set) var trashed: Set<String> = []
    public private(set) var recorder = CoreRecorderState.idle
    public private(set) var canAsk = false
    public private(set) var speech = SpeechStatus()
    public private(set) var keepAudio: KeepAudio?
    /// Les réunions lues en entier, relues à chaque changement.
    private var whole: [String: CoreMeeting] = [:]

    @ObservationIgnored public var onChange: (@MainActor (Change) -> Void)?

    @ObservationIgnored private let core: any MeetingCore
    @ObservationIgnored private let directory: URL
    @ObservationIgnored private let keyStore: any KeyStore
    @ObservationIgnored private let retryAfter: Duration
    /// Un appel à la fois, dans l'ordre : le cœur écrit le fichier avant de rendre la main.
    @ObservationIgnored private let calls = DispatchQueue(label: "notitia.core.calls", qos: .userInitiated)
    /// Une recherche lit toutes les réunions : elle ne doit pas retenir un enregistrement demandé entre-temps.
    @ObservationIgnored private let searches = DispatchQueue(label: "notitia.core.searches", qos: .userInitiated)
    @ObservationIgnored private var following: Task<Void, Never>?
    @ObservationIgnored private var tidying: Task<Void, Never>?
    @ObservationIgnored private var retrying: Task<Void, Never>?
    @ObservationIgnored private var lent: [LentEngine] = []
    @ObservationIgnored private var models: [OfferedModel] = []
    @ObservationIgnored private var reading: Set<String> = []
    @ObservationIgnored private var outdated: Set<String> = []
    @ObservationIgnored private var search: (id: String, replies: AsyncStream<SearchReply>.Continuation)?
    @ObservationIgnored private var searchCount = 0

    public init(core: any MeetingCore, directory: URL, keyStore: any KeyStore, retryAfter: Duration = .seconds(30)) {
        self.core = core
        self.directory = directory
        self.keyStore = keyStore
        self.retryAfter = retryAfter
    }

    // MARK: Ouvrir et fermer

    public func open() async {
        guard opening != .open, opening != .opening else { return }
        opening = .opening
        // Le fil du cœur ne fait que déposer l'événement : la file garde leur ordre.
        let (events, told) = AsyncStream.makeStream(of: CoreEvent.self)
        following = Task { [weak self] in
            for await event in events { self?.follow(event) }
        }
        let core = core, directory = directory, keyStore = keyStore
        let result: Result<Bool, CoreFailure> = await on(calls) {
            do {
                try Self.prepare(directory)
                let key = MeetingsKey.read(from: keyStore)
                try core.open(directory: directory.path(percentEncoded: false), key: key) { text in
                    if let event = CoreEvent.read(text) { told.yield(event) }
                }
                return .success(key != nil)
            } catch {
                return .failure(error as? CoreFailure ?? .broken)
            }
        }
        switch result {
        case .success(let keyed):
            canRecord = keyed
            opening = .open
            tidying = Task { [weak self] in
                // Le cœur n'efface un audio que si on le lui demande (docs/adr/0015) : à l'ouverture, puis chaque heure.
                while !Task.isCancelled {
                    self?.send(.tidy)
                    try? await Task.sleep(for: .seconds(3600))
                }
            }
            if !lent.isEmpty || !models.isEmpty { lend(lent, models: models) }
        case .failure(let failure):
            told.finish()
            opening = .failed(failure)
        }
    }

    public func close() async {
        guard opening == .open else { return }
        opening = .closed
        tidying?.cancel()
        retrying?.cancel()
        retrying = nil
        endSearch()
        let core = core
        await on(calls) { core.close() }
        following?.cancel()
        meetings = []
        stages = [:]
        unsaved = []
        trashed = []
        whole = [:]
        recorder = .idle
        canAsk = false
        speech = SpeechStatus()
        canRecord = false
    }

    /// Efface toutes les réunions du cœur, leur audio et leur clé, puis rouvre un cœur vide.
    public func eraseEverything() async throws {
        await close()
        // Rouvert même si l'effacement échoue : l'app doit rester utilisable.
        let result = Result {
            if FileManager.default.fileExists(atPath: directory.path(percentEncoded: false)) {
                try FileManager.default.removeItem(at: directory)
            }
            try? FileManager.default.removeItem(at: owedFile)
            try keyStore.delete(MeetingsKey.account)
        }
        opening = .closed
        await open()
        try result.get()
    }

    /// Les réunions ne partent dans aucune sauvegarde (règle produit 3).
    private nonisolated static func prepare(_ directory: URL) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        #if canImport(Darwin)
        var directory = directory
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try directory.setResourceValues(values)
        #endif
    }

    // MARK: Demander

    /// Après tous les appels déjà demandés. Un cœur fermé répond lui-même à l'enregistreur : un bouton a toujours sa réponse.
    public func send(_ request: CoreRequest) {
        guard opening == .open else {
            if case .start = request { tell(.failed(problem: "unavailable")) }
            if case .dismiss = request { tell(.idle) }
            return
        }
        let core = core
        calls.async { try? core.apply(request.json) }
    }

    /// Le son du micro, depuis son propre fil : jamais derrière un appel qui attend le disque.
    public nonisolated func hear(_ pcm: Data) {
        core.hear(track: 0, pcm: pcm)
    }

    public func sound(of meeting: String, fromMs: Int, lengthMs: Int) async throws -> Data {
        let core = core
        let result: Result<Data, CoreFailure> = await on(calls) {
            Result { try core.sound(meeting, fromMs: UInt64(max(0, fromMs)), lengthMs: UInt64(max(0, lengthMs))) }
                .mapError { $0 as? CoreFailure ?? .broken }
        }
        return try result.get()
    }

    /// La réunion entière, relue dans le cœur.
    public func read(_ id: String) async -> CoreMeeting? {
        guard opening == .open else { return nil }
        let core = core
        return await on(calls) {
            guard let text = try? core.meeting(id) else { return nil }
            return try? CoreJSON.decoder.decode(CoreMeeting.self, from: Data(text.utf8))
        }
    }

    /// Supprime des réunions pour de bon. Cœur fermé (trousseau verrouillé, dossier illisible…), la suppression est
    /// notée et faite à l'ouverture suivante : une réunion supprimée ne doit jamais revenir dans la liste.
    public func delete(_ ids: [String]) {
        guard !ids.isEmpty else { return }
        if opening == .open {
            send(.delete(meetings: ids))
        } else {
            let owed = Set(owedDeletions).union(ids)
            try? JSONEncoder().encode(owed.sorted()).write(to: owedFile, options: .atomic)
        }
    }

    /// Des identifiants seulement, à côté du dossier du cœur, qui ne garde que ses propres fichiers.
    private var owedFile: URL { directory.deletingLastPathComponent().appending(path: "deletions.json") }

    private var owedDeletions: [String] {
        (try? JSONDecoder().decode([String].self, from: Data(contentsOf: owedFile))) ?? []
    }

    /// Les moteurs de l'app et les modèles du cœur, à la place des précédents. Les modèles passent d'abord.
    public func lend(_ engines: [LentEngine], models: [OfferedModel] = []) {
        lent = engines
        self.models = models
        guard opening == .open else { return }
        let lending = Lending(engines, models: models) { [weak self] in
            Task { @MainActor in self?.retryLater() }
        }
        let core = core
        calls.async { try? core.offer(lending.offer, engines: lending) }
    }

    /// Le cœur ne demande plus rien à un moteur absent jusqu'à l'offre suivante, et n'a pas d'horloge à lui.
    private func retryLater() {
        guard retrying == nil else { return }
        retrying = Task { [weak self, retryAfter] in
            try? await Task.sleep(for: retryAfter)
            guard let self, !Task.isCancelled else { return }
            self.retrying = nil
            self.lend(self.lent, models: self.models)
        }
    }

    // MARK: Lire

    public func meeting(_ id: String) -> CoreMeeting? { meetings.first { $0.id == id } }

    /// La réunion avec sa transcription, si elle est déjà lue. Sinon la lecture part, et la vue se redessine après.
    public func wholeMeeting(_ id: String) -> CoreMeeting? {
        if let read = whole[id] { return read }
        load(id)
        return nil
    }

    public func load(_ id: String) {
        guard opening == .open else { return }
        guard reading.insert(id).inserted else {
            outdated.insert(id)
            return
        }
        Task {
            let read = await self.read(id)
            reading.remove(id)
            if let read, opening == .open, meetings.contains(where: { $0.id == id }) { whole[id] = read }
            if outdated.remove(id) != nil { load(id) }
        }
    }

    // MARK: Chercher

    /// Des mots donnent des passages (`found`), une question donne une réponse (`answer`) : le cœur fait la différence.
    /// Une recherche remplace celle d'avant, dont la suite de réponses s'arrête.
    public func search(_ text: String) -> AsyncStream<SearchReply> {
        endSearch()
        searchCount += 1
        let id = "s-\(searchCount)"
        let (replies, continuation) = AsyncStream.makeStream(of: SearchReply.self)
        guard opening == .open else {
            continuation.finish()
            return replies
        }
        search = (id, continuation)
        let core = core
        let request = CoreRequest.search(id: id, text: text).json
        searches.async { [weak self] in
            guard (try? core.apply(request)) == nil else { return }
            Task { @MainActor in
                if self?.search?.id == id { self?.endSearch() }
            }
        }
        return replies
    }

    private func endSearch() {
        search?.replies.finish()
        search = nil
    }

    // MARK: Suivre

    private func follow(_ event: CoreEvent) {
        switch event {
        case .listed(let meetings, let stages):
            let owed = owedDeletions
            self.meetings = meetings.filter { !owed.contains($0.id) }
            self.stages = stages
            onChange?(.listed)
            guard !owed.isEmpty else { return }
            let core = core, file = owedFile, request = CoreRequest.delete(meetings: owed).json
            calls.async {
                // Gardée tant que le cœur ne l'a pas lue : elle sera refaite au lancement suivant.
                if (try? core.apply(request)) != nil { try? FileManager.default.removeItem(at: file) }
            }
        case .changed(let meeting, let at, let stage):
            meetings.removeAll { $0.id == meeting.id }
            meetings.insert(meeting, at: min(max(at, 0), meetings.count))
            stages[meeting.id] = stage
            if whole[meeting.id] != nil { load(meeting.id) }
            onChange?(.changed(meeting))
        case .removed(let ids):
            meetings.removeAll { ids.contains($0.id) }
            for id in ids {
                stages[id] = nil
                whole[id] = nil
            }
            onChange?(.removed(ids))
        case .unsaved(let ids): unsaved = ids
        case .stages(let stages): self.stages = stages
        case .trashed(let ids):
            trashed = ids
            onChange?(.trashed(ids))
        case .recorder(let state): tell(state)
        case .engines(let canAsk, let speech):
            self.canAsk = canAsk
            self.speech = speech
        case .settings(let keepAudio): self.keepAudio = keepAudio
        case .found(let found):
            guard search?.id == found.search else { return }
            search?.replies.yield(.found(found))
            endSearch()
        case .answer(let answer):
            guard search?.id == answer.search else { return }
            search?.replies.yield(.answer(answer))
            if answer.state.isOver { endSearch() }
        }
    }

    private func tell(_ state: CoreRecorderState) {
        recorder = state
        onChange?(.recorder(state))
    }

    private func on<T: Sendable>(_ queue: DispatchQueue, _ work: @escaping @Sendable () -> T) async -> T {
        await withCheckedContinuation { continuation in
            queue.async { continuation.resume(returning: work()) }
        }
    }
}
