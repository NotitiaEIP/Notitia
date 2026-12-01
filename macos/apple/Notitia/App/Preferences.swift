import AppKit
import Foundation
import NotitiaKit

/// Clés des préférences utilisateur (`@AppStorage`).
enum Preferences {
    enum Keys {
        static let hasCompletedWelcome = "hasCompletedWelcome"
        static let askConsentBeforeRecording = "askConsentBeforeRecording"
        static let audioRetentionDays = "audioRetentionDays" // 0 = conserver
        static let transcriptionLocale = "transcriptionLocale"
        static let transcriptionEngine = "transcriptionEngine"
        static let aiService = "aiService"
        static let noteSortOrder = "noteSortOrder"
        static let appearance = "appearance"
        /// Annoter les sons (rires, applaudissements) et le volume pendant l'enregistrement. Activé par défaut.
        static let annotateSounds = "annotateSounds"
        /// Analyser le ton des passages (texte seulement) après l'enregistrement. Désactivé par défaut (opt-in).
        static let analyzeTone = "analyzeTone"
        /// Distinguer les voix (« Locuteur 1, 2… ») à l'arrêt de l'enregistrement. Activé par défaut.
        static let separateSpeakers = "separateSpeakers"
    }

    static var annotateSounds: Bool {
        UserDefaults.standard.object(forKey: Keys.annotateSounds) as? Bool ?? true
    }

    static var separateSpeakers: Bool {
        UserDefaults.standard.object(forKey: Keys.separateSpeakers) as? Bool ?? true
    }

    static var analyzeTone: Bool {
        UserDefaults.standard.bool(forKey: Keys.analyzeTone)
    }

    static var transcriptionEngineID: String {
        UserDefaults.standard.string(forKey: Keys.transcriptionEngine) ?? EngineCatalog.defaultTranscriptionEngineID
    }

    static var retentionPolicy: RetentionPolicy {
        let days = UserDefaults.standard.integer(forKey: Keys.audioRetentionDays)
        return RetentionPolicy(audioRetentionDays: days > 0 ? days : nil)
    }

    static var transcriptionLocale: String {
        UserDefaults.standard.string(forKey: Keys.transcriptionLocale) ?? "fr_FR"
    }

    static let transcriptionLocales: [(id: String, name: String)] = [
        ("fr_FR", "Français"),
        ("en_US", "Anglais (États-Unis)"),
        ("en_GB", "Anglais (Royaume-Uni)"),
        ("es_ES", "Espagnol"),
        ("de_DE", "Allemand"),
        ("zh_CN", "Chinois (mandarin)"),
    ]
}

/// Apparence choisie dans Réglages › Général : celle du système, claire ou sombre.
enum AppAppearance: String, CaseIterable, Identifiable {
    case system, light, dark

    var id: String { rawValue }

    var label: String {
        switch self {
        case .system: String(localized: "Comme le système")
        case .light: String(localized: "Claire")
        case .dark: String(localized: "Sombre")
        }
    }

    /// Appliquée à toute l'app, réglages compris ; `nil` suit le système.
    @MainActor
    func apply() {
        NSApp.appearance = switch self {
        case .system: nil
        case .light: NSAppearance(named: .aqua)
        case .dark: NSAppearance(named: .darkAqua)
        }
    }

    static var current: AppAppearance {
        UserDefaults.standard.string(forKey: Preferences.Keys.appearance).flatMap(AppAppearance.init(rawValue:)) ?? .system
    }
}

/// Ordre de tri de la liste des notes.
enum NoteSortOrder: String, CaseIterable, Identifiable {
    case modified, created, title

    var id: String { rawValue }

    var label: String {
        switch self {
        case .modified: String(localized: "Date de modification")
        case .created: String(localized: "Date de création")
        case .title: String(localized: "Titre")
        }
    }
}
