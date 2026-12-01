import Foundation
import Testing
@testable import NotitiaKit

@Suite("Actions et rubriques de la liste")
struct ActionIndexTests {
    private let noteID = UUID()

    @Test func neGardeQueLesCasesACocher() {
        let blocks = [
            Block(kind: .heading3, text: "Actions"),
            Block(kind: .todo, text: "Préparer la démo", isChecked: true),
            Block(kind: .bulleted, text: "Une idée"),
            Block(kind: .todo, text: "   "),
        ]
        let items = ActionIndex.items(in: blocks, noteID: noteID, noteTitle: "Sprint 4", noteDate: .now)
        #expect(items.map(\.text) == ["Préparer la démo"])
        #expect(items[0].isDone)
        #expect(items[0].id == blocks[1].id)
    }

    @Test func retireLHorodatageDuResume() {
        let block = Block(kind: .todo, text: RichText(runs: [
            TextRun("Envoyer le compte rendu"),
            TextRun(" "),
            TextRun("00:17", style: TextStyle(link: "notitia://recording/x?t=17")),
        ]))
        let items = ActionIndex.items(in: [block], noteID: noteID, noteTitle: "", noteDate: .now)
        #expect(items.first?.text == "Envoyer le compte rendu")
    }

    @Test func aFaireDAbordPuisLesPlusRecentes() {
        let old = Date(timeIntervalSince1970: 0), recent = Date(timeIntervalSince1970: 1000)
        let items = [
            ActionItem(id: UUID(), noteID: noteID, noteTitle: "", noteDate: recent, text: "faite", isDone: true),
            ActionItem(id: UUID(), noteID: noteID, noteTitle: "", noteDate: old, text: "ancienne", isDone: false),
            ActionItem(id: UUID(), noteID: noteID, noteTitle: "", noteDate: recent, text: "récente", isDone: false),
        ]
        #expect(ActionIndex.sorted(items).map(\.text) == ["récente", "ancienne", "faite"])
    }

    @Test func cocherNeTouchePasLesAutresBlocs() {
        let todo = Block(kind: .todo, text: "A")
        let paragraph = Block(text: "B")
        let result = ActionIndex.toggling([todo, paragraph], blockID: todo.id)
        #expect(result[0].isChecked)
        #expect(result[1] == paragraph)
        #expect(ActionIndex.toggling(result, blockID: paragraph.id) == result)
    }

    @Test func responsableEcritDansLaLigne() {
        let mention = ActionParser.parse("Tester une heure d'enregistrement @Nathan")
        #expect(mention.owner == "Nathan")
        #expect(mention.text == "Tester une heure d'enregistrement")
        let prefix = ActionParser.parse("Clément : préparer le scénario")
        #expect(prefix.owner == "Clément")
        #expect(prefix.text == "préparer le scénario")
        #expect(ActionParser.parse("Liste de tâches : vider").owner == nil)
        #expect(ActionParser.parse("Préparer la démo").owner == nil)
    }

    @Test func echeanceEcriteDansLaLigne() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(identifier: "Europe/Paris"))
        // Mardi 1er décembre 2026.
        let now = try #require(calendar.date(from: DateComponents(year: 2026, month: 12, day: 1, hour: 10)))
        func due(_ text: String) -> DateComponents? {
            ActionParser.parse(text, now: now, calendar: calendar).due.map { calendar.dateComponents([.year, .month, .day], from: $0) }
        }
        #expect(due("Envoyer le devis avant le 10/12/2026") == DateComponents(year: 2026, month: 12, day: 10))
        #expect(due("Envoyer le devis avant le 10/12") == DateComponents(year: 2026, month: 12, day: 10))
        #expect(due("Finir la transcription le 14 déc.") == DateComponents(year: 2026, month: 12, day: 14))
        #expect(due("Préparer le scénario pour vendredi") == DateComponents(year: 2026, month: 12, day: 4))
        #expect(due("Rappeler le cabinet demain") == DateComponents(year: 2026, month: 12, day: 2))
        #expect(due("Relancer le jury le 25/11") == DateComponents(year: 2026, month: 11, day: 25), "une date récente est un retard")
        #expect(due("Bilan le 15 janvier") == DateComponents(year: 2027, month: 1, day: 15))
        #expect(due("Préparer la démo") == nil)
    }

    @Test func rubriquesParEcheance() throws {
        let now = try #require(Calendar.current.date(from: DateComponents(year: 2026, month: 12, day: 1, hour: 10)))
        func item(_ days: Int?) -> ActionItem {
            ActionItem(id: UUID(), noteID: noteID, noteTitle: "", noteDate: now, text: "", isDone: false,
                       due: days.flatMap { Calendar.current.date(byAdding: .day, value: $0, to: now) })
        }
        #expect(ActionDueGroup.of(item(-2), now: now) == .late)
        #expect(ActionDueGroup.of(item(3), now: now) == .thisWeek)
        #expect(ActionDueGroup.of(item(20), now: now) == .later)
        #expect(ActionDueGroup.of(item(nil), now: now) == .noDue)
        #expect(item(nil).isIncomplete)
    }

    @Test func rubriquesParDate() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(identifier: "Europe/Paris"))
        let now = try #require(calendar.date(from: DateComponents(year: 2026, month: 12, day: 1, hour: 10)))
        func day(_ offset: Int) -> Date { calendar.date(byAdding: .day, value: offset, to: now)! }
        #expect(NoteDateSection.section(for: day(0), now: now, calendar: calendar) == .today)
        #expect(NoteDateSection.section(for: day(-1), now: now, calendar: calendar) == .yesterday)
        #expect(NoteDateSection.section(for: day(-5), now: now, calendar: calendar) == .thisWeek)
        let november = try #require(calendar.date(from: DateComponents(year: 2026, month: 11, day: 1)))
        #expect(NoteDateSection.section(for: day(-20), now: now, calendar: calendar) == .month(november))

        let groups = NoteDateSection.grouped([day(0), day(-1), day(0)], now: now, calendar: calendar) { $0 }
        #expect(groups.map(\.section) == [.today, .yesterday])
        #expect(groups[0].items.count == 2)
    }
}

@Suite("Demander à Notitia")
struct QuestionSearchTests {
    @Test func gardeLesMotsQuiPortentLeSens() {
        #expect(QuestionSearch.terms("Qu’a-t-on décidé pour la démo Greenlight ?") == ["decide", "demo", "greenlight"])
        #expect(QuestionSearch.terms("et le la ?").isEmpty)
    }

    @Test func citeLaPhraseQuiRepondLeMieux() throws {
        let body = "On commence par la batterie. La démo Greenlight reste fixée au 15 décembre. Nathan teste une heure."
        let match = try #require(QuestionSearch.match(title: "Point sprint 4", body: body,
                                                     terms: QuestionSearch.terms("date de la démo Greenlight")))
        #expect(match.passage == "La démo Greenlight reste fixée au 15 décembre.")
        #expect(match.score == 2)
    }

    @Test func leTitreCompteDouble() throws {
        let match = try #require(QuestionSearch.match(title: "Démo", body: "Rien à voir.", terms: ["demo"]))
        #expect(match.score == 2)
        #expect(match.passage == "Rien à voir.")
        #expect(QuestionSearch.match(title: "Autre", body: "Rien à voir.", terms: ["demo"]) == nil)
    }
}
