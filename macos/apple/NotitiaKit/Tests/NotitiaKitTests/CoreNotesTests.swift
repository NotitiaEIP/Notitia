import Foundation
import SwiftData
import Testing
@testable import NotitiaKit

@MainActor
@Suite("Réunions du cœur dans les notes", .serialized)
struct CoreNotesTests {
    private struct Opened {
        var core: FakeCore
        var session: CoreSession
        var linker: MeetingLinker
        var context: ModelContext
        var directory: URL
    }

    private func opened(listing meetings: [String] = [CoreSessionTests.meeting]) async throws -> Opened {
        let directory = FileManager.default.temporaryDirectory.appending(path: "notitia-link-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let core = FakeCore()
        let session = CoreSessionTests.session(core, in: directory)
        let context = ModelContext(try NotitiaSchema.makeContainer(inMemory: true))
        let linker = MeetingLinker(context: context, core: session)
        session.onChange = { linker.follow($0) }
        await session.open()
        core.say(#"{"type":"listed","meetings":[\#(meetings.joined(separator: ","))]}"#)
        #expect(await CoreSessionTests.eventually { session.meetings.count == meetings.count })
        return Opened(core: core, session: session, linker: linker, context: context, directory: directory)
    }

    @Test func uneReunionInconnueAUneNote() async throws {
        let opened = try await opened(); defer { try? FileManager.default.removeItem(at: opened.directory) }
        let recording = try #require(opened.linker.recording(of: "m-1"))
        #expect(recording.isInCore)
        #expect(recording.hasAudio)
        #expect(recording.note?.title == "Point hebdo")
        #expect(recording.note?.document.blocks.contains { $0.recordingID == recording.uid } == true)
    }

    @Test func supprimeeDansLeCoeurLaNoteReste() async throws {
        let opened = try await opened(); defer { try? FileManager.default.removeItem(at: opened.directory) }
        opened.core.say(#"{"type":"removed","meetings":["m-1"]}"#)
        #expect(await CoreSessionTests.eventually { opened.linker.recording(of: "m-1") == nil })
        let note = try #require(try opened.context.fetch(FetchDescriptor<Note>()).first)
        #expect(!note.document.blocks.contains { $0.kind == .transcript })
    }

    /// La corbeille de l'app fait foi : ce que le cœur a manqué lui est redit.
    @Test func laCorbeilleEstRedite() async throws {
        let opened = try await opened(); defer { try? FileManager.default.removeItem(at: opened.directory) }
        opened.linker.recording(of: "m-1")?.note?.trashedAt = .now
        opened.core.say(#"{"type":"organisation","folders":[],"meetings":{}}"#)
        #expect(await CoreSessionTests.eventually { opened.core.requests.contains(CoreRequest.trash(meetings: ["m-1"]).json) })
    }

    @Test func uneReunionDAvantEstRepriseUneFois() async throws {
        let context = ModelContext(try NotitiaSchema.makeContainer(inMemory: true))
        let directory = FileManager.default.temporaryDirectory.appending(path: "notitia-over-\(UUID().uuidString)", directoryHint: .isDirectory)
        defer { try? FileManager.default.removeItem(at: directory) }
        let note = Note(title: "Ancienne")
        let recording = Recording(uid: UUID(), localeIdentifier: "fr_FR", engineName: "Apple", consentConfirmedAt: .now)
        context.insert(note)
        context.insert(recording)
        recording.note = note
        recording.segments = [TranscriptSegment(text: "Bonjour.", start: 0, end: 2)]

        #expect(MeetingLinker.takeOver(context: context, directory: directory, keyStore: InMemoryKeyStore()).count == 1)
        #expect(MeetingLinker.takeOver(context: context, directory: directory, keyStore: InMemoryKeyStore()).isEmpty)
        #expect(!recording.segments.isEmpty, "rien n'est retiré de la base")
    }

    @Test func lesActionsDuCompteRenduRejoignentLEcranActions() async throws {
        let opened = try await opened(); defer { try? FileManager.default.removeItem(at: opened.directory) }
        let meeting = try #require(opened.session.meeting("m-1"))
        let shown = UUID()
        let items = ActionIndex.items(of: meeting, recordingID: shown, noteID: UUID(), noteTitle: "Point hebdo")
        let item = try #require(items.first)
        #expect(item.owner == "Lucas")
        #expect(item.due.map { CoreDay.text($0) } == "2026-12-24")
        #expect(item.anchorID == shown)
        #expect(item.core?.action == "a-1")
    }

    @Test func lExportEcritLeCompteRendu() async throws {
        let opened = try await opened(); defer { try? FileManager.default.removeItem(at: opened.directory) }
        let meeting = try #require(opened.session.meeting("m-1"))
        let snapshot = try ExportSnapshot.make(context: opened.context, meetings: ["m-1": meeting])
        let minutes = try #require(snapshot.recordings.first?.minutes)
        let markdown = MarkdownRenderer.render(minutes)
        #expect(markdown.contains("## Résumé\n\nLe budget est validé."))
        #expect(markdown.contains("- On garde le domaine."))
        #expect(markdown.contains("- [ ] Envoyer le devis (Lucas"))
    }
}
