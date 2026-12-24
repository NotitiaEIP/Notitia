import Foundation
import NotitiaKit
import Observation
import SwiftData

/// Pilote un enregistrement : le micro donne le son au cœur, qui le scelle, le transcrit et en tire le compte rendu.
///
/// Le même son alimente les analyses propres au Mac (rires, volume, voix), horodatées sur la même horloge que le cœur.
/// Un seul enregistrement à la fois pour toute l'application (il n'y a qu'un micro).
@Observable
final class RecordingController {
    enum State: Equatable {
        case idle, starting, recording, paused, finishing
    }

    private(set) var state: State = .idle
    private(set) var elapsed: TimeInterval = 0
    private(set) var level: Float = 0
    /// Annotations (sons, volume) de la session en cours.
    private(set) var annotations: [TranscriptAnnotation] = []
    /// Ce qui empêche l'enregistrement ou la transcription. Affiché à part : jamais dans la transcription.
    private(set) var problem: String?
    /// Un enregistrement arrêté malgré l'utilisateur, à lui dire une fois.
    var failure: String?
    private(set) var recordingID: UUID?
    private(set) var noteID: UUID?
    private(set) var engineName = ""
    /// Enregistrements dont le ton est en cours d'analyse.
    private(set) var toneAnalysisInProgress: Set<UUID> = []

    var isActive: Bool { state == .recording || state == .paused || state == .starting }

    /// Transcription de la session en cours, phrase après phrase, telle que le cœur l'a entendue.
    var segments: [TranscriptSegment] {
        meetingID.flatMap { core.wholeMeeting($0) }?.segments ?? []
    }
    /// La réunion du cœur en cours d'enregistrement, dès qu'il l'a nommée.
    private var meetingID: String?

    @ObservationIgnored private let core: CoreSession
    @ObservationIgnored private let choices: MacEngines.Choices
    @ObservationIgnored private var recorder: AudioRecorder?
    @ObservationIgnored private var pumpTask: Task<Void, Never>?
    @ObservationIgnored private var detectionTasks: [Task<Void, Never>] = []
    /// Mesures de la voix pour distinguer les locuteurs : en mémoire seulement, jetées une fois les voix séparées.
    @ObservationIgnored private var voiceTask: Task<[VoiceBlock], Never>?
    @ObservationIgnored private var expectedSpeakers: Int?
    @ObservationIgnored private var context: ModelContext?
    /// Attend la réponse de l'enregistreur du cœur à `start` ou à `stop`.
    @ObservationIgnored private var recorderWaiter: (isDone: (CoreRecorderState) -> Bool, resume: CheckedContinuation<CoreRecorderState, Never>)?
    @ObservationIgnored private var waiterTimeout: Task<Void, Never>?
    /// Réunions arrêtées dont le cœur n'a pas fini la transcription.
    @ObservationIgnored private var unfinished: [String: Unfinished] = [:]

    private struct Unfinished {
        var voice: [VoiceBlock]
        var expectedSpeakers: Int?
        var context: ModelContext
    }

    init(core: CoreSession, choices: MacEngines.Choices) {
        self.core = core
        self.choices = choices
    }

    // MARK: Démarrer

