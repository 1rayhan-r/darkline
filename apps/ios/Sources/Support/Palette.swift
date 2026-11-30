import SwiftUI
import UIKit

/// The few colours the app draws itself; the rest is the system's. Highlights sit on paper, which
/// is white in both appearances, so they use the desktop theme's light scales (docs/design.md):
/// search hits amber 9 at 40%, the current hit ember 9 at 45%, the selection the accent at 28%.
/// The theme's own colours are the asset catalog's, made by scripts/mobile-theme.sh from Rune's.
enum Palette {
    /// Rune's accent, blue: the text selection and focus only, never a control.
    static let accent = UIColor(named: "RuneAccent")!
    /// The primary action's fill without a theme colour (Rune's contrast) and what's on it: views
    /// take `.primaryFill` and `.onPrimary`, which are the theme colour's when one is chosen.
    static let contrast = UIColor(named: "Contrast")!
    static let onContrast = UIColor(named: "OnContrast")!
    static let paper = UIColor.white
    /// Behind the pages: a ground for white paper in light, dim in dark.
    static let canvas = UIColor { $0.userInterfaceStyle == .dark ? UIColor(white: 0.07, alpha: 1) : UIColor(white: 0.93, alpha: 1) }
    static let hit = UIColor(red: 1.0, green: 0.773, blue: 0.239, alpha: 0.40)
    static let currentHit = UIColor(red: 0.969, green: 0.420, blue: 0.082, alpha: 0.45)
    static let selection = accent.withAlphaComponent(0.28)
    /// Markup colours, the desktop's six (apps/desktop/src/edit/markup.rs, the theme's light scales:
    /// annotations sit on paper in both appearances): highlights and notes take a colour's step 9,
    /// highlights at 40% as search hits are; ink, shapes, lines and text its step 11, opaque.
    enum Markup: String, CaseIterable, Identifiable, Sendable {
        case yellow, green, blue, purple, red, black
        var id: String { rawValue }

        /// Step 9 (solaris, apple, blue, lilac, ember, ink).
        private var light: UInt32 {
            switch self {
            case .yellow: 0xFFDC17
            case .green: 0x12C905
            case .blue: 0x0091FF
            case .purple: 0xA753AE
            case .red: 0xFC533A
            case .black: 0x8B8E8E
            }
        }

        /// Step 11.
        private var deep: UInt32 {
            switch self {
            case .yellow: 0x917500
            case .green: 0x008600
            case .blue: 0x0069DB
            case .purple: 0x95429C
            case .red: 0xDA3319
            case .black: 0x636565
            }
        }

        private static func rgb(_ v: UInt32) -> (Float, Float, Float) {
            (Float(v >> 16 & 0xFF) / 255, Float(v >> 8 & 0xFF) / 255, Float(v & 0xFF) / 255)
        }

        /// The colour as ink, shapes and text take it (and its swatch).
        var color: UIColor {
            let (r, g, b) = Self.rgb(deep)
            return UIColor(red: CGFloat(r), green: CGFloat(g), blue: CGFloat(b), alpha: 1)
        }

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

        /// A mark's look in this colour, as the desktop draws it.
        func style(_ kind: DocumentEdit.Kind, width: Float = 2) -> DocumentEdit.Style {
            let soft = kind == .highlight || kind == .note
            let (r, g, b) = Self.rgb(soft ? light : deep)
            return DocumentEdit.Style(red: r, green: g, blue: b, opacity: kind == .highlight ? 0.4 : 1, width: width)
        }
    }

    /// A form's fields to fill: a faint tint of the accent's blue; the one typed in, outlined.
    static let field = accent.withAlphaComponent(0.08)
    static let fieldFocus = accent
    /// Paper with that tint over it: what covers a field's value while it's typed over.
    static let fieldPaper: UIColor = {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        accent.getRed(&r, green: &g, blue: &b, alpha: &a)
        return UIColor(red: 0.92 + 0.08 * r, green: 0.92 + 0.08 * g, blue: 0.92 + 0.08 * b, alpha: 1)
    }()

    /// The selection's handles: its colour, solid.
    static let handle = accent
}

/// The theme colour (Settings ▸ Theme colour, `theme-color`; none: Auto, as without one): its
/// primary fills the main actions (`.primaryFill`, `.onPrimary` on it) and the switches
/// (`ControlTint`). The accent's blue stays the selection's and focus's. Each window's root
/// reads the setting into the environment, so a change shows at once, in its sheets too.
extension ThemeColor {
    static let key = "theme-color"

    private static func rgb(_ v: UInt32) -> UIColor {
        UIColor(red: CGFloat(v >> 16 & 0xFF) / 255, green: CGFloat(v >> 8 & 0xFF) / 255, blue: CGFloat(v & 0xFF) / 255, alpha: 1)
    }

    /// Its primary, light or dark as the view is.
    var fill: UIColor { UIColor { $0.userInterfaceStyle == .dark ? Self.rgb(dark) : Self.rgb(light) } }
    var onFill: UIColor { Self.rgb(ink) }
}

extension EnvironmentValues {
    @Entry var themeColor: ThemeColor?
}

/// The main action's fill: the theme colour, else Rune's contrast.
struct PrimaryFill: ShapeStyle {
    func resolve(in e: EnvironmentValues) -> Color { Color(e.themeColor?.fill ?? Palette.contrast) }
}

/// What's on the main action's fill.
struct OnPrimary: ShapeStyle {
    func resolve(in e: EnvironmentValues) -> Color { Color(e.themeColor?.onFill ?? Palette.onContrast) }
}

/// Switches and checked controls: the theme colour, else the app's tint (Rune's text).
struct ControlTint: ShapeStyle {
    func resolve(in e: EnvironmentValues) -> Color { e.themeColor.map { Color($0.fill) } ?? .accentColor }
}

extension ShapeStyle where Self == PrimaryFill {
    static var primaryFill: PrimaryFill { PrimaryFill() }
}

extension ShapeStyle where Self == OnPrimary {
    static var onPrimary: OnPrimary { OnPrimary() }
}
