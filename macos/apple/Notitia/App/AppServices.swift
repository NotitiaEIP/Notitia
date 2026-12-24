import Foundation
import NotitiaKit
import Observation
import SwiftData

/// Services partagés par toute l'application.
@Observable
final class AppServices {
    let paths: AppPaths
    let vault: AudioVault
    let container: ModelContainer
    /// Le cœur Rust : il tient les réunions, leur audio, leur transcription et leur compte rendu.
    let core: CoreSession
    let recorder: RecordingController
    let player: AudioPlaybackController
    /// Message affiché si la base n'a pas pu être ouverte (on travaille alors en mémoire).
    private(set) var storageError: String?
    @ObservationIgnored private let keyStore: any KeyStore
    @ObservationIgnored private let choices: MacEngines.Choices

    init() {
        // `-NotitiaDemoMode YES` : base en mémoire pré-remplie (captures d'écran, démos, tests manuels).
        let demoMode = UserDefaults.standard.bool(forKey: "NotitiaDemoMode")
        let paths = demoMode
            ? AppPaths(root: FileManager.default.temporaryDirectory.appending(path: "NotitiaDemo-\(UUID().uuidString)"))
            : AppPaths.default
        self.paths = paths
        let keyStore: any KeyStore = demoMode ? InMemoryKeyStore() : KeychainKeyStore()
        self.vault = AudioVault(directory: paths.recordingsDirectory, keyStore: keyStore)

        var container: ModelContainer
        do {
            container = try NotitiaSchema.makeContainer(paths: paths, inMemory: demoMode)
        } catch {
            storageError = error.localizedDescription
            container = try! NotitiaSchema.makeContainer(paths: paths, inMemory: true)
        }
        self.container = container
        let core = CoreSession(core: RustCore(), directory: paths.meetingsDirectory, keyStore: keyStore)
        let choices = MacEngines.Choices(.init(localeID: Preferences.transcriptionLocale, transcriptionEngineID: Preferences.transcriptionEngineID))
        let recorder = RecordingController(core: core, choices: choices)
        self.core = core
        self.choices = choices
        self.recorder = recorder
        self.player = AudioPlaybackController(vault: vault, core: core)
        self.keyStore = keyStore
        let linker = MeetingLinker(context: container.mainContext, core: core)
        core.onChange = { change in
            // L'enregistrement en cours relie sa réunion avant qu'elle soit rangée dans une note.
            recorder.follow(change)
            linker.follow(change)
        }

        if demoMode {
            try? paths.prepare()
            // `-NotitiaSnapshotTutorial YES` : on démarre sur le tutoriel (captures).
            let showTutorial = UserDefaults.standard.bool(forKey: "NotitiaSnapshotTutorial")
            if !showTutorial {
                SampleData.populate(container.mainContext)
                HelpContent.install(in: container.mainContext)
            }
            #if DEBUG
            // `-NotitiaDemoAudio <fichier>` : réunion de test créée à partir d'un fichier audio.
            Task { await DemoAudioImport.run(services: self) }
            #endif
            // Valeur volatile : le mode démo ne modifie pas les préférences réelles de l'utilisateur.
            var arguments = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
            arguments[Preferences.Keys.hasCompletedWelcome] = !showTutorial
            UserDefaults.standard.setVolatileDomain(arguments, forName: UserDefaults.argumentDomain)
        }
        Task { await openCore() }
    }

    var store: NotitiaStore {
        NotitiaStore(context: container.mainContext, paths: paths, vault: vault, core: core)
    }

    // MARK: Cœur

    /// Ouvre le cœur, après lui avoir donné les réunions enregistrées avant lui.
    private func openCore() async {
        let takenOver = MeetingLinker.takeOver(context: container.mainContext, directory: paths.meetingsDirectory, keyStore: keyStore)
        lendEngines()
        await core.open()
        // Le cœur les aurait scellés : sans lui, aucun texte ne reste en clair sur le disque.
        if core.opening != .open { takenOver.forEach { try? FileManager.default.removeItem(at: $0) } }
    }

