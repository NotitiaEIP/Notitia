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

    public init(id: UUID, noteID: UUID, noteTitle: String, noteDate: Date, text: String, isDone: Bool) {
        self.id = id
        self.noteID = noteID
        self.noteTitle = noteTitle
        self.noteDate = noteDate
        self.text = text
        self.isDone = isDone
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
            return ActionItem(id: block.id, noteID: noteID, noteTitle: noteTitle, noteDate: noteDate, text: text, isDone: block.isChecked)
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
