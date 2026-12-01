import NotitiaKit
import SwiftData
import SwiftUI

/// Toutes les actions des notes : les cases à cocher, écrites à la main ou venues d'un résumé.
/// Choisir une action ouvre sa note à droite, sur la ligne de l'action.
struct ActionsView: View {
    @Environment(Workspace.self) private var workspace
    @Query(filter: #Predicate<Note> { $0.trashedAt == nil }) private var notes: [Note]
    @AppStorage("actionsGrouping") private var grouping = Grouping.status
    @State private var selection: UUID?

    enum Grouping: String, CaseIterable, Identifiable {
        case status, meeting
        var id: String { rawValue }
    }

    private var items: [ActionItem] {
        ActionIndex.sorted(notes.flatMap { note in
            // La note ouverte peut avoir des modifications pas encore écrites dans la base.
            let blocks = workspace.editor?.note.uid == note.uid ? workspace.editor?.blocks ?? [] : note.document.blocks
            return ActionIndex.items(in: blocks, noteID: note.uid, noteTitle: note.displayTitle,
                                     noteDate: note.recordings.map(\.createdAt).min() ?? note.createdAt)
        })
    }

    var body: some View {
        let items = items
        let open = items.filter { !$0.isDone }
        List(selection: $selection) {
            switch grouping {
            case .status:
                if !open.isEmpty {
                    Section("À faire") { ForEach(open) { row($0, showsNote: true) } }
                }
                let done = items.filter(\.isDone)
                if !done.isEmpty {
                    Section("Faites") { ForEach(done) { row($0, showsNote: true) } }
                }
            case .meeting:
                ForEach(meetings(items), id: \.noteID) { meeting in
                    Section(meeting.title) {
                        ForEach(meeting.items) { row($0, showsNote: false) }
                    }
                }
            }
        }
        .listStyle(.inset)
        .overlay {
            if items.isEmpty {
                ContentUnavailableView {
                    Label("Aucune action", systemImage: "checkmark.circle")
                } description: {
                    Text("Les actions d'une réunion apparaissent ici quand vous la résumez, ou quand vous ajoutez une case à cocher dans une note.")
                }
            }
        }
        .navigationTitle("Actions")
        .navigationSubtitle(open.count == 1 ? "1 à faire" : "\(open.count) à faire")
        .toolbar {
            ToolbarItem {
                Picker("Regrouper les actions", selection: $grouping) {
                    Text("Par état").tag(Grouping.status)
                    Text("Par réunion").tag(Grouping.meeting)
                }
                .pickerStyle(.segmented)
                .fixedSize()
            }
        }
        .onChange(of: selection) {
            guard let item = items.first(where: { $0.id == selection }) else { return }
            workspace.open(noteID: item.noteID, scrollTo: item.id)
        }
    }

    private func row(_ item: ActionItem, showsNote: Bool) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.s) {
            Button {
                workspace.toggle(item)
            } label: {
                Image(systemName: item.isDone ? "checkmark.circle.fill" : "circle")
                    .font(.title3)
                    .foregroundStyle(item.isDone ? AnyShapeStyle(Color.notitia) : AnyShapeStyle(.secondary))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(item.isDone ? "Rouvrir : \(item.text)" : "Marquer comme faite : \(item.text)")

            VStack(alignment: .leading, spacing: 2) {
                Text(item.text)
                    .strikethrough(item.isDone)
                    .foregroundStyle(item.isDone ? .secondary : .primary)
                if showsNote {
                    Text("\(item.noteTitle) · \(item.noteDate.noteListFormatted)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
        }
        .padding(.vertical, 3)
        .tag(item.id)
    }

    private struct Meeting {
        var noteID: UUID
        var title: String
        var items: [ActionItem]
    }

    /// Une rubrique par note, de la plus récente à la plus ancienne ; à faire d'abord dans chacune.
    private func meetings(_ items: [ActionItem]) -> [Meeting] {
        var result: [Meeting] = []
        for item in items.sorted(by: { $0.noteDate > $1.noteDate }) {
            if let index = result.firstIndex(where: { $0.noteID == item.noteID }) {
                result[index].items.append(item)
            } else {
                result.append(Meeting(noteID: item.noteID, title: item.noteTitle, items: [item]))
            }
        }
        return result.map { meeting in
            var sorted = meeting
            sorted.items = ActionIndex.sorted(meeting.items)
            return sorted
        }
    }
}
