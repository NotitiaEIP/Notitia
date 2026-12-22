import Foundation

/// La clé des réunions (docs/adr/0007) : 32 octets tirés une fois, gardés dans le trousseau de ce Mac, donnés au cœur
/// à l'ouverture. Le cœur scelle avec elle les réunions et leur audio.
public enum MeetingsKey {
    public static let account = "meetings-key"
    static let byteCount = 32

    /// `nil` : pas de clé utilisable. Les réunions s'ouvrent quand même, et rien ne s'enregistre.
    ///
    /// Une clé qui n'a pas pu être lue n'est jamais remplacée : les réunions déjà scellées deviendraient illisibles.
    public static func read(from store: any KeyStore) -> Data? {
        do {
            if let kept = try store.data(for: account) {
                return kept.count == byteCount ? kept : nil
            }
            var generator = SystemRandomNumberGenerator()
            let drawn = Data((0..<byteCount).map { _ in UInt8.random(in: .min ... .max, using: &generator) })
            try store.set(drawn, for: account)
            // Relue : une clé que le trousseau n'a pas gardée perdrait les réunions au lancement suivant.
            return try store.data(for: account) == drawn ? drawn : nil
        } catch {
            return nil
        }
    }
}
