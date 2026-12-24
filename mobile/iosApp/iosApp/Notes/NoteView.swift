import SwiftUI
import UIKit
import Shared

// One meeting, followed for as long as the screen shows it.
@MainActor
@Observable
final class MeetingModel {
    private(set) var detail: MeetingDetail?
    private(set) var lines: [LineRow]?
    private(set) var linesFailed = false

    @ObservationIgnored private let phone: Phone
    @ObservationIgnored private let id: String
    // Cancelled when the screen goes: Kotlin's job can be cancelled from any thread.
    @ObservationIgnored nonisolated(unsafe) private var watch: Watch?

    init(phone: Phone, id: String) {
        self.phone = phone
        self.id = id
        watch = phone.watchMeeting(id: id) { [weak self] detail in
            MainActor.assumeIsolated {
                self?.detail = detail
                // Shown while the meeting is still heard, the transcript grows with it.
                if self?.lines != nil { self?.readLines() }
            }
        }
    }

    deinit {
        watch?.cancel()
    }

    func loadLines() {
        guard lines == nil else { return }
        readLines()
    }

    private func readLines() {
        phone.loadTranscript(id: id) { [weak self] lines in
            MainActor.assumeIsolated {
                self?.lines = lines ?? []
                self?.linesFailed = lines == nil
            }
        }
    }
}

enum NotePage: Hashable {
    case note, transcript
}

struct NoteView: View {
    let store: PhoneStore
    @State private var model: MeetingModel
    @State private var page = NotePage.note
    @State private var renaming = false
    @State private var newTitle = ""
    @State private var confirmDelete = false
    @Environment(\.dismiss) private var dismiss

    init(store: PhoneStore, meetingId: String) {
        self.store = store
        _model = State(initialValue: MeetingModel(phone: store.phone, id: meetingId))
    }

    var body: some View {
        Group {
            if let detail = model.detail {
                content(detail)
            } else {
                ContentUnavailableView("Réunion introuvable", systemImage: "doc.questionmark")
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if let detail = model.detail {
                ToolbarItem(placement: .topBarTrailing) { menu(detail) }
            }
        }
        .alert("Renommer la réunion", isPresented: $renaming) {
            TextField("Titre", text: $newTitle)
            Button("Annuler", role: .cancel) {}
            Button("Renommer") {
                let title = newTitle.trimmingCharacters(in: .whitespacesAndNewlines)
                if let id = model.detail?.row.id, !title.isEmpty { store.rename(id, to: title) }
            }
        }
        .confirmationDialog("Supprimer cette réunion ?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Supprimer", role: .destructive) {
                if let id = model.detail?.row.id {
                    dismiss()
                    store.delete(id)
                }
            }
        } message: {
            Text("L’audio, la transcription et le compte rendu seront effacés de cet iPhone.")
        }
    }

    private func content(_ detail: MeetingDetail) -> some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text(detail.row.displayTitle)
                        .font(.title2.bold())
                    Text(subtitle(detail))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                    Label(detail.audioErased ? "Audio effacé, le texte reste" : "Sur l’appareil", systemImage: "lock.fill")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(Color.notitia)
                }
                Picker("Afficher", selection: $page) {
                    Text("Note").tag(NotePage.note)
                    Text("Transcription").tag(NotePage.transcript)
                }
                .pickerStyle(.segmented)
                .listRowSeparator(.hidden)
            }
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets(top: 4, leading: 4, bottom: 4, trailing: 4))

            switch page {
            case .note:
                MinutesSections(store: store, detail: detail)
                TranscriptSection(model: model, title: "Transcription")
            case .transcript: TranscriptSection(model: model)
            }
        }
        .listStyle(.insetGrouped)
    }

    private func menu(_ detail: MeetingDetail) -> some View {
        Menu {
            Button("Renommer", systemImage: "pencil") {
                newTitle = detail.row.title ?? ""
                renaming = true
            }
            ShareLink(item: shareText(detail)) {
                Label("Partager le compte rendu", systemImage: "square.and.arrow.up")
            }
            Divider()
            Button("Supprimer", systemImage: "trash", role: .destructive) { confirmDelete = true }
        } label: {
            Label("Plus", systemImage: "ellipsis")
        }
    }

    private func subtitle(_ detail: MeetingDetail) -> String {
        let row = detail.row
        let day = row.startedAt.formatted(.dateTime.weekday(.wide).day().month(.wide).hour().minute().locale(.app))
        let people = row.speakers.count
        let count = people == 0 ? "" : people == 1 ? " · 1 participant" : " · \(people) participants"
        return "\(day.prefix(1).uppercased())\(day.dropFirst()) · \(row.length)\(count)"
    }

    // The minutes as plain text, for a mail or a message: shared only when the user chooses where.
    private func shareText(_ detail: MeetingDetail) -> String {
        var text = detail.row.displayTitle + "\n\n"
        if !detail.summary.isEmpty { text += detail.summary + "\n\n" }
        if !detail.decisions.isEmpty {
            text += "Décisions\n" + detail.decisions.map { "• \($0)" }.joined(separator: "\n") + "\n\n"
        }
        if !detail.actions.isEmpty {
            text += "Actions\n" + detail.actions.map { action in
                "• \(action.text)" + (action.owner.map { " (\($0))" } ?? "")
            }.joined(separator: "\n")
        }
        return text
    }
}

