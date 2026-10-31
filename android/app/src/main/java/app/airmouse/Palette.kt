package app.airmouse

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

// The AirGlide color system: cobalt primary, slate secondary, aqua tertiary for
// motion only, cool neutrals. Copied from the design tokens; edit the tokens, not these values.

internal val BrandLight =
    lightColorScheme(
        primary = Color(0xFF414ED2),
        onPrimary = Color(0xFFFFFFFF),
        primaryContainer = Color(0xFFD9E2FF),
        onPrimaryContainer = Color(0xFF2E32B5),
        inversePrimary = Color(0xFFB4C5FF),
        secondary = Color(0xFF585E70),
        onSecondary = Color(0xFFFFFFFF),
        secondaryContainer = Color(0xFFDCE2F7),
        onSecondaryContainer = Color(0xFF414658),
        tertiary = Color(0xFF006971),
        onTertiary = Color(0xFFFFFFFF),
        tertiaryContainer = Color(0xFF84F3FF),
        onTertiaryContainer = Color(0xFF004F55),
        background = Color(0xFFF7F9FF),
        onBackground = Color(0xFF1A1B1F),
        surface = Color(0xFFF7F9FF),
        onSurface = Color(0xFF1A1B1F),
        surfaceVariant = Color(0xFFE0E2E8),
        onSurfaceVariant = Color(0xFF434652),
        surfaceTint = Color(0xFF414ED2),
        inverseSurface = Color(0xFF2F3035),
        inverseOnSurface = Color(0xFFEFF1F6),
        error = Color(0xFFBD110F),
        onError = Color(0xFFFFFFFF),
        errorContainer = Color(0xFFFFDAD4),
        onErrorContainer = Color(0xFF930003),
        outline = Color(0xFF737783),
        outlineVariant = Color(0xFFC2C6D4),
        scrim = Color(0xFF000000),
        surfaceBright = Color(0xFFF7F9FF),
        surfaceContainer = Color(0xFFECEEF3),
        surfaceContainerHigh = Color(0xFFE6E8EE),
        surfaceContainerHighest = Color(0xFFE0E2E8),
        surfaceContainerLow = Color(0xFFF2F3F9),
        surfaceContainerLowest = Color(0xFFFFFFFF),
        surfaceDim = Color(0xFFD8DAE0),
        primaryFixed = Color(0xFFD9E2FF),
        primaryFixedDim = Color(0xFFB4C5FF),
        onPrimaryFixed = Color(0xFF110068),
        onPrimaryFixedVariant = Color(0xFF2E32B5),
        secondaryFixed = Color(0xFFDCE2F7),
        secondaryFixedDim = Color(0xFFC0C6DB),
        onSecondaryFixed = Color(0xFF171B2A),
        onSecondaryFixedVariant = Color(0xFF414658),
        tertiaryFixed = Color(0xFF84F3FF),
        tertiaryFixedDim = Color(0xFF32DAE9),
        onTertiaryFixed = Color(0xFF001F23),
        onTertiaryFixedVariant = Color(0xFF004F55)
    )

