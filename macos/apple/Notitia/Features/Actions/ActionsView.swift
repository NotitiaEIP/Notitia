import NotitiaKit
import SwiftData
import SwiftUI

/// Écran Actions, en pleine page : les actions des comptes rendus et les cases à cocher des notes, avec responsable,
/// échéance et réunion.
/// Dans une note, le responsable s'écrit « @Nathan » ou « Nathan : » dans la ligne, l'échéance comme une date.
struct ActionsView: View {
    @Environment(Workspace.self) private var workspace
    @State private var edited: ActionItem?
    @Query(filter: #Predicate<Note> { $0.trashedAt == nil }) private var notes: [Note]
    @AppStorage("actionsGrouping") private var grouping = Grouping.due

    enum Grouping: String, CaseIterable, Identifiable {
        case due, person
        var id: String { rawValue }
    }

    private struct ActionSection: Identifiable {
        var id: String
        var title: String
        var isLate = false
        var items: [ActionItem]
    }

    private var items: [ActionItem] {
        ActionIndex.sorted(notes.flatMap { note in
            // La note ouverte peut avoir des modifications pas encore écrites dans la base.
            let blocks = workspace.editor?.note.uid == note.uid ? workspace.editor?.blocks ?? [] : note.document.blocks
            let written = ActionIndex.items(in: blocks, noteID: note.uid, noteTitle: note.displayTitle,
                                            noteDate: note.recordings.map(\.createdAt).min() ?? note.createdAt)
            // Celles que le cœur a trouvées dans les réunions de la note.
            return note.recordings.flatMap { recording in
                recording.meetingID.flatMap(workspace.services.core.meeting).map {
                    ActionIndex.items(of: $0, recordingID: recording.uid, noteID: note.uid, noteTitle: note.displayTitle)
                } ?? []
            } + written
        })
    }

    var body: some View {
        let items = items
        let open = items.filter { !$0.isDone }
        let lateCount = open.filter { ActionDueGroup.of($0) == .late }.count
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Actions")
                        .font(.system(size: 26, weight: .bold))
                    HStack(spacing: 4) {
                        Text(open.count == 1 ? "1 en cours" : "\(open.count) en cours")
                        if lateCount > 0 {
                            Text("·")
                            Text(lateCount == 1 ? "1 en retard" : "\(lateCount) en retard")
                                .fontWeight(.semibold)
                                .foregroundStyle(Color.notitia)
                        }
                    }
                    .font(.callout)
                    .foregroundStyle(.secondary)
                }
                .padding(.bottom, Spacing.l)

                let incomplete = open.filter(\.isIncomplete)
                if !incomplete.isEmpty {
                    incompleteSection(incomplete)
                        .padding(.bottom, Spacing.xl)
                }

                if items.isEmpty {
                    ContentUnavailableView {
                        Label("Aucune action", systemImage: "checkmark.circle")
                    } description: {
                        Text("Les actions d'une réunion apparaissent ici une fois son compte rendu écrit, ou quand vous ajoutez une case à cocher dans une note. Écrivez « @Nathan » et une date dans la ligne pour le responsable et l'échéance.")
                    }
                    .padding(.top, Spacing.xxl)
                } else {
                    columnHeader
                    ForEach(groups(open)) { group in
                        groupSection(group)
                    }
                    let done = items.filter(\.isDone)
                    if !done.isEmpty {
                        groupSection(ActionSection(id: "done", title: String(localized: "Faites"), items: done))
                    }
                }
            }
            .padding(.horizontal, Spacing.xxl)
            .padding(.top, Spacing.l)
            .padding(.bottom, Spacing.xxl)
            .frame(maxWidth: 1100, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollEdgeEffectStyle(.soft, for: .top)
        .background(Color(nsColor: .textBackgroundColor))
        .navigationTitle("Actions")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Picker("Regrouper les actions", selection: $grouping) {
                    Text("Par échéance").tag(Grouping.due)
                    Text("Par personne").tag(Grouping.person)
                }
                .pickerStyle(.segmented)
                .fixedSize()
            }
        }
    }

    // MARK: Rubriques

    private func groups(_ open: [ActionItem]) -> [ActionSection] {
        switch grouping {
        case .due:
            return ActionDueGroup.allCases.compactMap { due in
                let items = open.filter { ActionDueGroup.of($0) == due }
                return items.isEmpty ? nil : ActionSection(id: "\(due.rawValue)", title: due.title, isLate: due == .late, items: items)
            }
        case .person:
            var order: [String] = []
            for item in open where !order.contains(item.owner ?? "") { order.append(item.owner ?? "") }
            // Les actions sans responsable viennent en dernier.
            order.sort { lhs, rhs in lhs.isEmpty != rhs.isEmpty ? !lhs.isEmpty : lhs.localizedStandardCompare(rhs) == .orderedAscending }
            return order.map { owner in
                ActionSection(id: "person-\(owner)", title: owner.isEmpty ? String(localized: "Sans responsable") : owner,
                      items: open.filter { ($0.owner ?? "") == owner })
            }
        }
    }

    private var columnHeader: some View {
        HStack(spacing: Spacing.m) {
            Color.clear.frame(width: 28, height: 1)
            Text("Action").frame(maxWidth: .infinity, alignment: .leading)
            Text("Responsable").frame(width: Column.owner, alignment: .leading)
            Text("Échéance").frame(width: Column.due, alignment: .leading)
            Text("Réunion").frame(width: Column.meeting, alignment: .leading)
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(.secondary)
        .padding(.horizontal, Spacing.m)
        .padding(.bottom, Spacing.xs)
        .accessibilityHidden(true)
    }

    private enum Column {
        static let owner: CGFloat = 130
        static let due: CGFloat = 150
        static let meeting: CGFloat = 220
    }

    private func groupSection(_ group: ActionSection) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(group.title)
                .font(.headline)
                .foregroundStyle(group.isLate ? Color.notitia : .primary)
                .padding(.horizontal, Spacing.m)
                .padding(.top, Spacing.l)
                .padding(.bottom, Spacing.xs)
            ForEach(Array(group.items.enumerated()), id: \.element.id) { index, item in
                row(item)
                    .background(index.isMultiple(of: 2) ? Color.clear : Color.primary.opacity(0.035),
                                in: RoundedRectangle(cornerRadius: Radius.s))
            }
        }
    }

    private func row(_ item: ActionItem) -> some View {
        let isLate = !item.isDone && ActionDueGroup.of(item) == .late
        return HStack(spacing: Spacing.m) {
            Button {
                workspace.toggle(item)
            } label: {
                Image(systemName: item.isDone ? "checkmark.circle.fill" : "circle")
                    .font(.title3)
                    .foregroundStyle(item.isDone ? AnyShapeStyle(Color.notitia) : AnyShapeStyle(.secondary))
                    .frame(width: 28, height: 28)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(item.isDone ? "Rouvrir : \(item.text)" : "Marquer comme faite : \(item.text)")

            Text(item.text)
                .strikethrough(item.isDone)
                .foregroundStyle(item.isDone ? .secondary : .primary)
                .lineLimit(2)
                .frame(maxWidth: .infinity, alignment: .leading)

            HStack(spacing: Spacing.s) {
                if let owner = item.owner {
                    Text(String(owner.prefix(1)))
                        .font(.caption2.weight(.bold))
                        .foregroundStyle(Color.notitia)
                        .frame(width: 20, height: 20)
                        .background(Color.notitia.opacity(0.14), in: Circle())
                        .accessibilityHidden(true)
                    Text(owner).fontWeight(.semibold).lineLimit(1)
                } else {
                    Text("—").foregroundStyle(.tertiary)
                }
            }
            .font(.callout)
            .frame(width: Column.owner, alignment: .leading)

            Group {
                if let due = item.due {
                    Text(isLate ? String(localized: "\(dueLabel(due)), en retard") : dueLabel(due))
                        .fontWeight(isLate ? .semibold : .regular)
                        .foregroundStyle(isLate ? AnyShapeStyle(Color.notitia) : AnyShapeStyle(.secondary))
                } else {
                    Text("—").foregroundStyle(.tertiary)
                }
            }
            .font(.callout)
            .lineLimit(1)
            .frame(width: Column.due, alignment: .leading)

            Button {
                workspace.open(noteID: item.noteID, scrollTo: item.anchorID)
            } label: {
                Text(item.noteTitle)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .foregroundStyle(Color.notitia)
                    .frame(width: Column.meeting, alignment: .leading)
            }
            .buttonStyle(.plain)
            .font(.callout)
            .help("Ouvrir la note, sur la ligne de l'action")
        }
        .padding(.horizontal, Spacing.m)
        .padding(.vertical, Spacing.s)
        .popover(isPresented: Binding(get: { edited?.id == item.id }, set: { if !$0 { edited = nil } })) {
            CoreActionEditor(action: item)
        }
        .contextMenu {
            if item.core != nil {
                Button("Responsable et échéance…") { edited = item }
            }
            Button(item.isDone ? "Rouvrir" : "Marquer comme faite") { workspace.toggle(item) }
            Button("Ouvrir la note") { workspace.open(noteID: item.noteID, scrollTo: item.anchorID) }
        }
    }

    private func dueLabel(_ date: Date) -> String {
        let days = Calendar.current.dateComponents([.day], from: Calendar.current.startOfDay(for: .now), to: date).day ?? 0
        if (0..<7).contains(days) { return date.formatted(.dateTime.weekday(.wide).day().month(.abbreviated)) }
        return date.formatted(.dateTime.day().month(.abbreviated))
    }

    // MARK: À compléter

    private func incompleteSection(_ items: [ActionItem]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: Spacing.s) {
                Label("À compléter", systemImage: "square.and.pencil")
                    .font(.headline)
                    .foregroundStyle(Color.notitia)
                Text("Ces actions n'ont pas encore de responsable ou d'échéance.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            .padding(.bottom, Spacing.s)
            ForEach(Array(items.prefix(5).enumerated()), id: \.element.id) { index, item in
                if index > 0 { Divider().opacity(0.6) }
                HStack(spacing: Spacing.m) {
                    Text(item.text)
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button(item.owner == nil ? "Qui ?" : "Pour quand ?") {
                        if item.core != nil { edited = item } else { workspace.open(noteID: item.noteID, scrollTo: item.anchorID) }
                    }
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.capsule)
                    .tint(.notitia)
                    .help(item.core != nil ? "Compléter le responsable et l'échéance" : item.owner == nil ? "Ouvrir la ligne pour y écrire « @Nom »" : "Ouvrir la ligne pour y écrire une date")
                }
                .padding(.vertical, Spacing.xs)
            }
        }
        .padding(Spacing.l)
        .background(Color.notitia.opacity(0.12), in: RoundedRectangle(cornerRadius: Radius.l))
    }
}
