import SwiftUI
import Shared

enum AppTab: Hashable {
    case notes, actions, ask
}

// Chosen in Settings: System follows the iPhone.
enum ThemeChoice: String, CaseIterable, Identifiable {
    case system, light, dark

    var id: Self { self }

    var label: String {
        switch self {
        case .system: "Comme l’iPhone"
        case .light: "Clair"
        case .dark: "Sombre"
        }
    }

    var scheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }
}

struct RootView: View {
    let store: PhoneStore
    @State private var tab = AppTab.notes
    @State private var recordingShown = false
    @AppStorage("theme") private var theme = ThemeChoice.system
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        TabView(selection: $tab) {
            Tab("Notes", systemImage: "note.text", value: AppTab.notes) {
                NavigationStack { NotesView(store: store) }
            }
            Tab("Actions", systemImage: "checkmark.circle", value: AppTab.actions) {
                NavigationStack { ActionsView(store: store) }
            }
            Tab("Demander à Notitia", systemImage: "magnifyingglass", value: AppTab.ask, role: .search) {
                NavigationStack { AskView(store: store) }
            }
        }
        .modifier(RecordAccessory(store: store, shown: tab != .ask, onOpen: { recordingShown = true }))
        .fullScreenCover(isPresented: $recordingShown) {
            RecordingView(store: store)
        }
        .onChange(of: store.isRecording) { _, recording in
            // A new recording opens full screen; once stopped, the screen closes on its own.
            recordingShown = recording
        }
        .recordingFailureAlert(store: store)
        .tint(.notitia)
        .preferredColorScheme(theme.scheme)
        .onChange(of: scenePhase, initial: true) { _, phase in
            if phase == .active { store.comeBack() }
        }
    }
}
