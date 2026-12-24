import AppKit
import NotitiaKit
import SwiftData
import SwiftUI

struct SettingsView: View {
    var body: some View {
        TabView {
            Tab("Général", systemImage: "gearshape") { GeneralSettings() }
            Tab("Transcription", systemImage: "waveform") { TranscriptionSettings() }
            Tab("Compte rendu", systemImage: "doc.text") { IntelligenceSettings() }
            Tab("Mes données", systemImage: "lock") { PrivacySettings() }
        }
        .frame(width: 580)
        .scenePadding()
    }
}

// MARK: - Général

private struct GeneralSettings: View {
    @AppStorage(Preferences.Keys.noteSortOrder) private var sortOrder = NoteSortOrder.modified
    @AppStorage(Preferences.Keys.appearance) private var appearance = AppAppearance.system

    var body: some View {
        Form {
            Picker("Apparence", selection: $appearance) {
                ForEach(AppAppearance.allCases) { Text($0.label).tag($0) }
            }
            .pickerStyle(.segmented)
            .onChange(of: appearance) { appearance.apply() }
            Picker("Trier les notes par", selection: $sortOrder) {
                ForEach(NoteSortOrder.allCases) { Text($0.label).tag($0) }
            }
            LabeledContent("Version") {
                Text(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "—")
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
    }
}

// MARK: - Moteurs

private struct EngineRow: View {
    let engine: EngineDescriptor

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            VStack(alignment: .leading, spacing: 2) {
                Text(engine.displayName)
                Text(engine.detail).font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            if engine.requiresNetwork {
                Label("Réseau", systemImage: "network").font(.caption).foregroundStyle(.orange)
            } else {
                Label("Hors ligne", systemImage: "wifi.slash").font(.caption).foregroundStyle(.secondary)
            }
        }
        .opacity(engine.isAvailable ? 1 : 0.5)
    }
}

private struct TranscriptionSettings: View {
    @AppStorage(Preferences.Keys.transcriptionEngine) private var engineID = EngineCatalog.defaultTranscriptionEngineID
    @AppStorage(Preferences.Keys.transcriptionLocale) private var localeID = "fr_FR"
    @AppStorage(Preferences.Keys.annotateSounds) private var annotateSounds = true
    @AppStorage(Preferences.Keys.analyzeTone) private var analyzeTone = false
    @AppStorage(Preferences.Keys.separateSpeakers) private var separateSpeakers = true
    @Environment(AppServices.self) private var services
    @State private var modelStatus: AppleSpeechTranscriptionEngine.ModelStatus?
    @State private var installProgress: Double?
    @State private var installError: String?

    private var choseNotitia: Bool { engineID == EngineCatalog.notitiaTranscription.id }
    /// Choisi, ou en relais de l'IA de Notitia.
    private var usesAppleEngine: Bool {
        engineID == AppleSpeechTranscriptionEngine.descriptorValue.id || (choseNotitia && !services.core.speech.isNotitia)
    }

    var body: some View {
        Form {
            Section {
                Picker("Moteur", selection: $engineID) {
                    ForEach(EngineCatalog.transcriptionEngines) { engine in
                        EngineRow(engine: engine).tag(engine.id).disabled(!engine.isAvailable)
                    }
                }
                .pickerStyle(.radioGroup)
                if choseNotitia { notitiaRow }
            } footer: {
                Text("L'IA de Notitia et celle d'Apple transcrivent réellement la parole, sur ce Mac et sans Internet. Le moteur de démonstration rejoue un texte d'exemple, pour essayer l'application sans parler.")
            }
            Section {
                Picker("Langue parlée", selection: $localeID) {
                    ForEach(Preferences.transcriptionLocales, id: \.id) { Text($0.name).tag($0.id) }
                }
                if usesAppleEngine { modelRow }
            } footer: {
                if usesAppleEngine {
                    Text("Le modèle de chaque langue est fourni par macOS et installé une seule fois par le système. Notitia elle-même n'a toujours aucun accès à Internet.")
                }
            }
            Section {
                Toggle("Annoter les sons et le volume", isOn: $annotateSounds)
                Text("Rires, applaudissements, longs silences et passages au volume élevé, repérés pendant l'enregistrement.")
                    .font(.caption).foregroundStyle(.secondary)
                Toggle("Distinguer les voix", isOn: $separateSpeakers)
                Text("À l'arrêt, les passages sont attribués à « Locuteur 1 », « Locuteur 2 »… que vous pouvez renommer. Les mesures de la voix restent en mémoire le temps de l'enregistrement : elles ne sont jamais conservées et n'identifient personne.")
                    .font(.caption).foregroundStyle(.secondary)
                Toggle("Analyser le ton des passages", isOn: $analyzeTone)
                Text("Après l'enregistrement, à partir du texte seulement (par exemple « échange tendu sur le budget »). Utilise Apple Intelligence si elle est disponible.")
                    .font(.caption).foregroundStyle(.secondary)
            } header: {
                Text("Transcription enrichie")
            } footer: {
                Text("Les annotations décrivent un moment ou un passage, jamais une personne : Notitia ne déduit pas les émotions à partir de la voix, ce que le règlement européen sur l'IA interdit au travail et dans l'enseignement. Tout est analysé sur ce Mac, marqué « automatique », et peut être masqué.")
            }
        }
        .formStyle(.grouped)
        .task(id: localeID) { await refreshStatus() }
        .onChange(of: engineID) { services.lendEngines() }
        .onChange(of: localeID) { services.lendEngines() }
    }

