// The AirGlide color system, copied from the design tokens; edit the tokens,
// not these values.
import SwiftUI

extension Color {
    init(hex: UInt32) {
        self.init(.sRGB,
                  red: Double((hex >> 16) & 0xFF) / 255,
                  green: Double((hex >> 8) & 0xFF) / 255,
                  blue: Double(hex & 0xFF) / 255,
                  opacity: 1)
    }
}

struct AirPalette: Sendable {
    let primary: Color
    let onPrimary: Color
    let primaryContainer: Color
    let onPrimaryContainer: Color
    let secondary: Color
    let onSecondary: Color
    let secondaryContainer: Color
    let onSecondaryContainer: Color
    let tertiary: Color
    let onTertiary: Color
    let tertiaryContainer: Color
    let onTertiaryContainer: Color
    let error: Color
    let onError: Color
    let errorContainer: Color
    let onErrorContainer: Color
    let surface: Color
    let surfaceDim: Color
    let surfaceBright: Color
    let surfaceContainerLowest: Color
    let surfaceContainerLow: Color
    let surfaceContainer: Color
    let surfaceContainerHigh: Color
    let surfaceContainerHighest: Color
    let onSurface: Color
    let onSurfaceVariant: Color
    let outline: Color
    let outlineVariant: Color
    let inverseSurface: Color
    let inverseOnSurface: Color
    let inversePrimary: Color
    let scrim: Color
    let shadow: Color
    let good: Color
    let onGood: Color
    let goodContainer: Color
    let onGoodContainer: Color
    let fair: Color
    let onFair: Color
    let fairContainer: Color
    let onFairContainer: Color
    let laser: Color
    let onLaser: Color
    let laserContainer: Color
    let onLaserContainer: Color
    let primaryFixed: Color
    let primaryFixedDim: Color
    let onPrimaryFixed: Color
    let onPrimaryFixedVariant: Color
    let secondaryFixed: Color
    let secondaryFixedDim: Color
    let onSecondaryFixed: Color
    let onSecondaryFixedVariant: Color
    let tertiaryFixed: Color
    let tertiaryFixedDim: Color
    let onTertiaryFixed: Color
    let onTertiaryFixedVariant: Color
}

