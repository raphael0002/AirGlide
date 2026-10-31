package app.airmouse

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.PagerState
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlin.math.absoluteValue
import kotlin.math.cos
import kotlin.math.sin
import kotlinx.coroutines.launch

private data class Page(@StringRes val title: Int, @StringRes val body: Int, val icons: List<Int>)

private val Pages =
    listOf(
        Page(R.string.onboard_1_title, R.string.onboard_1_body, emptyList()),
        Page(
            R.string.onboard_2_title,
            R.string.onboard_2_body,
            listOf(
                R.drawable.sym_touch_app,
                R.drawable.sym_keyboard,
                R.drawable.sym_play_circle,
                R.drawable.sym_co_present
            )
        ),
        Page(R.string.onboard_3_title, R.string.onboard_3_body, listOf(R.drawable.sym_lock))
    )

/** First-run introduction: three short pages with motion, then straight to pairing. */
@Composable
fun Onboarding(onDone: () -> Unit) {
    val pager = rememberPagerState { Pages.size }
    val scope = rememberCoroutineScope()
    val last = pager.currentPage == Pages.lastIndex
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Column(Modifier.safeDrawingPadding().padding(24.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TextButton(
                    onClick = onDone,
                    shapes = ButtonDefaults.shapes(),
                    modifier = Modifier.testTag("onboarding_skip")
                ) {
                    Text(stringResource(R.string.onboard_skip))
                }
            }
            HorizontalPager(state = pager, modifier = Modifier.weight(1f)) { index ->
                PageContent(Pages[index], pager, index)
            }
            Dots(pager)
            Spacer(Modifier.height(24.dp))
            if (last) {
                Button(
                    onClick = onDone,
                    shapes = ButtonDefaults.shapes(),
                    modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp).testTag("onboarding_done")
                ) {
                    Text(stringResource(R.string.onboard_start), style = MaterialTheme.typography.titleMedium)
                }
            } else {
                Button(
                    onClick = {
                        scope.launch { pager.animateScrollToPage(pager.currentPage + 1) }
                    },
                    shapes = ButtonDefaults.shapes(),
                    modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp).testTag("onboarding_next")
                ) {
                    Text(stringResource(R.string.onboard_next), style = MaterialTheme.typography.titleMedium)
                    Spacer(Modifier.width(8.dp))
                    Sym(R.drawable.sym_arrow_forward, null, size = 20.dp)
                }
            }
        }
    }
}

/** A page's art and text, sliding and fading with the pager's position. */
@Composable
private fun PageContent(page: Page, pager: PagerState, index: Int) {
    Column(
        Modifier.fillMaxSize().graphicsLayer {
            // Read in the layer, not in composition: the offset changes every frame of a swipe.
            val offset = ((pager.currentPage - index) + pager.currentPageOffsetFraction).absoluteValue.coerceIn(0f, 1f)
            alpha = 1f - offset
            translationX = offset * size.width * 0.15f
        },
        verticalArrangement = Arrangement.spacedBy(24.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Box(Modifier.size(220.dp), contentAlignment = Alignment.Center) {
            if (page.icons.isEmpty()) FloatingMark() else IconBurst(page.icons)
        }
        Text(stringResource(page.title), style = MaterialTheme.typography.headlineMedium, textAlign = TextAlign.Center)
        Text(
            stringResource(page.body),
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center
        )
    }
}

/** The brand pointer drifting the way the cursor follows the phone, with a soft ring behind it. */
@Composable
private fun FloatingMark() {
    val motion = rememberInfiniteTransition(label = "mark")
    val t by motion.animateFloat(0f, 1f, infiniteRepeatable(tween(2400, easing = LinearEasing)), label = "t")
    val ring by motion.animateFloat(0.6f, 1.15f, infiniteRepeatable(tween(1800), RepeatMode.Reverse), label = "ring")
    val angle = t * 2 * Math.PI
    Box(contentAlignment = Alignment.Center) {
        Box(
            Modifier
                .size(200.dp)
                .graphicsLayer {
                    scaleX = ring
                    scaleY = ring
                    alpha = (1.2f - ring).coerceIn(0f, 1f)
                }.clip(CircleShape)
                .background(MaterialTheme.colorScheme.primaryContainer)
        )
        Box(Modifier.size(140.dp).clip(CircleShape).background(MaterialTheme.colorScheme.secondaryContainer))
        Image(
            painterResource(R.drawable.brand_symbol),
            contentDescription = null,
            colorFilter = ColorFilter.tint(MaterialTheme.colorScheme.primary),
            modifier =
                Modifier.size(84.dp).graphicsLayer {
                    translationX = (cos(angle) * 18).toFloat()
                    translationY = (sin(angle * 2) * 10).toFloat()
                }
        )
    }
}

/** Icons on tonal circles, pulsing one after another. */
@Composable
private fun IconBurst(icons: List<Int>) {
    val motion = rememberInfiniteTransition(label = "burst")
    val t by motion.animateFloat(
        0f,
        icons.size.toFloat(),
        infiniteRepeatable(tween(icons.size * 700, easing = LinearEasing)),
        label = "t"
    )
    val columns = if (icons.size > 2) 2 else icons.size
    Column(verticalArrangement = Arrangement.spacedBy(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        icons.chunked(columns).forEachIndexed { row, chunk ->
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                chunk.forEachIndexed { col, icon ->
                    val active = t.toInt() == row * columns + col
                    val size by animateDpAsState(
                        if (active) 92.dp else 80.dp,
                        MaterialTheme.motionScheme.fastSpatialSpec()
                    )
                    val c = MaterialTheme.colorScheme
                    Box(
                        Modifier.size(
                            size
                        ).clip(CircleShape).background(if (active) c.primaryContainer else c.surfaceContainerHigh),
                        contentAlignment = Alignment.Center
                    ) {
                        Sym(icon, null, size = 40.dp, tint = if (active) c.onPrimaryContainer else c.onSurfaceVariant)
                    }
                }
            }
        }
    }
}

/** Page dots; the current one stretches into a pill. */
@Composable
private fun Dots(pager: PagerState) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
        repeat(Pages.size) { i ->
            val current = pager.currentPage == i
            val width by animateDpAsState(if (current) 28.dp else 8.dp, MaterialTheme.motionScheme.fastSpatialSpec())
            Box(
                Modifier
                    .height(8.dp)
                    .width(width)
                    .clip(CircleShape)
                    .background(
                        if (current) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant
                    )
            )
        }
    }
}
