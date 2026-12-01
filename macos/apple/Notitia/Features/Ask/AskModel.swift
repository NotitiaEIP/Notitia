import Foundation
import NotitiaKit
import Observation
import SwiftData

/// Une conversation de « Demander à Notitia ». Gardée en mémoire le temps de la session :
/// la garder sur le disque demandera un modèle SwiftData, donc une migration.
struct AskConversation: Identifiable, Hashable {
    var id = UUID()
    var createdAt = Date.now
    var exchanges: [AskExchange] = []

    var title: String { exchanges.first?.question ?? String(localized: "Nouvelle conversation") }
}

struct AskExchange: Identifiable, Hashable {
    var id = UUID()
    var question: String
    var sources: [AskSource]
}

/// Passage d'une note qui répond à la question, cité tel quel.
struct AskSource: Identifiable, Hashable {
    var id: UUID { noteID }
    var noteID: UUID
    var noteTitle: String
    var date: Date
    var passage: String
    var isMeeting: Bool
}

@Observable
final class AskModel {
    private(set) var conversations: [AskConversation] = []
    var selectedID: UUID?
    var draft = ""

    static let maxSources = 5

    var selected: AskConversation? { conversations.first { $0.id == selectedID } }

    func newConversation() {
        if let selected, selected.exchanges.isEmpty { return }
        let conversation = AskConversation()
        conversations.insert(conversation, at: 0)
        selectedID = conversation.id
    }

    /// Cherche dans les notes et la transcription des réunions, sur ce Mac uniquement.
    func ask(_ question: String, in context: ModelContext) {
        let question = question.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !question.isEmpty else { return }
        if selected == nil { newConversation() }
        guard let index = conversations.firstIndex(where: { $0.id == selectedID }) else { return }

        let terms = QuestionSearch.terms(question)
        let notes = (try? context.fetch(FetchDescriptor<Note>(predicate: #Predicate { $0.trashedAt == nil }))) ?? []
        let sources = notes
            .compactMap { note -> (AskSource, Int)? in
                let transcript = note.recordings
                    .sorted { $0.createdAt < $1.createdAt }
                    .flatMap(\.namedSegments)
                    .map { segment in segment.speaker.map { "\($0) : \(segment.text)" } ?? segment.text }
                    .joined(separator: "\n")
                guard let match = QuestionSearch.match(title: note.title, body: note.plainText + "\n" + transcript, terms: terms) else {
                    return nil
                }
                let date = note.recordings.map(\.createdAt).min() ?? note.createdAt
                return (AskSource(noteID: note.uid, noteTitle: note.displayTitle, date: date, passage: match.passage,
                                  isMeeting: note.hasRecording), match.score)
            }
            .sorted { $0.1 != $1.1 ? $0.1 > $1.1 : $0.0.date > $1.0.date }
            .prefix(Self.maxSources)
            .map(\.0)

        conversations[index].exchanges.append(AskExchange(question: question, sources: Array(sources)))
        draft = ""
    }
}
