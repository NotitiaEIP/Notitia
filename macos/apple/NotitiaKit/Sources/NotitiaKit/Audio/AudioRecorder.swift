@preconcurrency import AVFoundation
import Foundation

public enum AudioRecorderError: LocalizedError {
    case permissionDenied
    case noInputDevice
    case alreadyRecording

    public var errorDescription: String? {
        switch self {
        case .permissionDenied: "L'accès au microphone a été refusé. Autorisez Notitia dans Réglages Système › Confidentialité et sécurité › Microphone."
        case .noInputDevice: "Aucun microphone n'est disponible."
        case .alreadyRecording: "Un enregistrement est déjà en cours."
        }
    }
}

/// Capture le micro avec AVAudioEngine.
///
/// - donne le son au cœur en 16 bits à 16 kHz, qui le compresse et le scelle au fur et à mesure : rien n'est écrit en clair ;
/// - publie un flux d'`AudioChunk` mono, sur la même horloge (pauses exclues), pour les analyses de l'app (sons, niveau,
///   voix) et l'indicateur de niveau.
public final class AudioRecorder: @unchecked Sendable {
    // Refait à chaque reprise après une coupure : un micro débranché laisse l'ancien moteur dans un état inutilisable.
    private var engine = AVAudioEngine()
    private let lock = NSLock()
    private var onSound: (@Sendable (Data) -> Void)?
    private var continuation: AsyncStream<AudioChunk>.Continuation?
    private var converter: PCMConverter?
    private var isPaused = false
    private var elapsed: TimeInterval = 0
    private var isRunning = false
    private var observer: (any NSObjectProtocol)?

    public init() {}

    public static var permissionStatus: AVAudioApplication.recordPermission {
        AVAudioApplication.shared.recordPermission
    }

    public static func requestPermission() async -> Bool {
        await AVAudioApplication.requestRecordPermission()
    }

    /// Démarre la capture et renvoie le flux audio. `onSound` est appelé depuis le fil audio.
    ///
    /// `onCut` : le micro a changé ou disparu, et la capture n'a pas pu reprendre seule. `restart` réessaie.
    public func start(onSound: @escaping @Sendable (Data) -> Void, onCut: @escaping @Sendable () -> Void) throws -> AsyncStream<AudioChunk> {
        guard !isRunning else { throw AudioRecorderError.alreadyRecording }
        let (stream, continuation) = AsyncStream.makeStream(of: AudioChunk.self, bufferingPolicy: .bufferingNewest(256))
        lock.withLock {
            self.onSound = onSound
            self.continuation = continuation
            elapsed = 0
            isPaused = false
        }
        do {
            try capture()
        } catch {
            stop()
            throw error
        }
        isRunning = true
        // Casque branché, micro retiré : AVAudioEngine s'arrête sans prévenir autrement.
        observer = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: nil, queue: .main) { [weak self] note in
            guard let self, isRunning, (note.object as? AVAudioEngine) === engine, !engine.isRunning else { return }
            do { try restart() } catch { onCut() }
        }
        return stream
    }

    /// Reprend la capture avec le micro du moment, sur la même horloge.
    public func restart() throws {
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        engine = AVAudioEngine()
        try capture()
    }

    public var isCapturing: Bool { engine.isRunning }

    public func pause() {
        lock.withLock { isPaused = true }
    }

    public func resume() {
        lock.withLock { isPaused = false }
    }

    /// Arrête la capture et ferme le flux. Le son déjà donné est chez le cœur.
    public func stop() {
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        isRunning = false
        lock.withLock {
            continuation?.finish()
            continuation = nil
            onSound = nil
            converter = nil
        }
    }

    private func capture() throws {
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.channelCount > 0, format.sampleRate > 0,
              let mono = AVAudioFormat(standardFormatWithSampleRate: format.sampleRate, channels: 1),
              let sound = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: PCM16.sampleRate, channels: 1, interleaved: true)
        else { throw AudioRecorderError.noInputDevice }
        let converter = try PCMConverter(from: mono, to: sound)
        lock.withLock { self.converter = converter }
        input.installTap(onBus: 0, bufferSize: 4096, format: format) { [weak self] buffer, _ in
            self?.handle(buffer, mono: mono)
        }
        engine.prepare()
        do {
            try engine.start()
        } catch {
            input.removeTap(onBus: 0)
            throw error
        }
    }

    private func handle(_ buffer: AVAudioPCMBuffer, mono: AVAudioFormat) {
        lock.lock()
        defer { lock.unlock() }
        // Copie mono (premier canal) : on ne partage jamais le tampon audio.
        guard !isPaused, let onSound, let channel = buffer.floatChannelData?[0] else { return }
        let samples = Array(UnsafeBufferPointer(start: channel, count: Int(buffer.frameLength)))
        let chunk = AudioChunk(samples: samples, sampleRate: buffer.format.sampleRate, time: elapsed)
        guard let copy = chunk.pcmBuffer(format: mono) else { return }
        if let converted = try? converter?.convert(copy), let pcm = converted.int16ChannelData?[0] {
            onSound(PCM16.data(UnsafeBufferPointer(start: pcm, count: Int(converted.frameLength))))
        }
        elapsed += chunk.duration
        continuation?.yield(chunk)
    }
}
