@preconcurrency import AVFoundation
import Foundation
import NotitiaKit

/// Joue l'audio d'une réunion du cœur, demandé par morceaux et jamais écrit en clair sur le disque.
final class CoreAudioPlayer {
    /// Appelé quand la lecture arrive au bout.
    var onEnd: (() -> Void)?
    var onError: ((any Error) -> Void)?

    private let core: CoreSession
    private let meeting: String
    private let duration: TimeInterval
    private let engine = AVAudioEngine()
    private let node = AVAudioPlayerNode()
    private let format = AVAudioFormat(standardFormatWithSampleRate: PCM16.sampleRate, channels: 1)
    private var feeding: Task<Void, Never>?
    /// Place, dans la réunion, du premier échantillon donné au lecteur.
    private var origin: TimeInterval = 0
    private var lastTime: TimeInterval = 0

    private static let pieceMs = 5_000

    init(core: CoreSession, meeting: String, duration: TimeInterval) {
        self.core = core
        self.meeting = meeting
        self.duration = duration
        engine.attach(node)
        engine.connect(node, to: engine.mainMixerNode, format: format)
    }

    var currentTime: TimeInterval {
        if node.isPlaying, let rendered = node.lastRenderTime, let played = node.playerTime(forNodeTime: rendered) {
            lastTime = min(duration, origin + max(0, Double(played.sampleTime) / played.sampleRate))
        }
        return lastTime
    }

    func play(from time: TimeInterval) throws {
        feeding?.cancel()
        node.stop()
        origin = min(max(0, time), duration)
        lastTime = origin
        if !engine.isRunning { try engine.start() }
        node.play()
        feed(from: Int(origin * 1000))
    }

    func resume() throws {
        if !engine.isRunning { try engine.start() }
        node.play()
    }

    func pause() {
        _ = currentTime
        node.pause()
    }

    func stop() {
        feeding?.cancel()
        feeding = nil
        node.stop()
        engine.stop()
    }

    /// Deux morceaux d'avance : assez pour ne jamais manquer de son, peu pour ne pas garder la réunion en mémoire.
    private func feed(from start: Int) {
        guard let format else { return }
        let core = core, meeting = meeting
        let (played, onPlayed) = AsyncStream.makeStream(of: Void.self)
        feeding = Task { [weak self] in
            var place = start
            var waiting = 0
            var ends = played.makeAsyncIterator()
            do {
                while !Task.isCancelled {
                    let samples = PCM16.samples(try await core.sound(of: meeting, fromMs: place, lengthMs: Self.pieceMs))
                    guard !Task.isCancelled, !samples.isEmpty,
                          let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(samples.count)),
                          let channel = buffer.floatChannelData?[0] else { break }
                    for (index, sample) in samples.enumerated() { channel[index] = sample }
                    buffer.frameLength = AVAudioFrameCount(samples.count)
                    self?.schedule(buffer) { onPlayed.yield() }
                    place += Self.pieceMs
                    waiting += 1
                    if waiting > 2 {
                        await ends.next()
                        waiting -= 1
                    }
                }
                while waiting > 0, !Task.isCancelled {
                    await ends.next()
                    waiting -= 1
                }
                if !Task.isCancelled { self?.onEnd?() }
            } catch {
                if !Task.isCancelled { self?.onError?(error) }
            }
        }
    }

    private func schedule(_ buffer: AVAudioPCMBuffer, onPlayed: @escaping @Sendable () -> Void) {
        // Appelé depuis un fil d'AVFoundation.
        node.scheduleBuffer(buffer, completionCallbackType: .dataPlayedBack) { @Sendable _ in onPlayed() }
    }
}
