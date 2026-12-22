import Foundation

/// Une action à suivre : une case à cocher d'une note (écrite à la main ou venue d'un résumé).
public struct ActionItem: Identifiable, Hashable, Sendable {
    /// Identifiant du bloc qui porte l'action.
    public var id: UUID
    public var noteID: UUID
    public var noteTitle: String
    public var noteDate: Date
    public var text: String
    public var isDone: Bool
    /// Responsable, écrit « @Nathan » ou « Nathan : » dans la ligne.
    public var owner: String?
    /// Échéance, une date écrite dans la ligne (« avant le 10/12 »).
    public var due: Date?
    /// L'action du compte rendu que le cœur tient ; `nil` pour une case à cocher de la note.
    public var core: CoreReference?

    public struct CoreReference: Hashable, Sendable {
        public var meeting: String
        public var action: String
        /// L'enregistrement qui montre cette réunion.
        public var recordingID: UUID

        public init(meeting: String, action: String, recordingID: UUID) {
            self.meeting = meeting
            self.action = action
            self.recordingID = recordingID
        }
    }

    /// Où faire défiler la note : le bloc de l'action, ou le compte rendu de la réunion.
    public var anchorID: UUID { core?.recordingID ?? id }

    public init(id: UUID, noteID: UUID, noteTitle: String, noteDate: Date, text: String, isDone: Bool,
                owner: String? = nil, due: Date? = nil, core: CoreReference? = nil) {
        self.id = id
        self.noteID = noteID
        self.noteTitle = noteTitle
        self.noteDate = noteDate
        self.text = text
        self.isDone = isDone
        self.owner = owner
        self.due = due
        self.core = core
    }

    /// Sans responsable ou sans échéance : à compléter.
    public var isIncomplete: Bool { !isDone && (owner == nil || due == nil) }
}

/// Rubrique de l'écran Actions, par échéance.
public enum ActionDueGroup: Int, CaseIterable, Sendable {
    case late, thisWeek, later, noDue

    public static func of(_ item: ActionItem, now: Date = .now, calendar: Calendar = .current) -> ActionDueGroup {
        guard let due = item.due else { return .noDue }
        let today = calendar.startOfDay(for: now)
        if due < today { return .late }
        if let limit = calendar.date(byAdding: .day, value: 7, to: today), due < limit { return .thisWeek }
        return .later
    }

    public var title: String {
        switch self {
        case .late: "En retard"
        case .thisWeek: "Cette semaine"
        case .later: "Plus tard"
        case .noDue: "Sans échéance"
        }
    }
}

