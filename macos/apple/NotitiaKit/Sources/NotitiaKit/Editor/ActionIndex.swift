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

    public init(id: UUID, noteID: UUID, noteTitle: String, noteDate: Date, text: String, isDone: Bool,
                owner: String? = nil, due: Date? = nil) {
        self.id = id
        self.noteID = noteID
        self.noteTitle = noteTitle
        self.noteDate = noteDate
        self.text = text
        self.isDone = isDone
        self.owner = owner
        self.due = due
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

    public static func parse(_ text: String) -> (text: String, owner: String?, due: Date?) {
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
        return (rest, owner, dueDate(in: rest))
    }

    static func dueDate(in text: String) -> Date? {
        guard let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.date.rawValue) else { return nil }
        return detector.firstMatch(in: text, range: NSRange(text.startIndex..., in: text))?.date
    }
}

/// Rassemble les actions des notes pour l'écran Actions. Logique pure, testée.
public enum ActionIndex {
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
