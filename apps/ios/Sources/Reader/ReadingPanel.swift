import SwiftUI

/// Aa: reading mode's size (from the system's text size, then smaller or larger), Serif or Sans,
/// and the theme (Auto, Light, Sepia, Dark). Each change shows at once in the flow behind it,
/// which keeps its place.
struct ReadingPanel: View {
    @Binding var style: ReadingStyle

    var body: some View {
        VStack(spacing: 16) {
            HStack(spacing: 12) {
                Image(systemName: "textformat.size.smaller").accessibilityHidden(true)
                Slider(value: Binding(get: { Double(style.step) }, set: { style.step = Int($0.rounded()) }),
                       in: Double(ReadingStyle.steps.lowerBound)...Double(ReadingStyle.steps.upperBound), step: 1)
                    .accessibilityLabel(Strings.textSize)
                    .accessibilityValue(style.step == 0 ? Strings.sizeFromSystem : (style.step > 0 ? "+" : "") + "\(style.step)")
                Image(systemName: "textformat.size.larger").accessibilityHidden(true)
            }
            .foregroundStyle(.secondary)
            Picker(selection: $style.sans) {
                Text(Strings.serif).font(.custom("Charter-Roman", size: 17, relativeTo: .body)).tag(false)
                Text(Strings.sans).tag(true)
            } label: { EmptyView() }
                .pickerStyle(.segmented)
            HStack(spacing: 8) {
                ForEach(ReadingStyle.Theme.allCases, id: \.self) { t in themeButton(t) }
            }
            .accessibilityElement(children: .contain)
            Text(Strings.sizeFromSystem)
                .font(.footnote)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(20)
        .frame(minWidth: 300, idealWidth: 340)
    }

    private func name(_ t: ReadingStyle.Theme) -> String {
        switch t {
        case .auto: Strings.themeAuto
        case .light: Strings.appearanceLight
        case .sepia: Strings.sepia
        case .dark: Strings.appearanceDark
        }
    }

    /// A theme: its paper with its ink (Auto half each), ringed in the selection's blue when chosen.
    private func themeButton(_ t: ReadingStyle.Theme) -> some View {
        let on = style.theme == t
        let light = ReadingStyle.Colors.light, dark = ReadingStyle.Colors.dark, sepia = ReadingStyle.Colors.sepia
        let ink = t == .dark ? dark.ink : t == .sepia ? sepia.ink : light.ink
        return Button { style.theme = t } label: {
            Text(name(t))
                .font(.subheadline)
                .lineLimit(1)
                .minimumScaleFactor(0.7)
                // Auto's word on its two halves: a grey both can carry.
                .foregroundStyle(t == .auto ? Color(white: 0.5) : Color(ink))
                .frame(maxWidth: .infinity, minHeight: 44)
                .background {
                    switch t {
                    case .auto: LinearGradient(stops: [.init(color: Color(light.background), location: 0.5), .init(color: Color(dark.background), location: 0.5)], startPoint: .leading, endPoint: .trailing)
                    case .light: Color(light.background)
                    case .sepia: Color(sepia.background)
                    case .dark: Color(dark.background)
                    }
                }
                .clipShape(.rect(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(on ? Color(Palette.accent) : Color(.separator), lineWidth: on ? 2 : 1))
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(name(t))
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}
