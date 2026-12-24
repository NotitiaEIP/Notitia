import Foundation
import Testing
@testable import NotitiaKit

/// Les exemples du pont, que les tests Rust et Kotlin relisent aussi (docs/adr/0004-pont-json.md).
enum BridgeFixture {
    static func json(_ name: String, file: String = #filePath) throws -> Any {
        var root = URL(filePath: file)
        for _ in 0..<6 { root.deleteLastPathComponent() }
        return try JSONSerialization.jsonObject(with: Data(contentsOf: root.appending(path: "core/tests/fixtures/bridge/\(name).json")))
    }

    static func requests(_ name: String) throws -> [NSDictionary] {
        try #require(try json(name) as? [String: Any])["requests"] as? [NSDictionary] ?? []
    }

    static func text(_ value: Any) throws -> String {
        String(decoding: try JSONSerialization.data(withJSONObject: value), as: UTF8.self)
    }

    static func object(_ request: CoreRequest) throws -> NSDictionary {
        try #require(try JSONSerialization.jsonObject(with: Data(request.json.utf8)) as? NSDictionary)
    }
}

@Suite("Pont JSON avec le cœur")
struct CoreWireTests {
    @Test func litLesReunions() throws {
        let events = try #require(try BridgeFixture.json("events") as? [Any])
        guard case .listed(let meetings, let stages)? = CoreEvent.read(try BridgeFixture.text(events[0])) else {
            Issue.record("la liste n'est pas lue")
            return
        }
        #expect(meetings.map(\.id) == ["recorded-2", "recorded-3", "recorded-4"])
        #expect(meetings[1].audioErasedAt != nil)
        #expect(stages["recorded-2"] == .hearing(heardMs: 600_000, leftMs: 120_000))

        guard case .changed(let meeting, let at, _)? = CoreEvent.read(try BridgeFixture.text(events[1])) else {
            Issue.record("la réunion changée n'est pas lue")
            return
        }
        #expect(at == 1)
        #expect(meeting.title == "Revue de sprint")
        let written = try #require(meeting.shownMinutes)
        #expect(written.decisions == ["La démo a lieu le 15 novembre."])
        #expect(written.actions.first?.owner == "Lucas")
        #expect(written.actions.first?.done == true)
    }

    @Test func litLEnregistreurEtLesReglages() throws {
        let recorder = try #require(try BridgeFixture.json("recorder") as? [String: Any])["events"] as? [Any] ?? []
        let read = try recorder.map { CoreEvent.read(try BridgeFixture.text($0)) }
        let take = CoreTake(meeting: "6f1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f", recordedMs: 61_000)
        #expect(read[0] == .recorder(.idle))
        #expect(read[1] == .recorder(.failed(problem: "storage")))
        #expect(read[3] == .recorder(.recording(take, level: 0.42)))
        #expect(read[4] == .recorder(.paused(take)))
        #expect(read[5] == .recorder(.interrupted(take)))
        #expect(read[6] == .removed(["recorded-1"]))

        let settings = try #require(try BridgeFixture.json("settings") as? [String: Any])["events"] as? [Any] ?? []
        #expect(try settings.map { CoreEvent.read(try BridgeFixture.text($0)) } == KeepAudio.allCases.map { .settings($0) })
    }

