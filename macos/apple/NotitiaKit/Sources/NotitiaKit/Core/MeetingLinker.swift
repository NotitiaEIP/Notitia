import Foundation
import SwiftData

/// Montre dans la base de l'app les réunions que le cœur tient : une réunion a un `Recording`, rangé dans une note.
/// La base ne garde ni le texte ni l'audio d'une réunion du cœur, seulement de quoi la retrouver et l'afficher.
@MainActor
public struct MeetingLinker {
    public let context: ModelContext
    public let core: CoreSession

    public init(context: ModelContext, core: CoreSession) {
        self.context = context
        self.core = core
    }

    public func follow(_ change: CoreSession.Change) {
        switch change {
        case .listed:
            adoptTakenOver()
            core.meetings.forEach(show)
        case .changed(let meeting):
            show(meeting)
        case .removed(let ids):
            ids.forEach(remove)
        case .trashed(let ids):
            reconcileTrash(ids)
            return
        case .recorder:
            return
        }
        try? context.save()
    }

    public func recording(of meeting: String) -> Recording? {
        try? context.fetch(FetchDescriptor<Recording>(predicate: #Predicate { $0.meetingID == meeting })).first
    }

    // MARK: Une réunion

    private func show(_ meeting: CoreMeeting) {
        guard let recording = recording(of: meeting.id) else {
            // La prise en cours a déjà son enregistrement, que `RecordingController` relie à la réunion.
            if core.recorder.take?.meeting != meeting.id { create(meeting) }
            return
        }
        guard recording.isInCore else { return }
        let hasAudio = meeting.audioErasedAt == nil && meeting.durationMs > 0
        if recording.duration != meeting.duration { recording.duration = meeting.duration }
        if recording.hasAudio != hasAudio { recording.hasAudio = hasAudio }
        if recording.audioDeletedAt != meeting.audioErasedAt { recording.audioDeletedAt = meeting.audioErasedAt }
    }

    /// Une réunion que l'app ne connaît pas : l'app s'est arrêtée avant de noter son lien, par exemple.
    private func create(_ meeting: CoreMeeting) {
        let title = meeting.title ?? "Réunion du " + meeting.startedAt.formatted(date: .abbreviated, time: .shortened)
        let recording = Recording(uid: CoreID.recordingID(of: meeting.id), localeIdentifier: "fr_FR", engineName: "Notitia",
                                  consentConfirmedAt: meeting.startedAt)
        recording.meetingID = meeting.id
        recording.createdAt = meeting.startedAt
        let note = Note(title: title, document: NoteDocument(blocks: [Block(), Block(kind: .transcript, recordingID: recording.uid)]))
        note.createdAt = meeting.startedAt
        if core.trashed.contains(meeting.id) { note.trashedAt = .now }
        context.insert(note)
        context.insert(recording)
        recording.note = note
        show(meeting)
    }

    /// Le cœur a supprimé une réunion : son enregistrement part, les notes prises à côté restent.
    private func remove(_ meeting: String) {
        guard let recording = recording(of: meeting) else { return }
        guard recording.isInCore else {
            recording.meetingID = nil
            return
        }
        if let note = recording.note {
            let uid = recording.uid
            var document = note.document
            document.blocks.removeAll { $0.kind == .transcript && $0.recordingID == uid }
            if document.blocks.isEmpty { document.blocks = [Block()] }
            note.document = document
        }
        context.delete(recording)
    }

    // MARK: Corbeille

    /// La corbeille de l'app fait foi : un geste fait pendant que le cœur était fermé est refait ici.
    private func reconcileTrash(_ trashed: Set<String>) {
        let linked = (try? context.fetch(FetchDescriptor<Recording>(predicate: #Predicate { $0.meetingID != nil }))) ?? []
        var toTrash: [String] = [], toRestore: [String] = []
        for recording in linked {
            guard let meeting = recording.meetingID, let note = recording.note, core.meeting(meeting) != nil else { continue }
            if note.isTrashed, !trashed.contains(meeting) { toTrash.append(meeting) }
            if !note.isTrashed, trashed.contains(meeting) { toRestore.append(meeting) }
        }
        if !toTrash.isEmpty { core.send(.trash(meetings: toTrash)) }
        if !toRestore.isEmpty { core.send(.restore(meetings: toRestore)) }
    }

    // MARK: Reprendre les réunions d'avant le cœur

    /// Écrit pour le cœur un fichier par réunion d'avant lui, avant de l'ouvrir : il les lit, les scelle, et elles entrent
    /// dans sa recherche et ses comptes rendus. Rien n'est retiré de la base ni du coffre audio.
    ///
    /// Une réunion déjà liée, sans texte ou à la corbeille est laissée ; un fichier déjà là n'est jamais remplacé. Sans clé,
    /// rien ne s'écrit : le cœur ne pourrait pas sceller ces fichiers, qui resteraient en clair.
    /// Rend les fichiers écrits : si le cœur ne s'ouvre pas, ils sont à effacer, car lui seul les scelle.
    public static func takeOver(context: ModelContext, directory: URL, keyStore: any KeyStore) -> [URL] {
        let waiting = (try? context.fetch(FetchDescriptor<Recording>(predicate: #Predicate { $0.meetingID == nil }))) ?? []
        let files = waiting.compactMap { recording -> LegacyMeeting? in
            guard let note = recording.note, !note.isTrashed else { return nil }
            return LegacyMeeting(id: recording.uid, startedAt: recording.createdAt, duration: recording.duration,
                                 title: note.title, segments: recording.namedTranscript(from: nil))
        }
        guard !files.isEmpty, MeetingsKey.read(from: keyStore) != nil else { return [] }
        return files.compactMap { $0.write(into: directory) }
    }

    /// Relie les réunions reprises une fois que le cœur les a listées, et pas avant : sinon la prochaine ouverture réessaie.
    private func adoptTakenOver() {
        let waiting = (try? context.fetch(FetchDescriptor<Recording>(predicate: #Predicate { $0.meetingID == nil }))) ?? []
        let known = Set(core.meetings.map(\.id))
        for recording in waiting where !recording.segmentsData.isEmpty {
            let id = LegacyMeeting.name(recording.uid)
            if known.contains(id) { recording.meetingID = id }
        }
    }
}