    @ViewBuilder
    private var notitiaRow: some View {
        if services.core.speech.isNotitia {
            Label("L'IA de Notitia transcrit vos réunions", systemImage: "checkmark.circle.fill")
                .foregroundStyle(.green)
        } else if !localeID.hasPrefix("fr") {
            Label("L'IA de Notitia ne transcrit que le français pour l'instant. Apple transcrit cette langue.", systemImage: "info.circle")
                .foregroundStyle(.secondary)
        } else {
            Label(refusal, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
        }
    }

    private var refusal: LocalizedStringKey {
        switch services.core.speech.refusal {
        case "missing": "Le modèle de Notitia n'est pas dans cette version de l'app. Apple transcrit en attendant."
        case "unsupported": "L'IA de Notitia ne peut pas tourner sur ce Mac. Apple transcrit à sa place."
        case "crashed": "L'IA de Notitia s'est arrêtée plusieurs fois. Apple transcrit jusqu'à la prochaine mise à jour."
        default: "Le modèle de Notitia n'a pas pu être ouvert. Apple transcrit en attendant."
        }
    }

    @ViewBuilder
    private var modelRow: some View {
        switch modelStatus {
        case nil:
            HStack(spacing: Spacing.s) {
                ProgressView().controlSize(.small)
                Text("Vérification du modèle…").foregroundStyle(.secondary)
            }
        case .installed:
            Label("Modèle installé sur ce Mac", systemImage: "checkmark.circle.fill")
                .foregroundStyle(.green)
        case .notInstalled, .downloading:
            VStack(alignment: .leading, spacing: Spacing.s) {
                HStack {
                    Label("Modèle à installer avant d'enregistrer", systemImage: "arrow.down.circle")
                    Spacer()
                    Button("Installer le modèle") { install() }
                        .disabled(installProgress != nil || modelStatus == .downloading)
                }
                if let installProgress {
                    ProgressView(value: installProgress)
                } else if modelStatus == .downloading {
                    ProgressView().controlSize(.small)
                }
                if let installError {
                    Text(installError).font(.caption).foregroundStyle(.red)
                }
            }
        case .unsupportedLocale:
            Label("Cette langue n'est pas prise en charge par la transcription d'Apple.", systemImage: "exclamationmark.triangle")
                .foregroundStyle(.orange)
        case .unavailableOnDevice:
            Label("La transcription sur l'appareil n'est pas disponible sur ce Mac.", systemImage: "exclamationmark.triangle")
                .foregroundStyle(.orange)
        }
    }

    private func refreshStatus() async {
        modelStatus = nil
        modelStatus = await AppleSpeechTranscriptionEngine.modelStatus(for: Locale(identifier: localeID))
    }

    private func install() {
        installError = nil
        installProgress = 0
        let locale = Locale(identifier: localeID)
        let (progress, reporter) = AsyncStream.makeStream(of: Double.self, bufferingPolicy: .bufferingNewest(1))
        Task {
            for await value in progress { installProgress = value }
        }
        Task {
            do {
                try await AppleSpeechTranscriptionEngine.installModel(for: locale) { reporter.yield($0) }
            } catch {
                installError = error.localizedDescription
            }
            reporter.finish()
            installProgress = nil
            await refreshStatus()
            // Les réunions qui attendaient ce modèle se transcrivent tout de suite.
            services.lendEngines()
        }
    }
}

private struct IntelligenceSettings: View {
    @AppStorage(Preferences.Keys.aiService) private var serviceID = EngineCatalog.defaultAIServiceID
    @AppStorage(Preferences.Keys.transcriptionLocale) private var localeID = "fr_FR"
    @Environment(AppServices.self) private var services