    @Test func litLaRechercheEtLesReponses() throws {
        let search = try #require(try BridgeFixture.json("search") as? [String: Any])
        guard case .found(let found)? = CoreEvent.read(try BridgeFixture.text(try #require(search["found"]))) else {
            Issue.record("les passages ne sont pas lus")
            return
        }
        #expect(found.meetings.first?.lines.first?.text == "On garde le budget pour le domaine.")

        let answers = try (search["answers"] as? [Any] ?? []).map { CoreEvent.read(try BridgeFixture.text($0)) }
        #expect(!answers.contains(nil))
        guard case .answer(let answer)? = answers[3] else {
            Issue.record("la réponse n'est pas lue")
            return
        }
        #expect(answer.state == .answered)
        #expect(answer.text == "Le budget reste à zéro.")
    }

    @Test func unEvenementInconnuEstIgnore() {
        #expect(CoreEvent.read(#"{"type":"demain"}"#) == nil)
        #expect(CoreEvent.read("pas du JSON") == nil)
    }

    @Test func ecritLesDemandesQueLeCoeurAttend() throws {
        let recorder = try BridgeFixture.requests("recorder")
        for request: CoreRequest in [.start(offsetMinutes: 60), .pause, .resume, .stop, .cut(problem: "denied"), .dismiss] {
            #expect(recorder.contains(try BridgeFixture.object(request)), "\(request)")
        }
        let settings = try BridgeFixture.requests("settings")
        for keep in KeepAudio.allCases { #expect(settings.contains(try BridgeFixture.object(.keepAudio(keep)))) }

        let organisation = try BridgeFixture.requests("organisation")
        #expect(organisation.contains(try BridgeFixture.object(.trash(meetings: ["recorded-1", "recorded-2"]))))
        #expect(organisation.contains(try BridgeFixture.object(.restore(meetings: ["recorded-2"]))))

        let search = try BridgeFixture.requests("search")
        #expect(search.contains(try BridgeFixture.object(.search(id: "s-1", text: "budget"))))

        let audio = try #require(try BridgeFixture.json("audio") as? [String: NSDictionary])
        #expect(try BridgeFixture.object(.eraseAudio(meeting: "recorded-1")) == audio["eraseAudio"])
    }
}

@Suite("Clé des réunions")
struct MeetingsKeyTests {
    @Test func tireeUneFoisPuisRelue() {
        let store = InMemoryKeyStore()
        let key = MeetingsKey.read(from: store)
        #expect(key?.count == 32)
        #expect(MeetingsKey.read(from: store) == key)
    }

    /// Une clé remplacée rendrait illisibles les réunions déjà scellées.
    @Test func uneCleIllisibleNEstJamaisRemplacee() throws {
        let store = InMemoryKeyStore()
        try store.set(Data([1, 2, 3]), for: MeetingsKey.account)
        #expect(MeetingsKey.read(from: store) == nil)
        #expect(try store.data(for: MeetingsKey.account) == Data([1, 2, 3]))
    }
}

@Suite("Moteurs prêtés au cœur")
struct LendingTests {
    private func reply(_ reply: LentEngine.Reply, to request: String, patience: TimeInterval = 5) throws -> NSDictionary {
        let lending = Lending([LentEngine(name: "essai", kind: .embedding) { _ in reply }], patience: patience) {}
        let text = lending.run(engine: "essai", request: request, sound: Data())
        return try #require(try JSONSerialization.jsonObject(with: Data(text.utf8)) as? NSDictionary)
    }

    @Test func repondCommeLeCoeurLAttend() throws {
        let engines = try #require(try BridgeFixture.json("engines") as? [String: Any])
        let replies = engines["replies"] as? [NSDictionary] ?? []
        let request = #"{"type":"embed","texts":["la démo"]}"#
        let given: [LentEngine.Reply] = [
            .heard([.init(fromMs: 0, toMs: 1200, text: "On commence."), .init(fromMs: 1200, toMs: 1900, text: "La démo d'abord.")]),
            .written("SUMMARY: Point sur la démo."), .embedded([[0.6, 0.8], [1, 0]]), .unavailable, .failed,
        ]
        #expect(try given.map { try reply($0, to: request) } == replies)
    }

    @Test func litLesDemandesDuCoeur() throws {
        let engines = try #require(try BridgeFixture.json("engines") as? [String: Any])
        let requests = try (engines["requests"] as? [Any] ?? []).map { Lending.read(try BridgeFixture.text($0), sound: Data([1, 0])) }
        #expect(requests == [
            .transcribe(sound: Data([1, 0]), language: "fr", previous: "Bonjour à tous."),
            .complete(system: "Tu écris des comptes rendus.", prompt: "Bonjour à tous.", replyTokens: 1024),
            .embed(texts: ["la démo", "le budget"]),
        ])
    }

