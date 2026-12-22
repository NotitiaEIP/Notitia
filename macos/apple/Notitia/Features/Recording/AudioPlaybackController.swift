import AVFoundation
import Foundation
import NotitiaKit
import Observation

/// Lecture d'un enregistrement chiffré, synchronisée avec la transcription.
///
/// L'audio d'une réunion du cœur se lit par morceaux, en mémoire (`CoreAudioPlayer`). Celui d'une réunion d'avant le cœur
/// est déchiffré dans un fichier temporaire supprimé dès l'arrêt de la lecture.
@Observable
final class AudioPlaybackController: NSObject, AVAudioPlayerDelegate {
    private(set) var recordingID: UUID?
    private(set) var currentTime: TimeInterval = 0
    private(set) var isPlaying = false
    var errorMessage: String?

    @ObservationIgnored private let vault: AudioVault
    @ObservationIgnored private let core: CoreSession
    @ObservationIgnored private var player: AVAudioPlayer?
    @ObservationIgnored private var corePlayer: CoreAudioPlayer?
    @ObservationIgnored private var temporaryFile: URL?
    @ObservationIgnored private var timer: Timer?

    init(vault: AudioVault, core: CoreSession) {
        self.vault = vault
        self.core = core
    }

    func play(_ recording: Recording, from time: TimeInterval? = nil) {
        let id = recording.uid
        if recordingID != id { stop() }
        do {
            if recording.isInCore, let meeting = recording.meetingID {
                try play(meeting: meeting, of: recording, from: time)
                isPlaying = true
                startTimer()
                return
            }
            if player == nil {
                let file = try vault.decryptToTemporaryFile(id)
                temporaryFile = file
                let player = try AVAudioPlayer(contentsOf: file)
                player.delegate = self
                player.prepareToPlay()
                self.player = player
                recordingID = id
            }
            if let time { player?.currentTime = max(0, time) }
            player?.play()
            isPlaying = true
            startTimer()
        } catch {
            errorMessage = error.localizedDescription
            stop()
        }
    }

    private func play(meeting: String, of recording: Recording, from time: TimeInterval?) throws {
        if let corePlayer {
            if let time { try corePlayer.play(from: time) } else { try corePlayer.resume() }
            return
        }
        let player = CoreAudioPlayer(core: core, meeting: meeting, duration: recording.duration)
        player.onEnd = { [weak self] in self?.stop() }
        player.onError = { [weak self] _ in
            self?.stop()
            self?.errorMessage = String(localized: "L'audio de cette réunion n'a pas pu être lu.")
        }
        corePlayer = player
        recordingID = recording.uid
        try player.play(from: time ?? 0)
    }

    func pause() {
        corePlayer?.pause()
        player?.pause()
        isPlaying = false
        timer?.invalidate()
    }

    func toggle(_ recording: Recording) {
        if recordingID == recording.uid, isPlaying { pause() } else { play(recording) }
    }

    func stop() {
        corePlayer?.stop()
        corePlayer = nil
        player?.stop()
        player = nil
        timer?.invalidate()
        timer = nil
        isPlaying = false
        currentTime = 0
        recordingID = nil
        if let file = temporaryFile {
            try? FileManager.default.removeItem(at: file)
            temporaryFile = nil
        }
    }

    private func startTimer() {
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.currentTime = self?.corePlayer?.currentTime ?? self?.player?.currentTime ?? 0
            }
        }
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor in self.stop() }
    }
}
