package app.airmouse

import android.annotation.SuppressLint
import androidx.annotation.DrawableRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.Shapes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * Material 3 Expressive with the brand palette (Palette.kt) and expressive motion. App chrome
 * follows the system light or dark setting; [pureBlack] is the OLED theme every full-screen input
 * mode uses whatever the setting, so the pad is black in a dim room and saves battery.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun AirMouseTheme(dark: Boolean = isSystemInDarkTheme(), pureBlack: Boolean = false, content: @Composable () -> Unit) {
    val colors =
        when {
            pureBlack -> BrandDark.toOled()
            dark -> BrandDark
            else -> BrandLight
        }
    CompositionLocalProvider(LocalExtendedColors provides if (dark || pureBlack) ExtendedDark else ExtendedLight) {
        MaterialExpressiveTheme(
            colorScheme = colors,
            motionScheme = MotionScheme.expressive(),
            shapes = AppShapes,
            content = content
        )
    }
}

/** Link quality as the guidelines draw it: filled bars in the status color, the rest outline-variant. */
@Composable
fun SignalBars(quality: Quality, modifier: Modifier = Modifier) {
    val ext = LocalExtendedColors.current
    val c = MaterialTheme.colorScheme
    val (filled, tone) =
        when (quality) {
            Quality.Good -> 3 to ext.good
            Quality.Fair -> 2 to ext.fair
            Quality.Poor, Quality.NoReply -> 1 to c.error
            Quality.Measuring -> 0 to c.outlineVariant
        }
    Row(
        modifier.height(12.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
        verticalAlignment = Alignment.Bottom
    ) {
        for (i in 1..3) {
            Box(
                Modifier
                    .width(3.dp)
                    .height((4 * i).dp)
                    .clip(RoundedCornerShape(1.dp))
                    .background(if (i <= filled) tone else c.outlineVariant)
            )
        }
    }
}

private val AppShapes =
    Shapes(
        extraSmall = RoundedCornerShape(8.dp),
        small = RoundedCornerShape(12.dp),
        medium = RoundedCornerShape(16.dp),
        large = RoundedCornerShape(24.dp),
        extraLarge = RoundedCornerShape(32.dp)
    )

/**
 * Reports press and release of whatever sits below, without consuming anything, so the button
 * underneath still clicks. Moving past touch slop (the page scrolling) counts as a release.
 */
fun Modifier.watchPress(onPressed: (Boolean) -> Unit): Modifier = pointerInput(Unit) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        onPressed(true)
        try {
            do {
                val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id }
                val moved =
                    change != null && (change.position - down.position).getDistance() > viewConfiguration.touchSlop
            } while (change != null && change.pressed && !moved)
        } finally {
            onPressed(false)
        }
    }
}

/**
 * The Expressive press: the element squashes fast while held, then springs back past its size and
 * settles, so even a quick tap visibly bounces. Scale only, so it never shifts layout.
 */
@Composable
fun Modifier.pressBounce(pressedScale: Float = 0.9f): Modifier {
    var pressed by remember { mutableStateOf(false) }
    val scale by animateFloatAsState(if (pressed) pressedScale else 1f, if (pressed) SquashSpec else ReboundSpec)
    return watchPress { pressed = it }.graphicsLayer {
        scaleX = scale
        scaleY = scale
    }
}

/**
 * A button in a row, Expressive button-group style: the pressed one widens and its neighbours give
 * way, then everything springs back. Use instead of `Modifier.weight` on each button of the row.
 * On RowScope rather than Modifier because `weight` only exists in a row, as in Compose itself.
 */
@SuppressLint("ModifierFactoryExtensionFunction")
@Composable
fun RowScope.pushWeight(weight: Float = 1f): Modifier {
    var pressed by remember { mutableStateOf(false) }
    val grown by animateFloatAsState(
        if (pressed) weight * PUSH_GROWTH else weight,
        if (pressed) SquashSpec else ReboundSpec
    )
    return Modifier.weight(grown).watchPress { pressed = it }
}

private val SquashSpec = spring<Float>(dampingRatio = 1f, stiffness = 1_400f)
private val ReboundSpec = spring<Float>(dampingRatio = 0.42f, stiffness = 600f)
private const val PUSH_GROWTH = 1.3f

/** One set of sizes for every screen, so tiles, keys and cards line up across modes. */
object Dimens {
    val gap = 12.dp
    val cardPadding = 16.dp
    val smallRadius = 16.dp
    val tileRadius = 20.dp
    val largeRadius = 28.dp
    val keyHeight = 52.dp
    val tileHeight = 72.dp
    val bigButton = 112.dp
    val dpadKey = 72.dp
}

/** A Material Symbols Rounded icon from res/drawable/sym_*.xml. */
@Composable
fun Sym(
    @DrawableRes id: Int,
    contentDescription: String?,
    modifier: Modifier = Modifier,
    size: Dp = 24.dp,
    tint: Color = LocalContentColor.current
) {
    Icon(painterResource(id), contentDescription, modifier.size(size), tint)
}
