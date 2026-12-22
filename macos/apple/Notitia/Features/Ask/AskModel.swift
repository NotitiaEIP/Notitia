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
    /// Réponse rédigée par le cœur à partir des réunions ; `nil` s'il n'en a pas donné.
    var answer: String?
    var isSearching = false
    var sources: [AskSource]
}

/// Passage d'une note ou d'une réunion qui répond à la question, cité tel quel.
struct AskSource: Identifiable, Hashable {
    var id: String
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

    @ObservationIgnored private var searching: Task<Void, Never>?

    static let maxSources = 5

    var selected: AskConversation? { conversations.first { $0.id == selectedID } }

    func newConversation() {
        if let selected, selected.exchanges.isEmpty { return }
        let conversation = AskConversation()
        conversations.insert(conversation, at: 0)
        selectedID = conversation.id
    }

    /// Le cœur répond à partir des réunions ; l'app cherche dans les notes écrites. Tout se passe sur ce Mac.
    func ask(_ question: String, in workspace: Workspace) {
        let question = question.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !question.isEmpty else { return }
        if selected == nil { newConversation() }
        guard let index = conversations.firstIndex(where: { $0.id == selectedID }) else { return }

        let exchange = AskExchange(question: question, isSearching: true, sources: [])
        conversations[index].exchanges.append(exchange)
        draft = ""

        searching?.cancel()
        searching = Task {
            var fromMeetings: [AskSource] = []
            var answered = false
            for await reply in workspace.services.core.search(question) {
                switch reply {
                case .answer(let answer):
                    fromMeetings = Self.sources(answer.sources.map { ($0.meeting, $0.atMs, $0.text) }, in: workspace)
                    answered = answer.state == .answered
                    update(exchange.id) {
                        $0.sources = fromMeetings
                        if answered { $0.answer = answer.text }
                    }
                case .found(let found):
                    fromMeetings = Self.sources(found.meetings.compactMap { hit in hit.lines.first.map { (hit.meeting, $0.atMs, $0.text) } }, in: workspace)
                }
            }
            // Sans modèle de langue, ou sans réponse : au moins les passages qui contiennent les mots de la question.
            if !answered, fromMeetings.isEmpty, !Task.isCancelled {
                fromMeetings = await Self.passages(for: QuestionSearch.terms(question), in: workspace)
            }
            let fromNotes = Self.notes(for: question, in: workspace.context)
            update(exchange.id) {
                $0.isSearching = false
                $0.sources = Array((fromMeetings + fromNotes).prefix(Self.maxSources))
            }
        }
    }

    private func update(_ id: UUID, _ change: (inout AskExchange) -> Void) {
        for conversation in conversations.indices {
            if let exchange = conversations[conversation].exchanges.firstIndex(where: { $0.id == id }) {
                change(&conversations[conversation].exchanges[exchange])
            }
        }
    }

    // MARK: Réunions

    private static func sources(_ said: [(meeting: String, atMs: Int, text: String)], in workspace: Workspace) -> [AskSource] {
        said.compactMap { said in
            guard let note = workspace.note(ofMeeting: said.meeting), let meeting = workspace.services.core.meeting(said.meeting) else { return nil }
            return AskSource(id: "\(said.meeting)/\(said.atMs)", noteID: note.uid, noteTitle: note.displayTitle,
                             date: meeting.startedAt, passage: said.text, isMeeting: true)
        }
    }

    /// Les réunions qui disent le plus de mots de la question.
    private static func passages(for terms: [String], in workspace: Workspace) async -> [AskSource] {
        var hits: [String: (count: Int, atMs: Int, text: String)] = [:]
        for term in terms.prefix(4) {
            for await reply in workspace.services.core.search(term) {
                guard case .found(let found) = reply else { continue }
                for hit in found.meetings {
                    guard let line = hit.lines.first else { continue }
                    let kept = hits[hit.meeting]
                    hits[hit.meeting] = ((kept?.count ?? 0) + 1, kept?.atMs ?? line.atMs, kept?.text ?? line.text)
                }
            }
        }
        let best = hits.sorted { $0.value.count != $1.value.count ? $0.value.count > $1.value.count : $0.key < $1.key }
        return sources(best.map { ($0.key, $0.value.atMs, $0.value.text) }, in: workspace)
    }

    // MARK: Notes écrites

    private static func notes(for question: String, in context: ModelContext) -> [AskSource] {
        let terms = QuestionSearch.terms(question)
        let notes = (try? context.fetch(FetchDescriptor<Note>(predicate: #Predicate { $0.trashedAt == nil }))) ?? []
        return notes
            .compactMap { note -> (AskSource, Int)? in
                // Une réunion que le cœur n'a pas reprise (sans clé, par exemple) reste cherchée ici.
                let transcript = note.recordings
                    .filter { $0.meetingID == nil }
                    .sorted { $0.createdAt < $1.createdAt }
                    .flatMap { $0.namedTranscript(from: nil) }
                    .map { segment in segment.speaker.map { "\($0) : \(segment.text)" } ?? segment.text }
                    .joined(separator: "\n")
                guard let match = QuestionSearch.match(title: note.title, body: note.plainText + "\n" + transcript, terms: terms) else {
                    return nil
                }
                let date = note.recordings.map(\.createdAt).min() ?? note.createdAt
                return (AskSource(id: note.uid.uuidString, noteID: note.uid, noteTitle: note.displayTitle, date: date, passage: match.passage,
                                  isMeeting: note.hasRecording), match.score)
            }
            .sorted { $0.1 != $1.1 ? $0.1 > $1.1 : $0.0.date > $1.0.date }
            .map(\.0)
    }
}