    /// Règle produit 1 : aucun moteur du Mac ne passe par le réseau.
    @Test func aucunMoteurDistant() throws {
        let lending = Lending([LentEngine(name: "essai", kind: .speech(longestMs: 1000)) { _ in .failed }]) {}
        let offer = try #require(try JSONSerialization.jsonObject(with: Data(lending.offer.utf8)) as? [[String: Any]])
        #expect(offer.first?["remote"] as? Bool == false)
    }

    /// L'IA de Notitia d'abord : le cœur prend le premier moteur qui marche.
    @Test func leModeleDeNotitiaPasseAvantLesMoteursPretes() throws {
        let model = OfferedModel(name: "whisper-small-q5_1", runtime: "whisper",
                                 path: "/data/user/0/com.example.notitia/files/models/ggml-small-q5_1.bin", build: "42-1764460800000")
        let lending = Lending([LentEngine(name: "essai", kind: .speech(longestMs: 1000)) { _ in .failed }], models: [model]) {}
        let offer = try #require(try JSONSerialization.jsonObject(with: Data(lending.offer.utf8)) as? [NSDictionary])
        let expected = try #require(try BridgeFixture.json("models") as? [String: Any])["offer"] as? [NSDictionary]
        #expect(offer.first == expected?.first)
        #expect(offer.last?["name"] as? String == "essai")
    }

    @Test func unMoteurInconnuOuBloqueEchoue() throws {
        let stuck = Lending([LentEngine(name: "essai", kind: .embedding) { _ in
            try? await Task.sleep(for: .seconds(30))
            return .failed
        }], patience: 0.05) {}
        let request = #"{"type":"embed","texts":["a"]}"#
        #expect(stuck.run(engine: "autre", request: request, sound: Data()).contains("failed"))
        #expect(stuck.run(engine: "essai", request: request, sound: Data()).contains("failed"))
    }
}

@Suite("IA de Notitia")
struct NotitiaModelsTests {
    @Test func prendLeModeleDeLAppPuisCeluiPoseALaMain() throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "notitia-models-\(UUID().uuidString)", directoryHint: .isDirectory)
        defer { try? FileManager.default.removeItem(at: root) }
        let bundled = root.appending(path: "app", directoryHint: .isDirectory), byHand = root.appending(path: "main", directoryHint: .isDirectory)
        for folder in [bundled, byHand] { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) }
        let models = NotitiaModels(folders: [bundled, byHand], build: "1")

        // Aucun fichier : le préféré est offert quand même, pour que le cœur dise qu'il manque.
        #expect(models.offered().map(\.name) == ["whisper-small-q8_0"])

        try Data().write(to: byHand.appending(path: "ggml-small-q8_0.bin"))
        try Data().write(to: byHand.appending(path: "ggml-small-q5_1.bin"))
        try Data().write(to: bundled.appending(path: "ggml-small-q8_0.bin"))
        let offered = models.offered()
        #expect(offered.map(\.name) == ["whisper-small-q8_0", "whisper-small-q5_1"])
        #expect(offered.first?.path.contains("/app/") == true)
        #expect(offered.last?.path.contains("/main/") == true)
    }

    @Test func leCoeurDitQuiTranscritEtPourquoi() throws {
        let events = try #require(try BridgeFixture.json("models") as? [String: Any])["events"] as? [Any] ?? []
        guard case .engines(_, let speech)? = CoreEvent.read(try BridgeFixture.text(events[0])) else {
            Issue.record("les moteurs ne sont pas lus")
            return
        }
        #expect(speech == SpeechStatus(engine: "gateway-transcribe", refusal: "missing"))
        #expect(!speech.isNotitia)
        #expect(SpeechStatus(engine: "whisper-small-q8_0").isNotitia)
    }

    /// Les noms de fichier ne s'inventent pas ici : ce sont ceux que le cœur connaît.
    @Test func lesModelesSontCeuxDuCoeur() throws {
        var root = URL(filePath: #filePath)
        for _ in 0..<6 { root.deleteLastPathComponent() }
        let source = try String(contentsOf: root.appending(path: "core/src/engine/known.rs"), encoding: .utf8)
        for model in NotitiaModels.known {
            #expect(source.contains("\"\(model.name)\""))
            #expect(source.contains("\"\(model.file)\""))
        }
    }
}

