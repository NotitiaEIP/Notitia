import Foundation

/// Rubrique de la liste des notes : « Aujourd'hui », « Hier », « Cette semaine », puis un mois.
public enum NoteDateSection: Hashable, Sendable {
    case today
    case yesterday
    case thisWeek
    /// Premier jour du mois.
    case month(Date)

    public static func section(for date: Date, now: Date = .now, calendar: Calendar = .current) -> NoteDateSection {
        if calendar.isDate(date, inSameDayAs: now) { return .today }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) {
            return .yesterday
        }
        let startOfToday = calendar.startOfDay(for: now)
        if let weekAgo = calendar.date(byAdding: .day, value: -6, to: startOfToday), date >= weekAgo, date < startOfToday {
            return .thisWeek
        }
        let components = calendar.dateComponents([.year, .month], from: date)
        return .month(calendar.date(from: components) ?? date)
    }

    /// Regroupe des éléments déjà triés, sans changer leur ordre.
    public static func grouped<Item>(_ items: [Item], now: Date = .now, calendar: Calendar = .current,
                                     date: (Item) -> Date) -> [NoteDateGroup<Item>] {
        var result: [NoteDateGroup<Item>] = []
        for item in items {
            let key = Self.section(for: date(item), now: now, calendar: calendar)
            if let index = result.firstIndex(where: { $0.section == key }) {
                result[index].items.append(item)
            } else {
                result.append(NoteDateGroup(section: key, items: [item]))
            }
        }
        return result
    }

    public var title: String {
        switch self {
        case .today: "Aujourd’hui"
        case .yesterday: "Hier"
        case .thisWeek: "Cette semaine"
        case .month(let start): start.formatted(.dateTime.month(.wide).year())
        }
    }
}

/// Notes d'une même rubrique, dans l'ordre de la liste.
public struct NoteDateGroup<Item>: Identifiable {
    public var section: NoteDateSection
    public var items: [Item]

    public var id: NoteDateSection { section }
}