    private var unavailability: String? {
        FoundationModelsAIService.unavailabilityReason(for: Locale(identifier: localeID))
    }

    var body: some View {
        Form {
            Section {
                Picker("Moteur", selection: $serviceID) {
                    ForEach(EngineCatalog.aiServices) { engine in
                        EngineRow(engine: engine).tag(engine.id).disabled(!engine.isAvailable)
                    }
                }
                .pickerStyle(.radioGroup)
                if serviceID == FoundationModelsAIService.descriptorValue.id {
                    if let unavailability {
                        Label("\(unavailability) Le moteur local est utilisé en attendant.", systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.orange)
                    } else {
                        Label("Apple Intelligence est disponible sur ce Mac", systemImage: "checkmark.circle.fill")
                            .foregroundStyle(.green)
                    }
                }
            } footer: {
                Text("Apple Intelligence reformule résumés et cartes mentales sur ce Mac, sans Internet. Chaque point doit citer une phrase de la source : les points dont la phrase est introuvable sont écartés, et un horodatage permet de réécouter la phrase. Le moteur local, lui, sélectionne les phrases telles quelles. Le compte rendu automatique des réunions et les réponses de « Demander à Notitia » ont besoin d'Apple Intelligence.")
            }
        }
        .formStyle(.grouped)
        .onChange(of: serviceID) { services.lendEngines() }
    }
}

// MARK: - Confidentialité

private struct PrivacySettings: View {
    @Environment(AppServices.self) private var services
    @Environment(\.modelContext) private var context
    @AppStorage(Preferences.Keys.askConsentBeforeRecording) private var askConsent = true
    @AppStorage(Preferences.Keys.hasCompletedWelcome) private var hasCompletedWelcome = true
    @State private var statistics = NotitiaStore.Statistics()
    @State private var confirmErase = false
    @State private var pendingKeepAudio: KeepAudio?
    @State private var isWorking = false
    @State private var message: String?

    var body: some View {
        Form {
            Section {
                Label {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Tout reste sur ce Mac").font(.headline)
                        Text("Notes, transcriptions et enregistrements sont stockés uniquement dans le conteneur privé de Notitia. L'application n'a pas l'autorisation d'accéder à Internet : rien n'est envoyé, rien n'est collecté.")
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } icon: {
                    Image(systemName: "lock.shield.fill").foregroundStyle(.tint).font(.title2)
                }
                InfoRow(label: "Notes", value: "\(statistics.notes) (dont \(statistics.trashed) dans la corbeille)")
                InfoRow(label: "Dossiers", value: "\(statistics.folders)")
                InfoRow(label: "Enregistrements", value: "\(statistics.recordings) (dont \(statistics.recordingsWithAudio) avec audio)")
                InfoRow(label: "Espace utilisé", value: ByteCountFormatter.string(fromByteCount: statistics.diskUsage, countStyle: .file))
                Button("Afficher les fichiers dans le Finder") {
                    NSWorkspace.shared.activateFileViewerSelecting([services.paths.root])
                }
            }

            Section {
                Toggle("Rappeler l'obligation d'informer les participants avant chaque enregistrement", isOn: $askConsent)
                Picker("Conserver l'audio", selection: Binding(get: { services.core.keepAudio ?? .month }, set: { pendingKeepAudio = $0 })) {
                    ForEach(KeepAudio.allCases) { Text($0.label).tag($0) }
                }
                .disabled(services.core.keepAudio == nil)
            } header: {
                Text("Enregistrements")
            } footer: {
                Text("L'audio est chiffré (AES-256-GCM) avec une clé conservée dans le trousseau de ce Mac. L'audio est gardé 30 jours au plus. Quand il expire, la transcription et le compte rendu sont conservés.")
            }

            Section {
                InfoRow(label: "Corbeille", value: String(localized: "suppression définitive après \(RetentionPolicy.defaultTrashRetentionDays) jours"))
                InfoRow(label: "Outils d'écriture Apple", value: String(localized: "désactivés dans les notes"))
            } header: {
                Text("Conservation")
            }

            Section {
                Button("Exporter toutes mes données…", action: export)
                    .disabled(isWorking)
                Button("Effacer toutes mes données…", role: .destructive) { confirmErase = true }
                    .disabled(isWorking || services.recorder.state != .idle)
                if isWorking { ProgressView().controlSize(.small) }
                if let message {
                    Text(message).font(.caption).foregroundStyle(.secondary)
                }
            } header: {
                Text("Vos droits")
            } footer: {
                Text("L'export contient toutes vos notes (Markdown et JSON), vos transcriptions, vos comptes rendus et votre audio déchiffré. L'effacement supprime définitivement la base, l'audio, les images et la clé de chiffrement.")
            }
        }
        .formStyle(.grouped)
        .onAppear(perform: refresh)
        // Raccourcir la durée efface aussitôt l'audio plus ancien, y compris celui des réunions d'avant ce réglage.
        .confirmationDialog("Conserver l'audio : \(pendingKeepAudio?.label ?? "") ?",
                            isPresented: Binding(get: { pendingKeepAudio != nil }, set: { if !$0 { pendingKeepAudio = nil } })) {
            Button("Appliquer", role: .destructive) {
                if let pendingKeepAudio { services.setKeepAudio(pendingKeepAudio) }
                pendingKeepAudio = nil
                refresh()
            }
        } message: {
            Text("L'audio plus ancien est supprimé tout de suite et définitivement. Les transcriptions et les comptes rendus restent.")
        }
        .confirmationDialog("Effacer toutes vos données ?", isPresented: $confirmErase) {
            Button("Tout effacer définitivement", role: .destructive, action: eraseEverything)
        } message: {
            Text("Toutes les notes, dossiers, tags, transcriptions et enregistrements seront supprimés de ce Mac. Cette action est irréversible. Pensez à exporter vos données avant.")
        }
    }

