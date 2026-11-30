// Made by scripts/mobile-theme.sh from msg-bot's palette: edit the script, not this.

/// The theme colours: each one's id (the setting's value), its name, its primary in light and dark
/// (sRGB), and what's on it.
enum ThemeColor: String, CaseIterable, Identifiable, Sendable {
    case harbor, lagoon, sage, lavender, rose, clay, slate, heather

    var id: String { rawValue }

    var name: String {
        switch self {
        case .harbor: Strings.themeColourHarbor
        case .lagoon: Strings.themeColourLagoon
        case .sage: Strings.themeColourSage
        case .lavender: Strings.themeColourLavender
        case .rose: Strings.themeColourRose
        case .clay: Strings.themeColourClay
        case .slate: Strings.themeColourSlate
        case .heather: Strings.themeColourHeather
        }
    }

    var light: UInt32 {
        switch self {
        case .harbor: 0x4075AA
        case .lagoon: 0x208085
        case .sage: 0x4C7F5E
        case .lavender: 0x7167A8
        case .rose: 0x995C74
        case .clay: 0x9B6049
        case .slate: 0x627389
        case .heather: 0x82668A
        }
    }

    var dark: UInt32 {
        switch self {
        case .harbor: 0x2C6194
        case .lagoon: 0x006C70
        case .sage: 0x386A4B
        case .lavender: 0x5D5292
        case .rose: 0x834860
        case .clay: 0x864C36
        case .slate: 0x4F5F74
        case .heather: 0x6D5276
        }
    }

    var ink: UInt32 { 0xFFFFFF }
}
