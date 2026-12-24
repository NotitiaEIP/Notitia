import Foundation

// Les messages du pont, tels que le cœur les écrit et les lit. `core/tests/fixtures/bridge/` en garde un exemple de
// chaque, que les tests de NotitiaKit relisent : un champ renommé d'un côté se voit de l'autre.

// MARK: - Réunion

/// Une réunion du cœur. Sans ses lignes dans la liste ; `transcript` n'est rempli que par `MeetingCore.meeting`.
public struct CoreMeeting: Decodable, Equatable, Identifiable, Sendable {
    public var id: String
    public var startedAt: Date
    public var durationMs: Int
    /// Jusqu'où l'audio a été entendu. `nil` une fois la transcription entière.
    public var transcribedMs: Int?
    public var audioErasedAt: Date?
    public var title: String?
    public var speakers: [String]
    public var edited: Edited
    public var minutes: Minutes
    public var transcript: [Line]

    /// Ce que l'utilisateur a retapé par-dessus le texte du cœur.
    public struct Edited: Decodable, Equatable, Sendable {
        public var summary: String?
        public var decisions: [String]?
        public var lines: [String: String]?

        public init(summary: String? = nil, decisions: [String]? = nil, lines: [String: String]? = nil) {
            self.summary = summary
            self.decisions = decisions
            self.lines = lines
        }
    }

    public struct Line: Decodable, Equatable, Sendable {
        public var atMs: Int
        /// `nil` : un passage que le moteur n'a pas su transcrire.
        public var text: String?
        public var speaker: String?
    }

    public enum Minutes: Equatable, Sendable {
        case writing
        case written(Written)
        case failed
        /// Jamais écrit : une réunion d'avant le cœur. `rewrite` le demande.
        case unavailable
    }

    public struct Written: Decodable, Equatable, Sendable {
        public var summary: String
        public var decisions: [String]
        public var actions: [Action]
    }

    public struct Action: Decodable, Equatable, Identifiable, Sendable {
        public var id: String
        public var text: String
        public var owner: String?
        /// Un jour du calendrier, « 2026-11-14 ».
        public var due: String?
        public var done: Bool
        public var source: Source?

        public struct Source: Decodable, Equatable, Sendable {
            public var quote: String
            public var atMs: Int?
        }
    }

    enum CodingKeys: String, CodingKey {
        case id, startedAt, durationMs, transcribedMs, audioErasedAt, title, speakers, edited, minutes, transcript
    }

    enum MinutesKeys: String, CodingKey {
        case type, minutes
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        startedAt = try values.decode(Date.self, forKey: .startedAt)
        durationMs = try values.decode(Int.self, forKey: .durationMs)
        transcribedMs = try values.decodeIfPresent(Int.self, forKey: .transcribedMs)
        audioErasedAt = try values.decodeIfPresent(Date.self, forKey: .audioErasedAt)
        title = try values.decodeIfPresent(String.self, forKey: .title)
        speakers = try values.decodeIfPresent([String].self, forKey: .speakers) ?? []
        edited = try values.decodeIfPresent(Edited.self, forKey: .edited) ?? Edited()
        transcript = try values.decodeIfPresent([Line].self, forKey: .transcript) ?? []
        let state = try values.nestedContainer(keyedBy: MinutesKeys.self, forKey: .minutes)
        switch try state.decode(String.self, forKey: .type) {
        case "writing": minutes = .writing
        case "written": minutes = .written(try state.decode(Written.self, forKey: .minutes))
        case "failed": minutes = .failed
        default: minutes = .unavailable
        }
    }

    // MARK: Ce que l'app affiche

    public var duration: TimeInterval { Double(durationMs) / 1000 }

    /// Le compte rendu, avec les corrections de l'utilisateur. `nil` tant qu'il n'est pas écrit.
    public var shownMinutes: Written? {
        guard case .written(var written) = minutes else { return nil }
        written.summary = edited.summary ?? written.summary
        written.decisions = edited.decisions ?? written.decisions
        return written
    }