private struct MinutesSections: View {
    let store: PhoneStore
    let detail: MeetingDetail

    var body: some View {
        switch detail.phase {
        case .written:
            if !detail.summary.isEmpty {
                Section("Résumé") {
                    Text(detail.summary).font(.body)
                }
            }
            if !detail.decisions.isEmpty {
                Section("Décisions") {
                    ForEach(Array(detail.decisions.enumerated()), id: \.offset) { _, decision in
                        Label(decision, systemImage: "checkmark.seal")
                            .labelStyle(BulletStyle())
                    }
                }
            }
            if !detail.actions.isEmpty {
                Section("Actions") {
                    ForEach(detail.actions, id: \.actionId) { action in
                        ActionLine(action: action) { store.setDone(action, !action.done) }
                    }
                }
            }
            if detail.summary.isEmpty && detail.decisions.isEmpty && detail.actions.isEmpty {
                Section { Text("Rien à résumer dans cette réunion.").foregroundStyle(.secondary) }
            }
        case .writing:
            Section {
                Label(progress, systemImage: "hourglass")
                    .foregroundStyle(.secondary)
            }
        default:
            Section {
                Label("Le compte rendu n’a pas pu être écrit.", systemImage: "exclamationmark.circle")
                    .foregroundStyle(.secondary)
                Button("Rédiger à nouveau", systemImage: "arrow.clockwise") { store.rewrite(detail.row.id) }
            }
        }
    }

    private var progress: String {
        switch detail.row.progress {
        case .transcribing: "Transcription en cours sur l’iPhone…"
        case .waiting: "En attente d’un modèle sur cet iPhone. Son état est dans les Réglages de Notitia."
        default: "Le compte rendu s’écrit sur l’iPhone…"
        }
    }
}

private struct BulletStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            configuration.icon.foregroundStyle(Color.notitia)
            configuration.title
        }
    }
}

private struct TranscriptSection: View {
    let model: MeetingModel
    // Under the minutes only: on its own page, the picker names it already.
    var title: String?

    var body: some View {
        Section {
            if let lines = model.lines {
                if lines.isEmpty {
                    Text(model.linesFailed ? "La transcription n’a pas pu être lue." : "Pas encore de transcription.")
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                        TranscriptLine(line: line)
                    }
                }
            } else {
                ProgressView().frame(maxWidth: .infinity)
            }
        } header: {
            if let title { Text(title) }
        } footer: {
            Text("Transcription d’origine, non modifiable. Restez appuyé sur une phrase pour la copier.")
        }
        .onAppear(perform: model.loadLines)
    }
}

private struct TranscriptLine: View {
    let line: LineRow

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                if let speaker = line.speaker {
                    Text(speaker)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(SpeakerPalette.color(for: line.colour))
                }
                Text(Duration.milliseconds(line.atMs), format: .time(pattern: .minuteSecond))
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            if let text = line.text {
                Text(text).textSelection(.enabled)
            } else {
                Text("[passage inaudible]").italic().foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 2)
    }
}
