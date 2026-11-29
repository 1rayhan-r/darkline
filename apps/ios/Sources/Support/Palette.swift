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
    /// The selection's handles: its colour, solid.
    static let handle = UIColor(red: 0.0, green: 0.565, blue: 1.0, alpha: 1)
}
