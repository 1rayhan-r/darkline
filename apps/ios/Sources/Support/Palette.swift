import UIKit

/// The few colours the app draws itself; the rest is the system's. Highlights sit on paper, which
/// is white in both appearances, so they use the desktop theme's light scales (docs/design.md):
/// search hits amber 9 at 40%, the current hit ember 9 at 45%, the selection the accent at 28%.
enum Palette {
    static let paper = UIColor.white
    /// Behind the pages: a ground for white paper in light, dim in dark.
    static let canvas = UIColor { $0.userInterfaceStyle == .dark ? UIColor(white: 0.07, alpha: 1) : UIColor(white: 0.93, alpha: 1) }
    static let hit = UIColor(red: 1.0, green: 0.773, blue: 0.239, alpha: 0.40)
    static let currentHit = UIColor(red: 0.969, green: 0.420, blue: 0.082, alpha: 0.45)
    static let selection = UIColor(red: 0.0, green: 0.565, blue: 1.0, alpha: 0.28)
    /// Markup colours, the desktop's six.
    enum Markup: String, CaseIterable, Identifiable, Sendable {
        case yellow, green, blue, purple, red, black
        var id: String { rawValue }

        var rgb: (Float, Float, Float) {
            switch self {
            case .yellow: (1.0, 0.84, 0.0)
            case .green: (0.2, 0.78, 0.35)
            case .blue: (0.0, 0.565, 1.0)
            case .purple: (0.69, 0.32, 0.87)
            case .red: (1.0, 0.23, 0.19)
            case .black: (0, 0, 0)
            }
        }

        var color: UIColor { UIColor(red: CGFloat(rgb.0), green: CGFloat(rgb.1), blue: CGFloat(rgb.2), alpha: 1) }

        var name: String {
            switch self {
            case .yellow: Strings.colourYellow
            case .green: Strings.colourGreen
            case .blue: Strings.colourBlue
            case .purple: Strings.colourPurple
            case .red: Strings.colourRed
            case .black: Strings.colourBlack
            }
        }

        /// A mark's look in this colour: highlights see-through, the rest solid.
        func style(_ kind: DocumentEdit.Kind, width: Float = 2) -> DocumentEdit.Style {
            DocumentEdit.Style(red: rgb.0, green: rgb.1, blue: rgb.2, opacity: kind == .highlight ? 0.45 : 1, width: width)
        }
    }

    /// The selection's handles: its colour, solid.
    static let handle = UIColor(red: 0.0, green: 0.565, blue: 1.0, alpha: 1)
}
