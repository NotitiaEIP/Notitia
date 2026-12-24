import SwiftUI

// Opened from the Notes screen, as a sheet: settings are rare, they do not take a tab.
struct SettingsView: View {
    let store: PhoneStore
    @AppStorage("theme") private var theme = ThemeChoice.system
    @Environment(\.dismiss) private var dismiss

    private static let keepChoices: [(value: String, label: String)] = [
        ("untilHeard", "Jusqu’à la transcription"),
        ("day", "1 jour"),
        ("week", "7 jours"),
        ("month", "30 jours"),
    ]

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack(alignment: .top, spacing: 14) {
                        Image(systemName: "lock.fill")
                            .font(.title3)
                            .foregroundStyle(Color.notitia)
                            .frame(width: 44, height: 44)
                            .background(Color.notitia.opacity(0.12), in: RoundedRectangle(cornerRadius: 14))
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Tout reste sur cet iPhone").font(.headline)
                            Text("Ni l’audio, ni la transcription, ni le compte rendu ne quittent l’appareil. Les réunions sont chiffrées et exclues de la sauvegarde iCloud.")
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 4)
                }

                Section("Apparence") {
                    Picker("Thème", selection: $theme) {
                        ForEach(ThemeChoice.allCases) { Text($0.label).tag($0) }
                    }
                }

                Section {
                    if let keep = store.keepAudio {
                        Picker("Garder l’audio", selection: Binding(get: { keep }, set: store.setKeepAudio)) {
                            ForEach(Self.keepChoices, id: \.value) { Text($0.label).tag($0.value) }
                        }
                    } else {
                        LabeledContent("Garder l’audio") { ProgressView() }
                    }
                } header: {
                    Text("Mes données")
                } footer: {
                    Text("Passé ce délai, l’audio est supprimé. La transcription et le compte rendu restent. Une réunion pas encore transcrite garde son audio 30 jours.")
                }

                Section {
                    LabeledContent("Séparer les personnes qui parlent", value: "Réunion par réunion")
                } header: {
                    Text("Transcription")
                } footer: {
                    Text("Les voix servent seulement à séparer les personnes dans une réunion. Rien n’est gardé d’une réunion à l’autre.")
                }

                Section {
                    LabeledContent("Transcription", value: store.hearsItself ? "Notitia (Whisper)" : label(store.models.speech))
                    LabeledContent("Compte rendu", value: label(store.models.text))
                    LabeledContent("Recherche dans les réunions", value: label(store.models.embedding))
                } header: {
                    Text("Modèles sur l’iPhone")
                } footer: {
                    Text(models)
                }

                Section("À propos") {
                    LabeledContent("Version", value: version)
                }
            }
            .navigationTitle("Réglages")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("OK") { dismiss() }
                }
            }
        }
    }

    private func label(_ status: AppleModels.Status) -> String {
        switch status {
        case .ready: "Prêt"
        case .coming: "En préparation"
        case .off: "Apple Intelligence désactivé"
        case .unsupported: "Indisponible"
        }
    }

    private var models: String {
        store.hearsItself
            ? "Notitia transcrit avec son propre modèle, quand l’app est à l’écran. Le compte rendu et les réponses aux questions viennent des modèles d’Apple, sur l’appareil : il faut iOS 26 et Apple Intelligence activé."
            : "Notitia utilise les modèles d’Apple, sur l’appareil. Il faut iOS 26, et Apple Intelligence activé pour le compte rendu et les réponses aux questions."
    }

    private var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
    }
}