internal val BrandDark =
    darkColorScheme(
        primary = Color(0xFFB4C5FF),
        onPrimary = Color(0xFF20109A),
        primaryContainer = Color(0xFF2E32B5),
        onPrimaryContainer = Color(0xFFD9E2FF),
        inversePrimary = Color(0xFF414ED2),
        secondary = Color(0xFFC0C6DB),
        onSecondary = Color(0xFF2B3040),
        secondaryContainer = Color(0xFF414658),
        onSecondaryContainer = Color(0xFFDCE2F7),
        tertiary = Color(0xFF32DAE9),
        onTertiary = Color(0xFF00363B),
        tertiaryContainer = Color(0xFF004F55),
        onTertiaryContainer = Color(0xFF84F3FF),
        background = Color(0xFF121317),
        onBackground = Color(0xFFE0E2E8),
        surface = Color(0xFF121317),
        onSurface = Color(0xFFE0E2E8),
        surfaceVariant = Color(0xFF333539),
        onSurfaceVariant = Color(0xFFC2C6D4),
        surfaceTint = Color(0xFFB4C5FF),
        inverseSurface = Color(0xFFE0E2E8),
        inverseOnSurface = Color(0xFF2F3035),
        error = Color(0xFFFFB4A9),
        onError = Color(0xFF690001),
        errorContainer = Color(0xFF930003),
        onErrorContainer = Color(0xFFFFDAD4),
        outline = Color(0xFF8C909E),
        outlineVariant = Color(0xFF434652),
        scrim = Color(0xFF000000),
        surfaceBright = Color(0xFF38393D),
        surfaceContainer = Color(0xFF1E1F24),
        surfaceContainerHigh = Color(0xFF292A2E),
        surfaceContainerHighest = Color(0xFF333539),
        surfaceContainerLow = Color(0xFF1A1B1F),
        surfaceContainerLowest = Color(0xFF0D0E12),
        surfaceDim = Color(0xFF121317),
        primaryFixed = Color(0xFFD9E2FF),
        primaryFixedDim = Color(0xFFB4C5FF),
        onPrimaryFixed = Color(0xFF110068),
        onPrimaryFixedVariant = Color(0xFF2E32B5),
        secondaryFixed = Color(0xFFDCE2F7),
        secondaryFixedDim = Color(0xFFC0C6DB),
        onSecondaryFixed = Color(0xFF171B2A),
        onSecondaryFixedVariant = Color(0xFF414658),
        tertiaryFixed = Color(0xFF84F3FF),
        tertiaryFixedDim = Color(0xFF32DAE9),
        onTertiaryFixed = Color(0xFF001F23),
        onTertiaryFixedVariant = Color(0xFF004F55)
    )

/** Pure black surfaces for the full-screen input modes; containers step up from black. */
internal fun ColorScheme.toOled() = copy(
    background = Color(0xFF000000),
    surface = Color(0xFF000000),
    surfaceDim = Color(0xFF000000),
    surfaceBright = Color(0xFF2F3035),
    surfaceContainerLowest = Color(0xFF000000),
    surfaceContainerLow = Color(0xFF0D0E12),
    surfaceContainer = Color(0xFF1A1B1F),
    surfaceContainerHigh = Color(0xFF24262A),
    surfaceContainerHighest = Color(0xFF2F3035),
    surfaceVariant = Color(0xFF2F3035),
    outlineVariant = Color(0xFF383B46)
)

/** Roles outside Material's scheme: link quality (good, fair; poor is `error`) and the laser. */
@Immutable
data class ExtendedColors(
    val good: Color,
    val onGood: Color,
    val goodContainer: Color,
    val onGoodContainer: Color,
    val fair: Color,
    val onFair: Color,
    val fairContainer: Color,
    val onFairContainer: Color,
    val laser: Color,
    val onLaser: Color,
    val laserContainer: Color,
    val onLaserContainer: Color
)

internal val ExtendedLight =
    ExtendedColors(
        good = Color(0xFF006D3E),
        onGood = Color(0xFFFFFFFF),
        goodContainer = Color(0xFF81FAB2),
        onGoodContainer = Color(0xFF00522D),
        fair = Color(0xFF7F5700),
        onFair = Color(0xFFFFFFFF),
        fairContainer = Color(0xFFFFDEAC),
        onFairContainer = Color(0xFF604100),
        laser = Color(0xFFBD0041),
        onLaser = Color(0xFFFFFFFF),
        laserContainer = Color(0xFFFFDADC),
        onLaserContainer = Color(0xFF910030)
    )

internal val ExtendedDark =
    ExtendedColors(
        good = Color(0xFF62DD97),
        onGood = Color(0xFF00391D),
        goodContainer = Color(0xFF00522D),
        onGoodContainer = Color(0xFF81FAB2),
        fair = Color(0xFFFEBA45),
        onFair = Color(0xFF432C00),
        fairContainer = Color(0xFF604100),
        onFairContainer = Color(0xFFFFDEAC),
        laser = Color(0xFFFFB2B9),
        onLaser = Color(0xFF670020),
        laserContainer = Color(0xFF910030),
        onLaserContainer = Color(0xFFFFDADC)
    )

val LocalExtendedColors = staticCompositionLocalOf { ExtendedDark }