    /// Démarre l'enregistrement dans `note`. Le consentement a été confirmé par l'appelant.
    func start(note: Note, context: ModelContext, consentConfirmedAt: Date, expectedSpeakers: Int? = nil) async throws -> Recording {
        guard state == .idle else { throw AudioRecorderError.alreadyRecording }
        state = .starting
        problem = nil
        guard core.opening == .open, core.canRecord else {
            state = .idle
            throw RecordingError.coreClosed
        }
        guard await AudioRecorder.requestPermission() else {
            state = .idle
            throw AudioRecorderError.permissionDenied
        }

        // Les tags de la note aident le moteur à reconnaître les noms propres et le jargon.
        let engineID = Preferences.transcriptionEngineID
        let localeID = Preferences.transcriptionLocale
        choices.current = .init(localeID: localeID, contextualStrings: note.tags.map(\.name), transcriptionEngineID: engineID)
        // Celui qui transcrira vraiment : Apple remplace l'IA de Notitia si son modèle manque.
        let engine = core.speech.isNotitia ? EngineCatalog.notitiaTranscription : EngineCatalog.transcriptionEngine(id: engineID).descriptor
        let recording = Recording(localeIdentifier: localeID, engineName: engine.displayName, consentConfirmedAt: consentConfirmedAt, note: note)
        context.insert(recording)
        self.context = context
        self.expectedSpeakers = expectedSpeakers
        recordingID = recording.uid
        noteID = note.uid
        engineName = engine.displayName
        annotations = []
        elapsed = 0

        do {
            let answer = await ask(.start(offsetMinutes: TimeZone.current.secondsFromGMT() / 60)) { state in
                switch state {
                case .recording, .failed: true
                default: false
                }
            }
            guard case .recording = answer else {
                if case .failed(let problem) = answer { throw RecordingError(problem: problem) }
                throw RecordingError.unavailable
            }
            let recorder = AudioRecorder()
            let core = core
            let audio = try recorder.start { core.hear($0) } onCut: { [weak self] in
                Task { @MainActor in self?.microphoneCut() }
            }
            self.recorder = recorder
            analyze(audio)
            state = .recording
            if engine.id == AppleSpeechTranscriptionEngine.descriptorValue.id { checkModel(localeID) }
            try? context.save()
            return recording
        } catch {
            // Rien n'a été entendu : le cœur ne garde pas une réunion vide.
            core.send(.stop)
            core.send(.dismiss)
            context.delete(recording)
            reset()
            throw error
        }
    }

    /// Sans modèle, la réunion s'enregistre quand même : le cœur la transcrira une fois le modèle installé.
    private func checkModel(_ localeID: String) {
        Task {
            let status = await AppleSpeechTranscriptionEngine.modelStatus(for: Locale(identifier: localeID))
            guard isActive, status != .installed else { return }
            problem = switch status {
            case .notInstalled, .downloading:
                String(localized: "Le modèle de cette langue n'est pas installé. La réunion s'enregistre, et sera transcrite dès que vous l'aurez installé dans Réglages › Transcription.")
            default:
                String(localized: "La transcription n'est pas disponible pour cette langue sur ce Mac. L'audio est enregistré.")
            }
        }
    }

    /// Un flux par analyse : chacune reçoit tous les blocs audio.
    private func analyze(_ audio: AsyncStream<AudioChunk>) {
        var inputs: [AsyncStream<AudioChunk>.Continuation] = []
        let detectors: [any AnnotationDetector] = Preferences.annotateSounds ? [SoundEventDetector(), LevelAnnotationDetector()] : []
        detectionTasks = detectors.map { detector in
            let (detectorAudio, detectorInput) = AsyncStream.makeStream(of: AudioChunk.self, bufferingPolicy: .bufferingNewest(256))
            inputs.append(detectorInput)
            return Task { [weak self] in
                // Une analyse des sons qui échoue ne doit pas interrompre l'enregistrement.
                do {
                    for try await annotation in detector.detect(audio: detectorAudio) {
                        self?.annotations.append(annotation)
                    }
                } catch {}
            }
        }
        if Preferences.separateSpeakers {
            let (voiceAudio, voiceInput) = AsyncStream.makeStream(of: AudioChunk.self, bufferingPolicy: .bufferingNewest(256))
            inputs.append(voiceInput)
            voiceTask = Task { await VoiceFeatureCollector.collect(voiceAudio) }
        }
        let allInputs = inputs
        pumpTask = Task { [weak self] in
            for await chunk in audio {
                self?.level = chunk.level
                self?.elapsed = chunk.time + chunk.duration
                allInputs.forEach { $0.yield(chunk) }
            }
            allInputs.forEach { $0.finish() }
            self?.level = 0
        }
    }

