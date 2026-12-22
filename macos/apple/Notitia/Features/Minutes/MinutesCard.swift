import NotitiaKit
import SwiftUI

/// Le compte rendu qu'écrit le cœur, en tête de la note d'une réunion : résumé, décisions, actions.
/// Il se remplit seul après l'enregistrement ; les notes de l'utilisateur, dessous, ne sont jamais touchées.
struct MinutesCard: View {
    let recording: Recording
    let isReadOnly: Bool
    @Environment(AppServices.self) private var services
    @State private var edited: ActionItem?

    private var meeting: CoreMeeting? { recording.meetingID.flatMap(services.core.meeting) }

    var body: some View {
        if let meeting {
            VStack(alignment: .leading, spacing: Spacing.m) {
                HStack(spacing: Spacing.s) {
                    Label("Compte rendu", systemImage: "doc.text")
                        .font(.headline)
                        .foregroundStyle(Color.notitia)
                    Spacer()
                    if services.core.unsaved.contains(meeting.id) {
                        Label("Pas encore enregistré sur le disque", systemImage: "exclamationmark.triangle")
                            .font(.caption)
                            .foregroundStyle(.orange)
                    }
                }
                if let minutes = meeting.shownMinutes {
                    written(minutes, meeting: meeting)
                } else {
                    status(meeting)
                }
            }
            .padding(Spacing.l)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.notitia.opacity(0.06), in: RoundedRectangle(cornerRadius: Radius.l))
            .accessibilityElement(children: .contain)
        }
    }

    // MARK: Écrit

    @ViewBuilder
    private func written(_ minutes: CoreMeeting.Written, meeting: CoreMeeting) -> some View {
        let actions = ActionIndex.items(of: meeting, recordingID: recording.uid, noteID: recording.note?.uid ?? recording.uid,
                                        noteTitle: recording.note?.displayTitle ?? "")
        if minutes.summary.isEmpty, minutes.decisions.isEmpty, actions.isEmpty {
            Text("Rien à retenir dans cette réunion : aucune décision ni action n'a été entendue.")
                .foregroundStyle(.secondary)
        }
        if !minutes.summary.isEmpty {
            Text(minutes.summary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        if !minutes.decisions.isEmpty {
            VStack(alignment: .leading, spacing: Spacing.xs) {
                Text("Décisions").font(.subheadline.weight(.semibold))
                ForEach(Array(minutes.decisions.enumerated()), id: \.offset) { _, decision in
                    HStack(alignment: .firstTextBaseline, spacing: Spacing.s) {
                        Image(systemName: "checkmark.seal").foregroundStyle(Color.notitia).accessibilityHidden(true)
                        Text(decision)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
        if !actions.isEmpty {
            VStack(alignment: .leading, spacing: Spacing.xs) {
                Text("Actions").font(.subheadline.weight(.semibold))
                ForEach(actions) { row($0) }
            }
        }
    }

    private func row(_ action: ActionItem) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Spacing.s) {
            Button {
                services.toggleInCore(action)
            } label: {
                Image(systemName: action.isDone ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(action.isDone ? AnyShapeStyle(Color.notitia) : AnyShapeStyle(.secondary))
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(action.isDone ? "Rouvrir : \(action.text)" : "Marquer comme faite : \(action.text)")
            Text(action.text)
                .strikethrough(action.isDone)
                .foregroundStyle(action.isDone ? .secondary : .primary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: Spacing.s)
            Button {
                edited = action
            } label: {
                Text(details(action))
                    .font(.callout)
                    .foregroundStyle(action.isIncomplete ? AnyShapeStyle(Color.notitia) : AnyShapeStyle(.secondary))
            }
            .buttonStyle(.plain)
            .help("Changer le responsable ou l'échéance")
            .popover(isPresented: Binding(get: { edited?.id == action.id }, set: { if !$0 { edited = nil } })) {
                CoreActionEditor(action: action)
            }
        }
        .disabled(isReadOnly)
    }

    private func details(_ action: ActionItem) -> String {
        let owner = action.owner ?? String(localized: "Qui ?")
        let due = action.due?.formatted(.dateTime.day().month(.abbreviated)) ?? String(localized: "Pour quand ?")
        return "\(owner) · \(due)"
    }

    // MARK: Pas encore écrit

    @ViewBuilder
    private func status(_ meeting: CoreMeeting) -> some View {
        switch services.core.stages[meeting.id] {
        case .hearing(let heardMs, _):
            VStack(alignment: .leading, spacing: Spacing.xs) {
                Text("Transcription en cours. Le compte rendu suivra.").foregroundStyle(.secondary)
                ProgressView(value: min(Double(heardMs), Double(meeting.durationMs)), total: Double(max(meeting.durationMs, 1)))
            }
        case .waitingToHear:
            Text("En attente de la transcription. Vérifiez que le modèle de la langue est installé dans Réglages › Transcription.")
                .foregroundStyle(.secondary)
        case .writing:
            HStack(spacing: Spacing.s) {
                ProgressView().controlSize(.small)
                Text("Rédaction du compte rendu sur ce Mac…").foregroundStyle(.secondary)
            }
        case .waitingToWrite:
            Text("Le compte rendu sera écrit dès qu'Apple Intelligence sera disponible et choisi dans Réglages › Compte rendu.")
                .foregroundStyle(.secondary)
        case .elsewhere:
            Text("Un autre de vos appareils s'occupe de cette réunion.").foregroundStyle(.secondary)
        case .nothingHeard:
            Text("Aucune parole n'a été entendue dans cette réunion.").foregroundStyle(.secondary)
        case .failed:
            rewrite("Le compte rendu n'a pas pu être écrit.", button: "Réessayer", meeting: meeting)
        case .neverWritten:
            rewrite("Cette réunion n'a pas encore de compte rendu.", button: "Écrire le compte rendu", meeting: meeting)
        case .unknown, nil:
            Text("Le compte rendu arrive…").foregroundStyle(.secondary)
        }
    }

    private func rewrite(_ text: LocalizedStringKey, button: LocalizedStringKey, meeting: CoreMeeting) -> some View {
        HStack {
            Text(text).foregroundStyle(.secondary)
            Spacer()
            Button(button) { services.core.send(.rewrite(meeting: meeting.id)) }
                .disabled(isReadOnly)
        }
    }
}

/// Responsable et échéance d'une action du compte rendu.
struct CoreActionEditor: View {
    let action: ActionItem
    @Environment(AppServices.self) private var services
    @Environment(\.dismiss) private var dismiss
    @State private var owner = ""
    @State private var hasDue = false
    @State private var due = Date.now

    var body: some View {
        Form {
            TextField("Responsable", text: $owner, prompt: Text("Personne"))
            Toggle("Échéance", isOn: $hasDue)
            if hasDue {
                DatePicker("Pour le", selection: $due, in: services.dueRange(of: action), displayedComponents: .date)
            }
            HStack {
                Spacer()
                Button("Annuler", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Enregistrer") {
                    services.setInCore(action, owner: owner, due: hasDue ? due : nil)
                    dismiss()
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(Spacing.l)
        .frame(width: 300)
        .onAppear {
            owner = action.owner ?? ""
            hasDue = action.due != nil
            due = action.due ?? .now
        }
    }
}