    /// Les lignes de la transcription, sous la forme que l'app affiche déjà. L'identifiant d'une ligne ne dépend que
    /// de la réunion et de sa place dans l'audio : il reste le même d'une lecture à l'autre.
    ///
    /// Le cœur ne garde que le début d'une ligne : elle finit où commence la suivante, même si celle-ci est vide.
    public var segments: [TranscriptSegment] {
        transcript.enumerated().compactMap { index, line in
            guard let text = edited.lines?[String(line.atMs)] ?? line.text, !text.isEmpty else { return nil }
            let next = index + 1 < transcript.count ? transcript[index + 1].atMs : max(durationMs, line.atMs)
            return TranscriptSegment(id: Self.lineID(meeting: id, atMs: line.atMs), text: text,
                                     start: Double(line.atMs) / 1000, end: Double(max(next, line.atMs)) / 1000,
                                     speaker: line.speaker.map(Self.speakerLabel))
        }
    }

    /// Un numéro devient le libellé neutre de l'app ; un nom reste tel quel.
    static func speakerLabel(_ speaker: String) -> String {
        Int(speaker) == nil ? speaker : "Locuteur \(speaker)"
    }

    static func lineID(meeting: String, atMs: Int) -> UUID {
        CoreID.uuid(of: "\(meeting)/\(atMs)")
    }
}

/// Fait le lien entre un identifiant du cœur (un texte) et un `UUID` de l'app.
public enum CoreID {
    /// L'`uid` de l'enregistrement qui montre cette réunion. Le cœur tire des UUID ; une réunion venue d'ailleurs peut
    /// porter un autre nom, dont on tire toujours le même `UUID`.
    public static func recordingID(of meeting: String) -> UUID {
        UUID(uuidString: meeting) ?? uuid(of: meeting)
    }

    /// Un `UUID` tiré d'un texte, toujours le même. FNV-1a deux fois : il distingue, il ne protège rien.
    static func uuid(of text: String) -> UUID {
        func hash(_ seed: UInt64) -> UInt64 {
            text.utf8.reduce(seed) { ($0 ^ UInt64($1)) &* 0x0000_0100_0000_01b3 }
        }
        var bytes = [hash(0xcbf2_9ce4_8422_2325), hash(0x6c62_272e_07bb_0142)].flatMap { value in
            (0..<8).map { UInt8(truncatingIfNeeded: value >> (56 - 8 * $0)) }
        }
        bytes[6] = bytes[6] & 0x0f | 0x80 // version 8 : un usage propre à l'app
        bytes[8] = bytes[8] & 0x3f | 0x80
        return UUID(uuid: (bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
                           bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]))
    }
}

/// Où en est une réunion (docs/adr/0025). Absent : elle est prête.
public enum CoreStage: Decodable, Equatable, Sendable {
    case hearing(heardMs: Int, leftMs: Int?)
    case waitingToHear
    case writing
    case waitingToWrite
    /// Un autre appareil a encore à la transcrire ou à écrire son compte rendu.
    case elsewhere
    case failed
    case neverWritten
    case nothingHeard
    case unknown

    enum CodingKeys: String, CodingKey {
        case type, heardMs, leftMs
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        self = switch try values.decode(String.self, forKey: .type) {
        case "hearing": .hearing(heardMs: try values.decodeIfPresent(Int.self, forKey: .heardMs) ?? 0,
                                 leftMs: try values.decodeIfPresent(Int.self, forKey: .leftMs))
        case "waitingToHear": .waitingToHear
        case "writing": .writing
        case "waitingToWrite": .waitingToWrite
        case "elsewhere": .elsewhere
        case "failed": .failed
        case "neverWritten": .neverWritten
        case "nothingHeard": .nothingHeard
        default: .unknown
        }
    }
}

// MARK: - Enregistreur

public enum CoreRecorderState: Equatable, Sendable {
    case idle
    case failed(problem: String)
    case recording(CoreTake, level: Float)
    case paused(CoreTake)
    /// Le micro s'est coupé : ce qui est enregistré est gardé, `resume` reprend.
    case interrupted(CoreTake)

    public var take: CoreTake? {
        switch self {
        case .idle, .failed: nil
        case .recording(let take, _), .paused(let take), .interrupted(let take): take
        }
    }
}

