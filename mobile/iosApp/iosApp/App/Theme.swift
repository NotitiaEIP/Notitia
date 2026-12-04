import SwiftUI
import UIKit

extension Color {
    // The one accent of every Notitia app, #882DCD, lighter in dark mode to stay readable.
    static let notitia = Color(uiColor: UIColor { traits in
        traits.userInterfaceStyle == .dark
            ? UIColor(red: 0.72, green: 0.50, blue: 0.93, alpha: 1)
            : UIColor(red: 0x88 / 255, green: 0x2D / 255, blue: 0xCD / 255, alpha: 1)
    })

    // Initials of the people of a meeting: violet and gray only, the speaker colors stay in the transcript.
    static let initialsBackground = Color(uiColor: UIColor { traits in
        traits.userInterfaceStyle == .dark
            ? UIColor(red: 0.24, green: 0.17, blue: 0.31, alpha: 1)
            : UIColor(red: 0xF0 / 255, green: 0xE9 / 255, blue: 0xF7 / 255, alpha: 1)
    })
}

// The app speaks French only until the Greenlight: dates follow it, whatever the language of the phone.
extension Locale {
    static let app = Locale(identifier: "fr_FR")
}

// One color per person, in the transcript only: the one exception to the violet.
enum SpeakerPalette {
    static let colors: [Color] = [.blue, .teal, .orange, .pink, .indigo, .brown]

    // « Locuteur 3 » always takes the same color, even renamed.
    static func color(for speaker: String) -> Color {
        let digits = speaker.reversed().prefix { $0.isNumber }.reversed()
        let index = Int(String(digits)).map { $0 - 1 }
            ?? abs(speaker.unicodeScalars.reduce(0) { $0 &+ Int($1.value) })
        return colors[((index % colors.count) + colors.count) % colors.count]
    }
}
