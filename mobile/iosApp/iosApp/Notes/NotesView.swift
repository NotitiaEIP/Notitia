import SwiftUI
import UIKit
import Shared

// The home screen: every meeting kept on this iPhone, the latest first, by day.
struct NotesView: View {
    let store: PhoneStore
    @State private var toDelete: MeetingRow?
    @State private var settingsShown = false

    var body: some View {
        Group {
            if let meetings = store.meetings {
                if meetings.isEmpty {
                    ContentUnavailableView(
                        "Aucune réunion",
                        systemImage: "waveform",
                        description: Text("Touchez « Enregistrer une réunion » pour commencer.")
                    )
                } else {
                    list(meetings)
                }
            } else {
                ProgressView()
            }
        }
        .navigationTitle("Notes")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("Réglages", systemImage: "gearshape") { settingsShown = true }
            }
        }
        .sheet(isPresented: $settingsShown) { SettingsView(store: store) }
        .navigationDestination(for: String.self) { id in
            NoteView(store: store, meetingId: id)
        }
        .confirmationDialog(
            "Supprimer cette réunion ?",
            isPresented: Binding(get: { toDelete != nil }, set: { if !$0 { toDelete = nil } }),
            titleVisibility: .visible,
            presenting: toDelete
        ) { row in
            Button("Supprimer", role: .destructive) { store.delete(row.id) }
        } message: { _ in
            Text("L’audio, la transcription et le compte rendu seront effacés de cet iPhone.")
        }
    }

    private func list(_ meetings: [MeetingRow]) -> some View {
        let sections = MeetingSection.grouped(meetings, now: .now)
        return List {
            ForEach(Array(sections.enumerated()), id: \.element.title) { index, section in
                Section {
                    ForEach(section.rows, id: \.id) { row in
                        NavigationLink(value: row.id) { MeetingRowView(row: row) }
                            .swipeActions {
                                Button("Supprimer", systemImage: "trash", role: .destructive) { toDelete = row }
                            }
                    }
                } header: {
                    VStack(alignment: .leading, spacing: 12) {
                        if index == 0 {
                            Label(countLabel(meetings.count), systemImage: "lock")
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                        Text(section.title)
                            .font(.title3.bold())
                            .foregroundStyle(.primary)
                    }
                    .textCase(nil)
                }
            }
        }
        .listStyle(.insetGrouped)
    }

    private func countLabel(_ count: Int) -> String {
        count == 1 ? "1 réunion, sur cet iPhone seulement" : "\(count) réunions, toutes sur cet iPhone"
    }
}

struct MeetingRowView: View {
    let row: MeetingRow

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: "waveform")
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(Color.notitia)
                .frame(width: 36, height: 36)
                .background(Color.notitia.opacity(0.10), in: RoundedRectangle(cornerRadius: 10))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(row.displayTitle)
                        .font(.headline)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    Text(row.startedAt.listTime(now: .now))
                        .font(.subheadline)
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                }
                meta
                if let summary = row.summary {
                    Text(summary)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                        .padding(.top, 2)
                }
                if !row.speakers.isEmpty {
                    Initials(names: row.speakers)
                        .padding(.top, 6)
                }
            }
        }
        .padding(.vertical, 4)
    }

    private var meta: some View {
        var text = Text(row.length)
        if let progress = row.progressLabel {
            text = text + Text(" · \(progress)")
        }
        if row.late > 0 {
            text = text + Text(" · \(row.late) en retard").foregroundStyle(Color.notitia).bold()
        }
        return text
            .font(.subheadline)
            .foregroundStyle(.secondary)
    }
}

// The first letter of each person named in the meeting, three at most: violet and gray, never their colors.
private struct Initials: View {
    let names: [String]

    var body: some View {
        HStack(spacing: -4) {
            ForEach(Array(names.prefix(3).enumerated()), id: \.offset) { _, name in
                Text(String(name.prefix(1)).uppercased())
                    .font(.caption2.bold())
                    .foregroundStyle(Color.notitia)
                    .frame(width: 24, height: 24)
                    .background(Color.initialsBackground, in: Circle())
                    .overlay(Circle().stroke(Color(uiColor: .secondarySystemGroupedBackground), lineWidth: 2))
            }
            if names.count > 3 {
                Text("+\(names.count - 3)")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .padding(.leading, 10)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Participants : \(names.formatted(.list(type: .and).locale(.app)))")
    }
}