/// La prise en cours.
public struct CoreTake: Equatable, Sendable {
    /// `nil` tant que rien n'est écrit.
    public var meeting: String?
    public var recordedMs: Int

    public init(meeting: String?, recordedMs: Int) {
        self.meeting = meeting
        self.recordedMs = recordedMs
    }
}

// MARK: - Recherche

/// Les passages qui disent ce qu'on cherche, réunion par réunion.
public struct CoreFound: Decodable, Equatable, Sendable {
    public var search: String
    public var count: Int
    public var meetings: [Hit]

    public struct Hit: Decodable, Equatable, Sendable {
        public var meeting: String
        public var count: Int
        public var lines: [Line]
    }

    public struct Line: Decodable, Equatable, Sendable {
        public var atMs: Int
        public var said: [Said]

        public var text: String { said.map(\.text).joined() }
    }

    public struct Said: Decodable, Equatable, Sendable {
        public var text: String
    }
}

/// La réponse du cœur à une question, avec les phrases sur lesquelles elle s'appuie.
public struct CoreAnswer: Decodable, Equatable, Sendable {
    public var search: String
    public var state: State
    public var parts: [Part]
    public var sources: [Source]

    public enum State: String, Decodable, Sendable {
        case unavailable, looking, writing, answered, nothing, failed

        /// Plus rien ne viendra pour cette question.
        public var isOver: Bool { self != .looking && self != .writing }
    }

    public struct Part: Decodable, Equatable, Hashable, Sendable {
        public var text: String
        /// Rang de la phrase citée dans `sources`.
        public var source: Int?
    }

    public struct Source: Decodable, Equatable, Hashable, Sendable {
        public var meeting: String
        public var atMs: Int
        public var text: String
    }

    enum CodingKeys: String, CodingKey {
        case search, state, parts, sources
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        search = try values.decode(String.self, forKey: .search)
        state = try values.decode(State.self, forKey: .state)
        parts = try values.decodeIfPresent([Part].self, forKey: .parts) ?? []
        sources = try values.decodeIfPresent([Source].self, forKey: .sources) ?? []
    }

    public var text: String { parts.map(\.text).joined() }
}

// MARK: - Réglages

/// Combien de temps l'audio d'une réunion reste une fois transcrite. Le cœur garde ce choix et l'applique ;
/// 30 jours est le plus long (règle produit 5).
public enum KeepAudio: String, Codable, CaseIterable, Identifiable, Sendable {
    case untilHeard, day, week, month

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .untilHeard: "Jusqu'à la transcription"
        case .day: "1 jour"
        case .week: "1 semaine"
        case .month: "30 jours"
        }
    }

    public var days: Int {
        switch self {
        case .untilHeard: 0
        case .day: 1
        case .week: 7
        case .month: 30
        }
    }
}

// MARK: - Événements

/// Ce que le cœur dit. Un type que cette app ne connaît pas encore est ignoré.
public enum CoreEvent: Equatable, Sendable {
    case listed([CoreMeeting], stages: [String: CoreStage])
    case changed(CoreMeeting, at: Int, stage: CoreStage?)
    case removed([String])
    /// Les réunions dont le fichier est en retard sur l'écran, après une écriture ratée.
    case unsaved(Set<String>)
    case stages([String: CoreStage])
    case recorder(CoreRecorderState)
    /// Vrai si le cœur a de quoi répondre à une question.
    case engines(canAsk: Bool, speech: SpeechStatus)
    case settings(KeepAudio)
    case found(CoreFound)
    case answer(CoreAnswer)
    /// Les réunions que le cœur tient à la corbeille.
    case trashed(Set<String>)

    /// `nil` : un événement inconnu ou illisible, sans rien en dire dans un journal.
    public static func read(_ text: String) -> CoreEvent? {
        try? CoreJSON.decoder.decode(Wire.self, from: Data(text.utf8)).event
    }

    private struct Wire: Decodable {
        var event: CoreEvent?

        enum Keys: String, CodingKey {
            case type, meetings, meeting, stages, stage, at, keepAudio, text, embedding, speech, refused
            case state, problem, recordedMs, level
        }

