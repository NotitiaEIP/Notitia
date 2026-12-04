import SwiftUI
import UIKit
import Shared

enum ActionsMode: Hashable {
    case byDue, byPerson
}

// Every action of every meeting, as the core places it on today.
struct ActionsView: View {
    let store: PhoneStore
    @State private var mode = ActionsMode.byDue

    var body: some View {
        Group {
            if let board = store.actions {
                if board.toComplete.isEmpty && board.groups.isEmpty && board.done.isEmpty {
                    ContentUnavailableView(
                        "Aucune action",
                        systemImage: "checkmark.circle",
                        description: Text("Les actions décidées en réunion apparaîtront ici.")
                    )
                } else {
                    list(board)
                }
            } else {
                ProgressView()
            }
        }
        .navigationTitle("Actions")
        .navigationDestination(for: String.self) { id in
            NoteView(store: store, meetingId: id)
        }
    }

    private func list(_ board: ActionsBoard) -> some View {
        List {
            Section {
                Picker("Regrouper", selection: $mode) {
                    Text("Par échéance").tag(ActionsMode.byDue)
                    Text("Par personne").tag(ActionsMode.byPerson)
                }
                .pickerStyle(.segmented)
            } header: {
                summary(board).textCase(nil)
            }
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets())

            switch mode {
            case .byDue: byDue(board)
            case .byPerson: byPerson(board)
            }
        }
        .listStyle(.insetGrouped)
    }

    private func summary(_ board: ActionsBoard) -> some View {
        var text = Text("\(board.open) en cours")
        if board.late > 0 {
            text = text + Text(" · \(board.late) en retard").foregroundStyle(Color.notitia).bold()
        }
        return text.font(.subheadline).foregroundStyle(.secondary)
    }

    @ViewBuilder
    private func byDue(_ board: ActionsBoard) -> some View {
        if !board.toComplete.isEmpty {
            Section {
                ForEach(board.toComplete, id: \.key) { action in
                    NavigationLink(value: action.meetingId) {
                        HStack {
                            Text(action.text)
                            Spacer(minLength: 8)
                            Text(action.owner == nil ? "Qui ?" : "Pour quand ?")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(Color.notitia)
                        }
                    }
                }
            } header: {
                Label("À compléter", systemImage: "text.badge.plus")
                    .foregroundStyle(Color.notitia)
            } footer: {
                Text("Ces actions n’ont pas encore de responsable ou d’échéance.")
            }
            .listRowBackground(Color.notitia.opacity(0.10))
        }
        ForEach(board.groups, id: \.kind) { group in
            Section {
                rows(group.actions)
            } header: {
                Text(groupTitle(group.kind))
                    .foregroundStyle(group.kind == "late" ? Color.notitia : Color.secondary)
            }
        }
        if !board.done.isEmpty {
            Section("Faites") { rows(board.done) }
        }
    }

    @ViewBuilder
    private func byPerson(_ board: ActionsBoard) -> some View {
        ForEach(Array(board.people.enumerated()), id: \.offset) { _, person in
            Section {
                if person.open.isEmpty {
                    Text("Tout est fait.").foregroundStyle(.secondary)
                } else {
                    rows(person.open)
                }
            } header: {
                HStack {
                    Text(person.name ?? "Sans responsable")
                    Spacer()
                    Text(person.late > 0 ? "\(person.late) en retard" : "\(person.done)/\(person.total) faites")
                        .foregroundStyle(person.late > 0 ? Color.notitia : Color.secondary)
                }
            }
        }
    }

    private func rows(_ actions: [ActionRow]) -> some View {
        ForEach(actions, id: \.key) { action in
            NavigationLink(value: action.meetingId) {
                ActionLine(action: action, showsMeeting: true) { store.setDone(action, !action.done) }
            }
        }
    }

    private func groupTitle(_ kind: String) -> String {
        switch kind {
        case "late": "En retard"
        case "today": "Aujourd’hui"
        case "tomorrow": "Demain"
        case "nextDays": "Cette semaine"
        default: "Plus tard"
        }
    }
}

// An action with its tick: violet when done, the text crossed out. Owner, due date and, outside its meeting, where
// it was said.
struct ActionLine: View {
    let action: ActionRow
    var showsMeeting = false
    let onToggle: () -> Void

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Button(action: onToggle) {
                Image(systemName: action.done ? "checkmark.circle.fill" : "circle")
                    .font(.title3)
                    .foregroundStyle(action.done ? Color.notitia : Color.secondary)
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(action.done ? "Rouvrir : \(action.text)" : "Marquer comme faite : \(action.text)")
            .sensoryFeedback(.success, trigger: action.done)

            VStack(alignment: .leading, spacing: 4) {
                Text(action.text)
                    .strikethrough(action.done)
                    .foregroundStyle(action.done ? .secondary : .primary)
                details
                if showsMeeting {
                    Label(meetingName, systemImage: "waveform")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }
    }

    private var details: some View {
        var text = Text(action.owner ?? "Sans responsable").fontWeight(.semibold)
        if let due = action.dueDate {
            let late = action.daysLate > 0 && !action.done
            text = text + Text(" · \(due.formatted(.dateTime.day().month(.abbreviated).locale(.app)))\(late ? ", en retard" : "")")
                .foregroundStyle(late ? Color.notitia : Color.secondary)
                .fontWeight(late ? .semibold : .regular)
        }
        return text.font(.footnote)
    }

    private var meetingName: String {
        action.meetingTitle ?? "Réunion du \(action.meetingStarted.formatted(.dateTime.day().month(.wide).locale(.app)))"
    }
}

extension ActionRow {
    var key: String { "\(meetingId)/\(actionId)" }

    var meetingStarted: Date { Date(timeIntervalSince1970: TimeInterval(meetingStartedAtMs) / 1000) }

    // yyyy-MM-dd, read as a day of the calendar: no hour, so no time zone moves it.
    var dueDate: Date? {
        guard let due else { return nil }
        let parts = due.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        return Calendar.current.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
    }
}
