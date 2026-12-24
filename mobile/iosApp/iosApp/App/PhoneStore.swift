import Foundation
import Observation
import Shared

// What the screens show, as the shared Kotlin code tells it. Kotlin calls back on the main thread.
@MainActor
@Observable
final class PhoneStore {
    private(set) var meetings: [MeetingRow]?
    private(set) var recorder = RecorderSnapshot(phase: .idle, startedAtMs: 0, recordedMs: 0, level: 0, problem: nil)
    private(set) var actions: ActionsBoard?
    // As the core names the choice: untilHeard, day, week or month. nil until the core has said.
    private(set) var keepAudio: String?
    // Whether Notitia hears the meetings with its own model, not Apple's.
    private(set) var hearsItself = false

    // The Ask conversations, newest first. Kept in memory only: on disk they would need the core's sealed storage,
    // as they quote the meetings (product rule 3).
    var conversations: [Conversation] = []

    // The screens that follow one meeting watch it themselves, for as long as they show it.
    @ObservationIgnored let phone: Phone
    let models: AppleModels
    @ObservationIgnored private var watches: [Watch] = []

    init(core: RustCore) {
        let models = AppleModels()
        let phone = Phone(core: core, models: models.offer)
        self.models = models
        self.phone = phone
        watches = [
            phone.watchMeetings { [weak self] rows in
                MainActor.assumeIsolated { self?.meetings = rows }
            },
            phone.watchRecorder { [weak self] snapshot in
                MainActor.assumeIsolated { self?.recorder = snapshot }
            },
            phone.watchActions { [weak self] board in
                MainActor.assumeIsolated { self?.actions = board }
            },
            phone.watchKeepAudio { [weak self] choice in
                MainActor.assumeIsolated { self?.keepAudio = choice }
            },
            phone.watchOwnEar { [weak self] own in
                MainActor.assumeIsolated { self?.hearsItself = own.boolValue }
            },
        ]
    }

    var isRecording: Bool {
        [.recording, .paused, .interrupted].contains(recorder.phase)
    }

    // At launch and each time the app comes back: the day may have turned, a model may have come.
    func comeBack() {
        phone.showToday()
        models.refresh()
    }

    func startRecording() { phone.startRecording() }

    func togglePause() { phone.togglePause() }

    func stopRecording() { phone.stopRecording() }

    func dismissFailure() { phone.dismissFailure() }

    func rename(_ id: String, to title: String) { phone.rename(id: id, title: title) }

    func rewrite(_ id: String) { phone.rewrite(id: id) }

    func delete(_ id: String) { phone.delete(id: id) }

    func setDone(_ action: ActionRow, _ done: Bool) {
        phone.setDone(meetingId: action.meetingId, actionId: action.actionId, done: done)
    }

    func setKeepAudio(_ choice: String) { phone.keepAudio(choice: choice) }
}

// One exchange of a conversation. reply stays nil while Notitia looks.
struct Exchange: Identifiable {
    let id = UUID()
    let question: String
    var reply: AskReply?
}

struct Conversation: Identifiable {
    let id = UUID()
    let startedAt = Date()
    var exchanges: [Exchange] = []

    var title: String { exchanges.first?.question ?? "Nouvelle conversation" }
}
