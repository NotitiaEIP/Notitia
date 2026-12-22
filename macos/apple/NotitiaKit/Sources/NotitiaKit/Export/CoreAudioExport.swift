@preconcurrency import AVFoundation
import Foundation

/// Écrit l'audio d'une réunion du cœur en AAC, pour l'export que l'utilisateur a demandé.
@MainActor
public enum CoreAudioExport {
    public static func write(_ meeting: String, of core: CoreSession, to url: URL) async throws {
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        guard let format = AVAudioFormat(standardFormatWithSampleRate: PCM16.sampleRate, channels: 1) else { return }
        let file = try AVAudioFile(forWriting: url, settings: [
            AVFormatIDKey: kAudioFormatMPEG4AAC,
            AVSampleRateKey: PCM16.sampleRate,
            AVNumberOfChannelsKey: 1,
            AVEncoderBitRateKey: 32_000,
        ], commonFormat: .pcmFormatFloat32, interleaved: false)
        defer { file.close() }
        var place = 0
        while true {
            let sound = try await core.sound(of: meeting, fromMs: place, lengthMs: 60_000)
            guard let buffer = AudioChunk(samples: PCM16.samples(sound), sampleRate: PCM16.sampleRate).pcmBuffer(format: format) else { break }
            try file.write(from: buffer)
            place += 60_000
        }
    }
}