    // MARK: Pause et arrêt

    func togglePause() {
        switch state {
        case .recording:
            recorder?.pause()
            core.send(.pause)
            state = .paused
            level = 0
        case .paused:
            do {
                if recorder?.isCapturing != true { try recorder?.restart() }
                recorder?.resume()
                core.send(.resume)
                problem = nil
                state = .recording
            } catch {
                problem = error.localizedDescription
            }
        default:
            break
        }
    }

    /// Le micro a disparu : ce qui est enregistré est gardé, et « Reprendre » réessaie avec le micro du moment.
    private func microphoneCut() {
        guard state == .recording else { return }
        recorder?.pause()
        core.send(.cut(problem: "unavailable"))
        state = .paused
        level = 0
        problem = String(localized: "Le micro s'est coupé. Ce qui est enregistré est gardé : reprenez quand un micro est branché.")
    }

    /// Arrête. La fin de la transcription, les locuteurs et le compte rendu arrivent ensuite, sans bloquer l'app.
    func stop() async {
        guard state == .recording || state == .paused, let recorder else { return }
        state = .finishing
        recorder.stop()
        // Déjà arrêté si le cœur a échoué de lui-même : il ne répondrait pas une seconde fois.
        if core.recorder.take != nil { _ = await ask(.stop) { $0.take == nil } }
        let meeting = meetingID
        await pumpTask?.value
        for task in detectionTasks { await task.value }
        let voice = await voiceTask?.value ?? []

        if let context, let recording = currentRecording() {
            recording.annotations = annotations.mergingOverlaps()
            if recording.duration == 0 { recording.duration = elapsed }
            recording.note?.updatedAt = .now
            try? context.save()
            if let meeting {
                unfinished[meeting] = Unfinished(voice: voice, expectedSpeakers: expectedSpeakers, context: context)
                finishIfWhole(meeting)
            }
        } else if let meeting {
            // Note supprimée pendant l'enregistrement : la réunion part avec elle.
            core.delete([meeting])
        }
        reset()
    }

    private func reset() {
        recorder = nil
        context = nil
        pumpTask = nil
        detectionTasks = []
        voiceTask = nil
        expectedSpeakers = nil
        recordingID = nil
        meetingID = nil
        noteID = nil
        annotations = []
        level = 0
        problem = nil
        state = .idle
    }

    // MARK: Suivre le cœur

    func follow(_ change: CoreSession.Change) {
        switch change {
        case .recorder(let recorder):
            if let meeting = recorder.take?.meeting { link(meeting) }
            if let waiter = recorderWaiter, waiter.isDone(recorder) {
                recorderWaiter = nil
                waiterTimeout?.cancel()
                waiter.resume.resume(returning: recorder)
            } else if case .failed(let problem) = recorder, isActive {
                // Le disque est plein, par exemple : ce que le cœur a pu écrire est gardé.
                Task {
                    await stop()
                    failure = RecordingError(problem: problem).localizedDescription
                    core.send(.dismiss)
                }
            }
        case .changed(let meeting):
            finishIfWhole(meeting.id)
        case .removed(let ids):
            ids.forEach { unfinished[$0] = nil }
        case .listed, .trashed:
            break
        }
    }

    /// Le cœur nomme la réunion dès qu'il a de quoi écrire. Noté tout de suite dans la base : si l'app s'arrête, la réunion
    /// garde sa note.
    private func link(_ meeting: String) {
        guard meetingID != meeting, let recording = currentRecording() else { return }
        meetingID = meeting
        recording.meetingID = meeting
        try? context?.save()
        core.load(meeting)
        if let title = recording.note?.title, !title.isEmpty { core.send(.rename(meeting: meeting, title: title)) }
    }