        struct Named: Decodable {
            var name: String
            /// Pour un moteur refusé seulement.
            var why: String?
        }

        struct Filed: Decodable {
            var trashedAt: Date?
        }

        init(from decoder: any Decoder) throws {
            let values = try decoder.container(keyedBy: Keys.self)
            switch try values.decode(String.self, forKey: .type) {
            case "listed":
                event = .listed(try values.decode([CoreMeeting].self, forKey: .meetings),
                                stages: try values.decodeIfPresent([String: CoreStage].self, forKey: .stages) ?? [:])
            case "changed":
                event = .changed(try values.decode(CoreMeeting.self, forKey: .meeting), at: try values.decode(Int.self, forKey: .at),
                                 stage: try values.decodeIfPresent(CoreStage.self, forKey: .stage))
            case "removed":
                event = .removed(try values.decode([String].self, forKey: .meetings))
            case "unsaved":
                event = .unsaved(Set(try values.decode([String].self, forKey: .meetings)))
            case "stages":
                event = .stages(try values.decode([String: CoreStage].self, forKey: .meetings))
            case "recorder":
                event = try Self.recorder(values).map(CoreEvent.recorder)
            case "engines":
                let text = try values.decode([Named].self, forKey: .text)
                let embedding = try values.decode([Named].self, forKey: .embedding)
                let speech = try values.decode([Named].self, forKey: .speech)
                let refused = try values.decodeIfPresent([Named].self, forKey: .refused) ?? []
                event = .engines(canAsk: !text.isEmpty && !embedding.isEmpty,
                                 speech: SpeechStatus(engine: speech.first?.name,
                                                      refusal: refused.first { NotitiaModels.isNotitia($0.name) }?.why))
            case "settings":
                event = .settings(try values.decode(KeepAudio.self, forKey: .keepAudio))
            case "found":
                event = .found(try CoreFound(from: decoder))
            case "answer":
                event = .answer(try CoreAnswer(from: decoder))
            case "organisation":
                let filed = try values.decode([String: Filed].self, forKey: .meetings)
                event = .trashed(Set(filed.filter { $0.value.trashedAt != nil }.keys))
            default:
                event = nil
            }
        }

        private static func recorder(_ values: KeyedDecodingContainer<Keys>) throws -> CoreRecorderState? {
            let take = CoreTake(meeting: try values.decodeIfPresent(String.self, forKey: .meeting),
                                recordedMs: try values.decodeIfPresent(Int.self, forKey: .recordedMs) ?? 0)
            switch try values.decode(String.self, forKey: .state) {
            case "idle": return .idle
            case "failed": return .failed(problem: try values.decode(String.self, forKey: .problem))
            case "recording": return .recording(take, level: try values.decodeIfPresent(Float.self, forKey: .level) ?? 0)
            case "paused": return .paused(take)
            case "interrupted": return .interrupted(take)
            default: return nil
            }
        }
    }
}

// MARK: - Demandes

/// Une demande au cœur. Il répond par des événements.
public enum CoreRequest: Equatable, Sendable {
    /// `offsetMinutes` : l'avance du fuseau du Mac sur UTC.
    case start(offsetMinutes: Int)
    case pause, resume, stop, dismiss
    /// Le micro s'est coupé.
    case cut(problem: String)
    case rename(meeting: String, title: String)
    case setDone(meeting: String, action: String, done: Bool)
    case setOwner(meeting: String, action: String, owner: String?)
    /// `due` et `today` : des jours du calendrier. Le cœur compte le dernier jour permis depuis `today`.
    case setDue(meeting: String, action: String, due: String?, today: String)
    case delete(meetings: [String])
    case trash(meetings: [String])
    case restore(meetings: [String])
    /// Le compte rendu de nouveau dû, après un échec ou pour une réunion d'avant le cœur.
    case rewrite(meeting: String)
    /// Efface maintenant l'audio d'une réunion ; son texte reste.
    case eraseAudio(meeting: String)
    /// Efface l'audio qui dépasse ce que l'utilisateur garde.
    case tidy
    case keepAudio(KeepAudio)
    case search(id: String, text: String)
    case stopSearch