/// Un cœur de test : retient ce qu'on lui demande et dit ce qu'on lui fait dire.
final class FakeCore: MeetingCore, @unchecked Sendable {
    private let lock = NSLock()
    private var said: (@Sendable (String) -> Void)?
    private var asked: [String] = []
    private var key: Data?
    private let failure: CoreFailure?
    /// La réunion entière, par identifiant.
    private let meetings: [String: String]

    init(failure: CoreFailure? = nil, meetings: [String: String] = [:]) {
        self.failure = failure
        self.meetings = meetings
    }

    var requests: [String] { lock.withLock { asked } }
    var openedWith: Data? { lock.withLock { key } }

    func say(_ event: String) { lock.withLock { said }?(event) }

    func open(directory: String, key: Data?, onEvent: @escaping @Sendable (String) -> Void) throws {
        if let failure { throw failure }
        lock.withLock {
            self.key = key
            said = onEvent
        }
    }

    func close() { lock.withLock { said = nil } }

    func meeting(_ id: String) throws -> String {
        guard let meeting = meetings[id] else { throw CoreFailure.notFound }
        return meeting
    }

    func apply(_ request: String) throws { lock.withLock { asked.append(request) } }
    func hear(track: UInt8, pcm: Data) {}
    func sound(_ id: String, fromMs: UInt64, lengthMs: UInt64) throws -> Data { Data() }
    func offer(_ offered: String, engines: any CoreEngines) throws {}
}

@MainActor
@Suite("Session du cœur")
struct CoreSessionTests {
    static let meeting = """
    {"id":"m-1","startedAt":"2026-12-20T09:00:00Z","durationMs":60000,"modifiedAt":"2026-12-20T09:01:00Z","device":"mac","title":"Point hebdo",\
    "minutes":{"type":"written","minutes":{"summary":"Le budget est validé.","decisions":["On garde le domaine."],"actions":[\
    {"id":"a-1","text":"Envoyer le devis","owner":"Lucas","due":"2026-12-24","done":false,"reminder":false}]}}}
    """

    static func session(_ core: FakeCore, in directory: URL, keys: any KeyStore = InMemoryKeyStore()) -> CoreSession {
        CoreSession(core: core, directory: directory.appending(path: "Meetings", directoryHint: .isDirectory), keyStore: keys)
    }

    /// Les événements arrivent par une file : on attend leur effet, pas une durée.
    static func eventually(_ condition: @MainActor () -> Bool) async -> Bool {
        for _ in 0..<400 {
            if condition() { return true }
            try? await Task.sleep(for: .milliseconds(10))
        }
        return false
    }

    private func folder() -> URL {
        FileManager.default.temporaryDirectory.appending(path: "notitia-core-\(UUID().uuidString)", directoryHint: .isDirectory)
    }