    /// À refaire quand un réglage de moteur change, ou quand un modèle vient d'être installé.
    func lendEngines() {
        choices.current.localeID = Preferences.transcriptionLocale
        choices.current.transcriptionEngineID = Preferences.transcriptionEngineID
        let aiService = UserDefaults.standard.string(forKey: Preferences.Keys.aiService) ?? EngineCatalog.defaultAIServiceID
        let engines = MacEngines.all(choices, writesMinutes: aiService == FoundationModelsAIService.descriptorValue.id)
        // Le cœur ne fait encore transcrire Whisper qu'en français : Apple garde les autres langues.
        let usesNotitia = choices.current.transcriptionEngineID == EngineCatalog.notitiaTranscription.id
            && choices.current.localeID.hasPrefix("fr")
        core.lend(engines, models: usesNotitia ? models.offered() : [])
    }

    /// Le modèle mis dans l'app par le build, sinon celui posé à la main à côté des réunions.
    private var models: NotitiaModels {
        let bundled = Bundle.main.resourceURL?.appending(path: "models", directoryHint: .isDirectory)
        let written = try? Bundle.main.executableURL?.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
        let build = written.map { "\(version)-\(Int($0.timeIntervalSince1970))" } ?? version
        return NotitiaModels(folders: [bundled, paths.modelsDirectory].compactMap { $0 }, build: build)
    }

    /// La réunion entière d'un enregistrement du cœur ; `nil` tant qu'elle se lit, ou pour une réunion d'avant le cœur.
    func meeting(of recording: Recording) -> CoreMeeting? {
        guard recording.isInCore, let id = recording.meetingID else { return nil }
        return core.wholeMeeting(id)
    }

    func transcript(of recording: Recording) -> [TranscriptSegment] {
        recording.transcript(from: meeting(of: recording))
    }

    func namedTranscript(of recording: Recording) -> [TranscriptSegment] {
        recording.namedTranscript(from: meeting(of: recording))
    }

    // MARK: Actions du compte rendu

    func toggleInCore(_ action: ActionItem) {
        guard let reference = action.core else { return }
        core.send(.setDone(meeting: reference.meeting, action: reference.action, done: !action.isDone))
    }

    func setInCore(_ action: ActionItem, owner: String, due: Date?) {
        guard let reference = action.core else { return }
        let owner = owner.trimmingCharacters(in: .whitespacesAndNewlines)
        if owner != (action.owner ?? "") {
            core.send(.setOwner(meeting: reference.meeting, action: reference.action, owner: owner.isEmpty ? nil : owner))
        }
        let day = due.map { CoreDay.text($0) }
        if day != action.due.map({ CoreDay.text($0) }) {
            core.send(.setDue(meeting: reference.meeting, action: reference.action, due: day, today: CoreDay.text(.now)))
        }
    }

    /// Les jours que le cœur accepte : du jour de la réunion à un an après aujourd'hui.
    func dueRange(of action: ActionItem) -> ClosedRange<Date> {
        let calendar = Calendar.current
        let first = calendar.startOfDay(for: min(action.noteDate, .now))
        return first...(calendar.date(byAdding: .year, value: 1, to: .now) ?? .now)
    }

    // MARK: Conservation

    /// L'audio des réunions suit ce choix, que le cœur garde. Celui d'avant le cœur aussi, une fois que l'utilisateur a choisi.
    func setKeepAudio(_ keep: KeepAudio) {
        core.send(.keepAudio(keep))
        UserDefaults.standard.set(max(1, keep.days), forKey: Preferences.Keys.audioRetentionDays)
        runMaintenance()
    }

    /// Applique la politique de conservation (corbeille et audio expirés).
    func runMaintenance() {
        _ = try? store.runMaintenance(policy: Preferences.retentionPolicy)
    }
}