    private func ask(_ request: CoreRequest, until isDone: @escaping (CoreRecorderState) -> Bool) async -> CoreRecorderState {
        await withCheckedContinuation { continuation in
            recorderWaiter = (isDone, continuation)
            core.send(request)
            // Un bouton ne reste jamais sans réponse, même si le cœur n'en donne pas.
            waiterTimeout = Task {
                try? await Task.sleep(for: .seconds(15))
                guard !Task.isCancelled, let waiter = recorderWaiter else { return }
                recorderWaiter = nil
                waiter.resume.resume(returning: core.recorder)
            }
        }
    }

    /// La transcription est entière : attribue les phrases aux voix, scelle l'original, puis analyse le ton si demandé.
    private func finishIfWhole(_ meeting: String) {
        guard let pending = unfinished[meeting], core.recorder.take?.meeting != meeting,
              let listed = core.meeting(meeting), listed.transcribedMs == nil else { return }
        unfinished[meeting] = nil
        Task {
            guard let whole = await core.read(meeting), let recording = recording(of: meeting, in: pending.context) else { return }
            if !pending.voice.isEmpty {
                let segments = whole.segments, voice = pending.voice
                let options = SpeakerDiarization.Options(expectedSpeakers: pending.expectedSpeakers)
                // Les locuteurs sont attribués avant de sceller : ils font partie de la transcription d'origine.
                recording.setSpeakers(from: await Task.detached {
                    SpeakerDiarization.label(segments, voice: voice, options: options)
                }.value)
            }
            guard recording.modelContext != nil else { return }
            recording.seal(from: whole)
            try? pending.context.save()
            if Preferences.analyzeTone { analyzeTone(of: recording) }
        }
    }

    // MARK: Ton

    /// Analyse le ton des passages (texte seulement) et remplace les annotations de ton précédentes.
    /// Ne modifie pas l'empreinte : le ton est une interprétation, pas un élément capté.
    func analyzeTone(of recording: Recording) {
        let id = recording.uid
        guard !toneAnalysisInProgress.contains(id) else { return }
        toneAnalysisInProgress.insert(id)
        let locale = Locale(identifier: recording.localeIdentifier)
        Task { [weak self, core] in
            var meeting: CoreMeeting?
            if let meetingID = recording.meetingID { meeting = await core.read(meetingID) }
            let segments = recording.modelContext == nil ? [] : recording.transcript(from: meeting)
            let tones = segments.isEmpty ? [] : await ToneAnalyzer().analyze(segments, locale: locale)
            if recording.modelContext != nil {
                recording.annotations = recording.annotations.filter { $0.kind != .tone } + tones
                try? recording.modelContext?.save()
            }
            self?.toneAnalysisInProgress.remove(id)
        }
    }

    // MARK: Base

    // Relu par son identifiant : une référence faible à un modèle SwiftData peut tomber à `nil` après la sauvegarde.
    private func currentRecording() -> Recording? {
        guard let context, let id = recordingID else { return nil }
        return try? context.fetch(FetchDescriptor<Recording>(predicate: #Predicate { $0.uid == id })).first
    }

    private func recording(of meeting: String, in context: ModelContext) -> Recording? {
        try? context.fetch(FetchDescriptor<Recording>(predicate: #Predicate { $0.meetingID == meeting })).first
    }
}

enum RecordingError: LocalizedError {
    case coreClosed, denied, busy, storage, unavailable

    /// Le problème tel que le cœur le nomme.
    init(problem: String) {
        self = switch problem {
        case "denied": .denied
        case "busy": .busy
        case "storage": .storage
        default: .unavailable
        }
    }

    var errorDescription: String? {
        switch self {
        case .coreClosed: String(localized: "Le dossier des réunions ou sa clé de chiffrement n'est pas accessible. Déverrouillez le trousseau de ce Mac, puis relancez Notitia.")
        case .denied: AudioRecorderError.permissionDenied.errorDescription
        case .busy: String(localized: "Le micro est utilisé par une autre application.")
        case .storage: String(localized: "La réunion n'a pas pu être écrite sur le disque. Vérifiez l'espace disponible.")
        case .unavailable: String(localized: "L'enregistrement n'est pas disponible pour l'instant.")
        }
    }
}
