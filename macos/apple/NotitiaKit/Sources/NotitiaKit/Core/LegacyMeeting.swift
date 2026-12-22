import Foundation

/// Une réunion d'avant le cœur, écrite dans son format (`.notitia` version 2, docs/adr/0003). Le fichier est en clair le
/// temps que le cœur s'ouvre : il le relit alors et le scelle.
struct LegacyMeeting {
    var id: UUID
    var startedAt: Date
    var duration: TimeInterval
    var title: String
    var segments: [TranscriptSegment]

    /// Le cœur nomme ses réunions en minuscules.
    static func name(_ id: UUID) -> String { id.uuidString.lowercased() }

    /// `nil` sans aucune phrase : le cœur n'aurait rien à en faire.
    init?(id: UUID, startedAt: Date, duration: TimeInterval, title: String, segments: [TranscriptSegment]) {
        let said = segments.filter { $0.isFinal && !$0.text.isEmpty }.sorted { $0.start < $1.start }
        guard !said.isEmpty else { return nil }
        self.id = id
        self.startedAt = startedAt
        self.duration = duration
        self.title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        self.segments = said
    }

    var json: Data? {
        let last = segments.map(\.end).max() ?? 0
        var meeting: [String: Any] = [
            "id": Self.name(id),
            "startedAt": CoreJSON.text(startedAt),
            "durationMs": Self.milliseconds(max(duration, last)),
            "modifiedAt": CoreJSON.text(startedAt),
            // Remplacé par l'appareil du cœur, qui s'approprie une réunion sans enregistreur.
            "device": "mac",
            "minutes": ["type": "unavailable"],
        ]
        if !title.isEmpty { meeting["title"] = title }
        // Une seule ligne par instant : le cœur désigne une ligne par sa place dans l'audio.
        var lines: [[String: Any]] = []
        var previous = -1
        for segment in segments {
            let at = max(Self.milliseconds(segment.start), previous + 1)
            previous = at
            var line: [String: Any] = ["atMs": at, "text": segment.text]
            if let speaker = segment.speaker { line["speaker"] = speaker }
            lines.append(line)
        }
        meeting["transcript"] = lines
        return try? JSONSerialization.data(withJSONObject: ["version": 2, "meeting": meeting] as [String: Any])
    }

    /// Le fichier écrit, ou `nil` s'il y en avait déjà un.
    func write(into directory: URL) -> URL? {
        let file = directory.appending(path: Self.name(id) + ".notitia")
        guard !FileManager.default.fileExists(atPath: file.path(percentEncoded: false)), let json else { return nil }
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return (try? json.write(to: file, options: .atomic)) == nil ? nil : file
    }

    private static func milliseconds(_ time: TimeInterval) -> Int {
        guard time.isFinite else { return 0 }
        return Int((min(max(time, 0), 86_400_000) * 1000).rounded())
    }
}