    public var json: String {
        let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    private var object: [String: Any] {
        switch self {
        case .start(let offset): ["type": "start", "tracks": 1, "offsetMinutes": offset]
        case .pause: ["type": "pause"]
        case .resume: ["type": "resume"]
        case .stop: ["type": "stop"]
        case .dismiss: ["type": "dismiss"]
        case .cut(let problem): ["type": "cut", "problem": problem]
        case .rename(let meeting, let title):
            Self.edit(meeting, ["type": "rename", "title": title])
        case .setDone(let meeting, let action, let done):
            Self.edit(meeting, ["type": "setDone", "action": action, "done": done])
        case .setOwner(let meeting, let action, let owner):
            Self.edit(meeting, ["type": "setOwner", "action": action], "owner", owner)
        case .setDue(let meeting, let action, let due, let today):
            Self.edit(meeting, ["type": "setDue", "action": action, "today": today], "due", due)
        case .delete(let meetings): ["type": "delete", "meetings": meetings]
        case .trash(let meetings): ["type": "organise", "change": ["type": "trash", "meetings": meetings] as [String: Any]]
        case .restore(let meetings): ["type": "organise", "change": ["type": "restore", "meetings": meetings] as [String: Any]]
        case .rewrite(let meeting): ["type": "rewrite", "meeting": meeting]
        case .eraseAudio(let meeting): ["type": "eraseAudio", "meeting": meeting]
        case .tidy: ["type": "tidy"]
        case .keepAudio(let keep): ["type": "settings", "keepAudio": keep.rawValue]
        case .search(let id, let text): ["type": "search", "search": id, "text": text]
        case .stopSearch: ["type": "stopSearch"]
        }
    }

    /// Une valeur absente se retire : le cœur la lit comme « sans responsable », « sans échéance ».
    private static func edit(_ meeting: String, _ change: [String: Any], _ key: String? = nil, _ value: String? = nil) -> [String: Any] {
        var change = change
        if let key, let value { change[key] = value }
        return ["type": "edit", "meeting": meeting, "edit": change]
    }
}

// MARK: - Dates

public enum CoreJSON {
    public static var decoder: JSONDecoder {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .custom { decoder in
            let container = try decoder.singleValueContainer()
            let text = try container.decode(String.self)
            guard let date = date(text) else {
                throw DecodingError.dataCorruptedError(in: container, debugDescription: "not an RFC 3339 instant")
            }
            return date
        }
        return decoder
    }

    /// Un instant RFC 3339. Le cœur écrit jusqu'au milliardième de seconde, que les formats de Foundation refusent :
    /// la fraction est lue à part.
    public static func date(_ text: String) -> Date? {
        var whole = text
        var fraction = 0.0
        if let dot = text.firstIndex(of: ".") {
            let digits = text[text.index(after: dot)...].prefix { $0.isASCII && $0.isNumber }
            guard let read = Double("0." + digits) else { return nil }
            fraction = read
            whole.removeSubrange(dot..<digits.endIndex)
        }
        guard let date = try? Date(whole, strategy: .iso8601) else { return nil }
        return date.addingTimeInterval(fraction)
    }

    public static func text(_ date: Date) -> String { date.formatted(.iso8601) }
}

/// Un jour du calendrier, « 2026-11-14 », tel que le cœur l'écrit, et la date de l'app qui commence ce jour.
public enum CoreDay {
    public static func date(_ day: String, calendar: Calendar = .current) -> Date? {
        let parts = day.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        return gregorian(calendar).date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
    }

    public static func text(_ date: Date, calendar: Calendar = .current) -> String {
        let day = gregorian(calendar).dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", day.year ?? 0, day.month ?? 0, day.day ?? 0)
    }

    /// Le cœur compte en grégorien, quel que soit le calendrier du Mac.
    private static func gregorian(_ calendar: Calendar) -> Calendar {
        var gregorian = Calendar(identifier: .gregorian)
        gregorian.timeZone = calendar.timeZone
        return gregorian
    }
}