    private var store: NotitiaStore {
        NotitiaStore(context: context, paths: services.paths, vault: services.vault, core: services.core)
    }

    private func refresh() {
        statistics = store.statistics()
    }

    private func export() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.prompt = String(localized: "Exporter ici")
        panel.message = String(localized: "Choisissez le dossier où créer l'export Notitia.")
        guard panel.runModal() == .OK, let url = panel.url else { return }
        isWorking = true
        message = nil
        Task {
            defer { isWorking = false }
            do {
                try context.save()
                // Les réunions du cœur, lues en entier : la base n'en garde ni le texte ni l'audio.
                var meetings: [String: CoreMeeting] = [:]
                for id in services.core.meetings.map(\.id) { meetings[id] = await services.core.read(id) }
                let snapshot = try ExportSnapshot.make(context: context, meetings: meetings)
                let accessing = url.startAccessingSecurityScopedResource()
                defer { if accessing { url.stopAccessingSecurityScopedResource() } }
                let folder = try DataExporter(paths: services.paths, vault: services.vault).export(snapshot, into: url)
                var missing = 0
                for recording in try context.fetch(FetchDescriptor<Recording>()) where recording.isInCore && recording.hasAudio {
                    guard let meeting = recording.meetingID else { continue }
                    let file = DataExporter.audioFile(recording.uid, in: folder)
                    do { try await CoreAudioExport.write(meeting, of: services.core, to: file) } catch { missing += 1 }
                }
                message = missing == 0
                    ? String(localized: "Export créé : \(folder.lastPathComponent)")
                    : String(localized: "Export créé : \(folder.lastPathComponent), sans l'audio de \(missing) réunion(s), qui n'a pas pu être lu.")
                NSWorkspace.shared.activateFileViewerSelecting([folder])
            } catch {
                message = String(localized: "Échec de l'export : \(error.localizedDescription)")
            }
        }
    }

    private func eraseEverything() {
        services.player.stop()
        isWorking = true
        Task {
            defer { isWorking = false }
            do {
                // Le cœur d'abord : ses réunions reviendraient sinon dans la base vidée.
                try await services.core.eraseEverything()
                try store.eraseEverything()
                hasCompletedWelcome = false
                message = String(localized: "Toutes les données ont été effacées.")
            } catch {
                message = String(localized: "Échec de l'effacement : \(error.localizedDescription)")
            }
            refresh()
        }
    }
}