    @Test func ouvreAvecLaCleEtSuitLesReunions() async {
        let directory = folder(); defer { try? FileManager.default.removeItem(at: directory) }
        let core = FakeCore(meetings: ["m-1": Self.meeting]), keys = InMemoryKeyStore()
        let session = Self.session(core, in: directory, keys: keys)
        await session.open()
        #expect(session.opening == .open)
        #expect(session.canRecord)
        #expect(core.openedWith == MeetingsKey.read(from: keys))

        core.say(#"{"type":"listed","meetings":[\#(Self.meeting)]}"#)
        #expect(await Self.eventually { session.meetings.map(\.id) == ["m-1"] })
        #expect(session.wholeMeeting("m-1") == nil)
        #expect(await Self.eventually { session.wholeMeeting("m-1") != nil })

        core.say(#"{"type":"removed","meetings":["m-1"]}"#)
        #expect(await Self.eventually { session.meetings.isEmpty })
    }

    @Test func unDossierDejaOuvertSeDit() async {
        let directory = folder(); defer { try? FileManager.default.removeItem(at: directory) }
        let session = Self.session(FakeCore(failure: .broken), in: directory)
        await session.open()
        #expect(session.opening == .failed(.broken))
        // Le bouton « Enregistrer » a toujours sa réponse.
        session.send(.start(offsetMinutes: 60))
        #expect(session.recorder == .failed(problem: "unavailable"))
    }

    /// Une réunion supprimée pendant que le cœur était fermé ne revient pas, et part à l'ouverture suivante.
    @Test func uneSuppressionDueEstFaiteALOuverture() async {
        let directory = folder(); defer { try? FileManager.default.removeItem(at: directory) }
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        Self.session(FakeCore(), in: directory).delete(["m-1"])

        let core = FakeCore()
        let session = Self.session(core, in: directory)
        await session.open()
        core.say(#"{"type":"listed","meetings":[\#(Self.meeting)]}"#)
        #expect(await Self.eventually { core.requests.contains(CoreRequest.delete(meetings: ["m-1"]).json) })
        #expect(session.meetings.isEmpty)
        #expect(await Self.eventually {
            !FileManager.default.fileExists(atPath: directory.appending(path: "deletions.json").path(percentEncoded: false))
        })
    }

    @Test func uneRechercheRemplaceLaPrecedente() async {
        let directory = folder(); defer { try? FileManager.default.removeItem(at: directory) }
        let core = FakeCore()
        let session = Self.session(core, in: directory)
        await session.open()
        let first = session.search("budget"), second = session.search("devis")
        for await _ in first { Issue.record("la première recherche ne répond plus") }
        core.say(#"{"type":"found","search":"s-1","count":0,"meetings":[]}"#)
        core.say(#"{"type":"found","search":"s-2","count":0,"meetings":[]}"#)
        var replies: [CoreSession.SearchReply] = []
        for await reply in second { replies.append(reply) }
        #expect(replies == [.found(CoreFound(search: "s-2", count: 0, meetings: []))])
    }

    @Test func toutEffacerChangeLaCle() async throws {
        let directory = folder(); defer { try? FileManager.default.removeItem(at: directory) }
        let core = FakeCore(), keys = InMemoryKeyStore()
        let session = Self.session(core, in: directory, keys: keys)
        await session.open()
        let before = core.openedWith
        try await session.eraseEverything()
        #expect(session.opening == .open)
        #expect(core.openedWith != nil)
        #expect(core.openedWith != before)
    }
}

@Suite("Reprise des réunions d'avant le cœur")
struct LegacyMeetingTests {
    @Test func ecritLeFormatDuCoeurSansJamaisEcraser() throws {
        let directory = FileManager.default.temporaryDirectory.appending(path: "notitia-legacy-\(UUID().uuidString)", directoryHint: .isDirectory)
        defer { try? FileManager.default.removeItem(at: directory) }
        let id = UUID()
        let segments = [TranscriptSegment(text: "Bonjour.", start: 0, end: 2, speaker: "Lucas"),
                        TranscriptSegment(text: "Bonjour à tous.", start: 0, end: 3)]
        let meeting = try #require(LegacyMeeting(id: id, startedAt: Date(timeIntervalSince1970: 1_800_000_000), duration: 60,
                                                 title: " Point ", segments: segments))
        let file = try #require(meeting.write(into: directory))
        #expect(meeting.write(into: directory) == nil)

        let object = try #require(try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
        let written = try #require(object["meeting"] as? [String: Any])
        #expect(object["version"] as? Int == 2)
        #expect(written["title"] as? String == "Point")
        // Une ligne par instant : le cœur désigne une ligne par sa place.
        #expect((written["transcript"] as? [[String: Any]])?.compactMap { $0["atMs"] as? Int } == [0, 1])
    }

    @Test func rienAReprendreSansTexte() {
        #expect(LegacyMeeting(id: UUID(), startedAt: .now, duration: 60, title: "Vide", segments: []) == nil)
    }
}
