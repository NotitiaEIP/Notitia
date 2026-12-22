import Foundation
import Shared

extension MeetingRow {
    var startedAt: Date { Date(timeIntervalSince1970: TimeInterval(startedAtMs) / 1000) }

    // Until the user names it, a meeting is called by its day.
    var displayTitle: String {
        title ?? "Réunion du \(startedAt.formatted(.dateTime.day().month(.wide).locale(.app)))"
    }

    // « 47 min », « 1 h 05 »: rounded to the minute, never 0 min.
    var length: String {
        let minutes = max(1, Int((Double(durationMs) / 60_000).rounded()))
        if minutes < 60 { return "\(minutes) min" }
        return "\(minutes / 60) h \(String(format: "%02d", minutes % 60))"
    }

    var progressLabel: String? {
        switch progress {
        case .transcribing: "Transcription en cours"
        case .writing: "Compte rendu en cours"
        case .waiting: "En attente d’un modèle"
        case .failed: "Compte rendu à refaire"
        default: nil
        }
    }
}

extension Date {
    // « 14:02 » today and yesterday, « mardi » this week, « 3 nov. » before.
    func listTime(now: Date, calendar: Calendar = .current) -> String {
        switch calendar.daysBetween(self, now) {
        case 0, 1: formatted(.dateTime.hour().minute().locale(.app))
        case 2...6: formatted(.dateTime.weekday(.wide).locale(.app))
        default: formatted(.dateTime.day().month(.abbreviated).locale(.app))
        }
    }
}

extension Calendar {
    // Counted on the calendar, not in 24 h blocks: 23:50 yesterday is yesterday, even at 00:10.
    func daysBetween(_ start: Date, _ end: Date) -> Int {
        dateComponents([.day], from: startOfDay(for: start), to: startOfDay(for: end)).day ?? 0
    }
}

struct MeetingSection {
    let title: String
    let rows: [MeetingRow]

    static func grouped(_ rows: [MeetingRow], now: Date, calendar: Calendar = .current) -> [MeetingSection] {
        let sorted = rows.sorted { $0.startedAtMs > $1.startedAtMs }
        var sections: [MeetingSection] = []
        for row in sorted {
            let title = sectionTitle(row.startedAt, now: now, calendar: calendar)
            if let last = sections.last, last.title == title {
                sections[sections.count - 1] = MeetingSection(title: title, rows: last.rows + [row])
            } else {
                sections.append(MeetingSection(title: title, rows: [row]))
            }
        }
        return sections
    }

    private static func sectionTitle(_ date: Date, now: Date, calendar: Calendar) -> String {
        switch calendar.daysBetween(date, now) {
        case 0: return "Aujourd’hui"
        case 1: return "Hier"
        case 2...6: return "Cette semaine"
        default:
            let sameYear = calendar.component(.year, from: date) == calendar.component(.year, from: now)
            let month = sameYear
                ? date.formatted(.dateTime.month(.wide).locale(.app))
                : date.formatted(.dateTime.month(.wide).year().locale(.app))
            return month.prefix(1).uppercased() + month.dropFirst()
        }
    }
}
