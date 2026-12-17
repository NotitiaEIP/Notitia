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

// One color per person, in the transcript only: the one exception to the violet. The nine of DESIGN.md, dark then
// light, in the place the core gives each person (docs/adr/0024-personnes.md), as on Android and the computer.
enum SpeakerPalette {
    private static let pairs: [(dark: UInt32, light: UInt32)] = [
        (0x5AA9FF, 0x1E6CCC), (0x2CC7B5, 0x0E7C70), (0xF5B83D, 0x966100),
        (0xFF7AB6, 0xC2266F), (0x9BD84A, 0x4D7A12), (0xFF8A4C, 0xB4501A),
        (0x8C8FFE, 0x635CE4), (0x04C5F8, 0x047898), (0xF9EA02, 0x78710D),
    ]

    static let colors: [Color] = pairs.map { pair in
        Color(uiColor: UIColor { traits in rgb(traits.userInterfaceStyle == .dark ? pair.dark : pair.light) })
    }

    // place is -1 for a name the core has not told: the line then takes the secondary color.
    static func color(for place: Int32) -> Color {
        place >= 0 ? colors[Int(place) % colors.count] : .secondary
    }

    private static func rgb(_ hex: UInt32) -> UIColor {
        UIColor(
            red: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1
        )
    }
}