/// Lit le responsable et l'échéance écrits dans une ligne d'action. Logique pure, testée.
public enum ActionParser {
    /// « Nathan : tester… » ou « Clément Dupont : … » : un ou deux mots qui commencent par une majuscule.
    // Calculées à chaque appel : une `Regex` n'est pas `Sendable`, elle ne peut pas être une constante statique.
    private static var prefixOwner: Regex<(Substring, Substring)> { /^\s*(\p{Lu}[\p{L}'-]+(?: \p{Lu}[\p{L}'-]+)?)\s*:\s+/ }
    private static var mention: Regex<(Substring, Substring)> { /@(\p{L}[\p{L}'-]*)/ }

    public static func parse(_ text: String, now: Date = .now, calendar: Calendar = .current) -> (text: String, owner: String?, due: Date?) {
        var rest = text
        var owner: String?
        if let match = rest.firstMatch(of: mention) {
            owner = String(match.1)
            rest.removeSubrange(match.range)
        } else if let match = rest.firstMatch(of: prefixOwner) {
            owner = String(match.1)
            rest.removeSubrange(match.range)
        }
        rest = rest.replacingOccurrences(of: "  ", with: " ").trimmingCharacters(in: .whitespacesAndNewlines)
        return (rest, owner, dueDate(in: rest, now: now, calendar: calendar))
    }

    private static let months = ["janv": 1, "fevr": 2, "mars": 3, "avr": 4, "mai": 5, "juin": 6, "juil": 7, "aout": 8,
                                 "sept": 9, "oct": 10, "nov": 11, "dec": 12]
    private static let weekdays = ["dimanche": 1, "lundi": 2, "mardi": 3, "mercredi": 4, "jeudi": 5, "vendredi": 6, "samedi": 7]

    /// Dates écrites en français : « 10/12 », « 10/12/2026 », « 4 déc. », « vendredi », « demain ».
    /// Sans année, c'est la prochaine fois que la date revient. Un détecteur du système dépendrait de la langue du Mac.
    static func dueDate(in text: String, now: Date, calendar: Calendar) -> Date? {
        let today = calendar.startOfDay(for: now)
        let folded = NoteSearch.fold(text)

        func upcoming(day: Int, month: Int, year: Int?) -> Date? {
            if let year { return calendar.date(from: DateComponents(year: year, month: month, day: day)) }
            let thisYear = calendar.component(.year, from: today)
            guard let date = calendar.date(from: DateComponents(year: thisYear, month: month, day: day)) else { return nil }
            // Une date passée de plus d'un mois vise l'an prochain ; plus récente, c'est un retard.
            if let monthAgo = calendar.date(byAdding: .month, value: -1, to: today), date < monthAgo {
                return calendar.date(byAdding: .year, value: 1, to: date)
            }
            return date
        }

        if let match = folded.firstMatch(of: /(\d{1,2})\/(\d{1,2})(?:\/(\d{2,4}))?/),
           let day = Int(match.1), let month = Int(match.2), (1...31).contains(day), (1...12).contains(month) {
            let year = match.3.flatMap { Int($0) }.map { $0 < 100 ? 2000 + $0 : $0 }
            return upcoming(day: day, month: month, year: year)
        }
        if let match = folded.firstMatch(of: /(\d{1,2})(?:er)? (janv|fevr|mars|avr|mai|juin|juil|aout|sept|oct|nov|dec)\p{L}*\.?(?: (\d{4}))?/),
           let day = Int(match.1), let month = months[String(match.2)] {
            return upcoming(day: day, month: month, year: match.3.flatMap { Int($0) })
        }
        let words = Set(folded.split { !$0.isLetter }.map(String.init))
        if words.contains("demain") {
            return calendar.date(byAdding: .day, value: 1, to: today)
        }
        if let weekday = weekdays.first(where: { words.contains($0.key) })?.value {
            return calendar.nextDate(after: today, matching: DateComponents(weekday: weekday), matchingPolicy: .nextTime)
        }
        return nil
    }
}

/// Rassemble les actions des notes pour l'écran Actions. Logique pure, testée.
public enum ActionIndex {
    /// Les actions du compte rendu d'une réunion, avec le responsable et l'échéance que le cœur a reconnus.
    public static func items(of meeting: CoreMeeting, recordingID: UUID, noteID: UUID, noteTitle: String,
                             calendar: Calendar = .current) -> [ActionItem] {
        (meeting.shownMinutes?.actions ?? []).map { action in
            ActionItem(id: CoreID.uuid(of: "\(meeting.id)/action/\(action.id)"), noteID: noteID, noteTitle: noteTitle,
                       noteDate: meeting.startedAt, text: action.text, isDone: action.done, owner: action.owner,
                       due: action.due.flatMap { CoreDay.date($0, calendar: calendar) },
                       core: .init(meeting: meeting.id, action: action.id, recordingID: recordingID))
        }
    }

    public static func items(in blocks: [Block], noteID: UUID, noteTitle: String, noteDate: Date) -> [ActionItem] {
        blocks.compactMap { block in
            guard block.kind == .todo else { return nil }
            // L'horodatage cliquable ajouté par un résumé renvoie à la transcription : il n'a pas sa place dans la liste.
            let text = block.text.runs
                .filter { $0.style.link == nil }
                .map(\.text)
                .joined()
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { return nil }
            let parsed = ActionParser.parse(text)
            return ActionItem(id: block.id, noteID: noteID, noteTitle: noteTitle, noteDate: noteDate, text: parsed.text,
                              isDone: block.isChecked, owner: parsed.owner, due: parsed.due)
        }
    }

    /// Actions à faire d'abord, de la réunion la plus récente à la plus ancienne, puis celles qui sont faites.
    public static func sorted(_ items: [ActionItem]) -> [ActionItem] {
        items.enumerated()
            .sorted { lhs, rhs in
                if lhs.element.isDone != rhs.element.isDone { return !lhs.element.isDone }
                if lhs.element.noteDate != rhs.element.noteDate { return lhs.element.noteDate > rhs.element.noteDate }
                return lhs.offset < rhs.offset
            }
            .map(\.element)
    }

    /// Coche ou décoche l'action `blockID` ; les autres blocs restent tels quels.
    public static func toggling(_ blocks: [Block], blockID: UUID) -> [Block] {
        blocks.map { block in
            guard block.id == blockID, block.kind == .todo else { return block }
            var copy = block
            copy.isChecked.toggle()
            return copy
        }
    }
}