extension AirPalette {
    static let light = AirPalette(
        primary: Color(hex: 0x414ED2),
        onPrimary: Color(hex: 0xFFFFFF),
        primaryContainer: Color(hex: 0xD9E2FF),
        onPrimaryContainer: Color(hex: 0x2E32B5),
        secondary: Color(hex: 0x585E70),
        onSecondary: Color(hex: 0xFFFFFF),
        secondaryContainer: Color(hex: 0xDCE2F7),
        onSecondaryContainer: Color(hex: 0x414658),
        tertiary: Color(hex: 0x006971),
        onTertiary: Color(hex: 0xFFFFFF),
        tertiaryContainer: Color(hex: 0x84F3FF),
        onTertiaryContainer: Color(hex: 0x004F55),
        error: Color(hex: 0xBD110F),
        onError: Color(hex: 0xFFFFFF),
        errorContainer: Color(hex: 0xFFDAD4),
        onErrorContainer: Color(hex: 0x930003),
        surface: Color(hex: 0xF7F9FF),
        surfaceDim: Color(hex: 0xD8DAE0),
        surfaceBright: Color(hex: 0xF7F9FF),
        surfaceContainerLowest: Color(hex: 0xFFFFFF),
        surfaceContainerLow: Color(hex: 0xF2F3F9),
        surfaceContainer: Color(hex: 0xECEEF3),
        surfaceContainerHigh: Color(hex: 0xE6E8EE),
        surfaceContainerHighest: Color(hex: 0xE0E2E8),
        onSurface: Color(hex: 0x1A1B1F),
        onSurfaceVariant: Color(hex: 0x434652),
        outline: Color(hex: 0x737783),
        outlineVariant: Color(hex: 0xC2C6D4),
        inverseSurface: Color(hex: 0x2F3035),
        inverseOnSurface: Color(hex: 0xEFF1F6),
        inversePrimary: Color(hex: 0xB4C5FF),
        scrim: Color(hex: 0x000000),
        shadow: Color(hex: 0x000000),
        good: Color(hex: 0x006D3E),
        onGood: Color(hex: 0xFFFFFF),
        goodContainer: Color(hex: 0x81FAB2),
        onGoodContainer: Color(hex: 0x00522D),
        fair: Color(hex: 0x7F5700),
        onFair: Color(hex: 0xFFFFFF),
        fairContainer: Color(hex: 0xFFDEAC),
        onFairContainer: Color(hex: 0x604100),
        laser: Color(hex: 0xBD0041),
        onLaser: Color(hex: 0xFFFFFF),
        laserContainer: Color(hex: 0xFFDADC),
        onLaserContainer: Color(hex: 0x910030),
        primaryFixed: Color(hex: 0xD9E2FF),
        primaryFixedDim: Color(hex: 0xB4C5FF),
        onPrimaryFixed: Color(hex: 0x110068),
        onPrimaryFixedVariant: Color(hex: 0x2E32B5),
        secondaryFixed: Color(hex: 0xDCE2F7),
        secondaryFixedDim: Color(hex: 0xC0C6DB),
        onSecondaryFixed: Color(hex: 0x171B2A),
        onSecondaryFixedVariant: Color(hex: 0x414658),
        tertiaryFixed: Color(hex: 0x84F3FF),
        tertiaryFixedDim: Color(hex: 0x32DAE9),
        onTertiaryFixed: Color(hex: 0x001F23),
        onTertiaryFixedVariant: Color(hex: 0x004F55)
    )
    static let dark = AirPalette(
        primary: Color(hex: 0xB4C5FF),
        onPrimary: Color(hex: 0x20109A),
        primaryContainer: Color(hex: 0x2E32B5),
        onPrimaryContainer: Color(hex: 0xD9E2FF),
        secondary: Color(hex: 0xC0C6DB),
        onSecondary: Color(hex: 0x2B3040),
        secondaryContainer: Color(hex: 0x414658),
        onSecondaryContainer: Color(hex: 0xDCE2F7),
        tertiary: Color(hex: 0x32DAE9),
        onTertiary: Color(hex: 0x00363B),
        tertiaryContainer: Color(hex: 0x004F55),
        onTertiaryContainer: Color(hex: 0x84F3FF),
        error: Color(hex: 0xFFB4A9),
        onError: Color(hex: 0x690001),
        errorContainer: Color(hex: 0x930003),
        onErrorContainer: Color(hex: 0xFFDAD4),
        surface: Color(hex: 0x121317),
        surfaceDim: Color(hex: 0x121317),
        surfaceBright: Color(hex: 0x38393D),
        surfaceContainerLowest: Color(hex: 0x0D0E12),
        surfaceContainerLow: Color(hex: 0x1A1B1F),
        surfaceContainer: Color(hex: 0x1E1F24),
        surfaceContainerHigh: Color(hex: 0x292A2E),
        surfaceContainerHighest: Color(hex: 0x333539),
        onSurface: Color(hex: 0xE0E2E8),
        onSurfaceVariant: Color(hex: 0xC2C6D4),
        outline: Color(hex: 0x8C909E),
        outlineVariant: Color(hex: 0x434652),
        inverseSurface: Color(hex: 0xE0E2E8),
        inverseOnSurface: Color(hex: 0x2F3035),
        inversePrimary: Color(hex: 0x414ED2),
        scrim: Color(hex: 0x000000),
        shadow: Color(hex: 0x000000),
        good: Color(hex: 0x62DD97),
        onGood: Color(hex: 0x00391D),
        goodContainer: Color(hex: 0x00522D),
        onGoodContainer: Color(hex: 0x81FAB2),
        fair: Color(hex: 0xFEBA45),
        onFair: Color(hex: 0x432C00),
        fairContainer: Color(hex: 0x604100),
        onFairContainer: Color(hex: 0xFFDEAC),
        laser: Color(hex: 0xFFB2B9),
        onLaser: Color(hex: 0x670020),
        laserContainer: Color(hex: 0x910030),
        onLaserContainer: Color(hex: 0xFFDADC),
        primaryFixed: Color(hex: 0xD9E2FF),
        primaryFixedDim: Color(hex: 0xB4C5FF),
        onPrimaryFixed: Color(hex: 0x110068),
        onPrimaryFixedVariant: Color(hex: 0x2E32B5),
        secondaryFixed: Color(hex: 0xDCE2F7),
        secondaryFixedDim: Color(hex: 0xC0C6DB),
        onSecondaryFixed: Color(hex: 0x171B2A),
        onSecondaryFixedVariant: Color(hex: 0x414658),
        tertiaryFixed: Color(hex: 0x84F3FF),
        tertiaryFixedDim: Color(hex: 0x32DAE9),
        onTertiaryFixed: Color(hex: 0x001F23),
        onTertiaryFixedVariant: Color(hex: 0x004F55)
    )
    static let oled = AirPalette(
        primary: Color(hex: 0xB4C5FF),
        onPrimary: Color(hex: 0x20109A),
        primaryContainer: Color(hex: 0x2E32B5),
        onPrimaryContainer: Color(hex: 0xD9E2FF),
        secondary: Color(hex: 0xC0C6DB),
        onSecondary: Color(hex: 0x2B3040),
        secondaryContainer: Color(hex: 0x414658),
        onSecondaryContainer: Color(hex: 0xDCE2F7),
        tertiary: Color(hex: 0x32DAE9),
        onTertiary: Color(hex: 0x00363B),
        tertiaryContainer: Color(hex: 0x004F55),
        onTertiaryContainer: Color(hex: 0x84F3FF),
        error: Color(hex: 0xFFB4A9),
        onError: Color(hex: 0x690001),
        errorContainer: Color(hex: 0x930003),
        onErrorContainer: Color(hex: 0xFFDAD4),
        surface: Color(hex: 0x000000),
        surfaceDim: Color(hex: 0x000000),
        surfaceBright: Color(hex: 0x2F3035),
        surfaceContainerLowest: Color(hex: 0x000000),
        surfaceContainerLow: Color(hex: 0x0D0E12),
        surfaceContainer: Color(hex: 0x1A1B1F),
        surfaceContainerHigh: Color(hex: 0x24262A),
        surfaceContainerHighest: Color(hex: 0x2F3035),
        onSurface: Color(hex: 0xE0E2E8),
        onSurfaceVariant: Color(hex: 0xC2C6D4),
        outline: Color(hex: 0x8C909E),
        outlineVariant: Color(hex: 0x383B46),
        inverseSurface: Color(hex: 0xE0E2E8),
        inverseOnSurface: Color(hex: 0x2F3035),
        inversePrimary: Color(hex: 0x414ED2),
        scrim: Color(hex: 0x000000),
        shadow: Color(hex: 0x000000),
        good: Color(hex: 0x62DD97),
        onGood: Color(hex: 0x00391D),
        goodContainer: Color(hex: 0x00522D),
        onGoodContainer: Color(hex: 0x81FAB2),
        fair: Color(hex: 0xFEBA45),
        onFair: Color(hex: 0x432C00),
        fairContainer: Color(hex: 0x604100),
        onFairContainer: Color(hex: 0xFFDEAC),
        laser: Color(hex: 0xFFB2B9),
        onLaser: Color(hex: 0x670020),
        laserContainer: Color(hex: 0x910030),
        onLaserContainer: Color(hex: 0xFFDADC),
        primaryFixed: Color(hex: 0xD9E2FF),
        primaryFixedDim: Color(hex: 0xB4C5FF),
        onPrimaryFixed: Color(hex: 0x110068),
        onPrimaryFixedVariant: Color(hex: 0x2E32B5),
        secondaryFixed: Color(hex: 0xDCE2F7),
        secondaryFixedDim: Color(hex: 0xC0C6DB),
        onSecondaryFixed: Color(hex: 0x171B2A),
        onSecondaryFixedVariant: Color(hex: 0x414658),
        tertiaryFixed: Color(hex: 0x84F3FF),
        tertiaryFixedDim: Color(hex: 0x32DAE9),
        onTertiaryFixed: Color(hex: 0x001F23),
        onTertiaryFixedVariant: Color(hex: 0x004F55)
    )
}

private struct AirPaletteKey: EnvironmentKey { static let defaultValue = AirPalette.dark }
extension EnvironmentValues {
    var air: AirPalette {
        get { self[AirPaletteKey.self] }
        set { self[AirPaletteKey.self] = newValue }
    }
}

private struct AirTheme: ViewModifier {
    @Environment(\.colorScheme) private var scheme
    var pureBlack: Bool
    func body(content: Content) -> some View {
        let palette: AirPalette = pureBlack ? .oled : (scheme == .dark ? .dark : .light)
        content
            .environment(\.air, palette)
            // OLED is a dark theme whatever the system setting, so system text stays light on black.
            .environment(\.colorScheme, pureBlack ? .dark : scheme)
            .foregroundStyle(palette.onSurface)
            .tint(palette.primary)
            .background(palette.surface.ignoresSafeArea())
    }
}

extension View {
    func airTheme(pureBlack: Bool = false) -> some View { modifier(AirTheme(pureBlack: pureBlack)) }
}
