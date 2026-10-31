package app.airmouse

import android.content.Context
import android.os.Build
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.view.HapticFeedbackConstants
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** Pro state and actions for the screens that sell or use Pro. */
data class ProUi(
    val access: ProAccess = ProAccess.TrialAvailable,
    val price: String? = null,
    val pending: Boolean = false,
    val onStartTrial: () -> Unit = {},
    val onBuy: () -> Unit = {},
    val onRestore: () -> Unit = {}
)

/** Presentation mode (Pro): slides, spotlight, laser pointing and a talk timer; or the paywall. */
@Composable
fun Presentation(actions: InputActions, pro: ProUi, overBluetooth: Boolean, modifier: Modifier) {
    if (!pro.access.unlocked) {
        Paywall(pro, modifier)
        return
    }
    val view = LocalView.current
    var spotlight by remember { mutableStateOf(false) }
    var laser by remember { mutableStateOf(false) }
    val slide = { usage: Int ->
        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        actions.key(usage, true)
        actions.key(usage, false)
    }
    Column(modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Dimens.gap)) {
        (pro.access as? ProAccess.Trial)?.let {
            Surface(shape = CircleShape, color = MaterialTheme.colorScheme.primaryContainer) {
                Text(
                    pluralStringResource(R.plurals.pro_trial_days_left, it.daysLeft, it.daysLeft),
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onPrimaryContainer,
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp)
                )
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.fillMaxWidth()) {
            FilledTonalButton(
                onClick = { slide(Usage.LEFT) },
                shapes = ButtonDefaults.shapes(
                    RoundedCornerShape(Dimens.largeRadius),
                    ButtonDefaults.largePressedShape
                ),
                modifier = pushWeight().height(SLIDE_BUTTON).testTag("previous_slide")
            ) {
                SlideLabel(R.drawable.sym_navigate_before, stringResource(R.string.present_previous))
            }
            Button(
                onClick = { slide(Usage.RIGHT) },
                shapes = ButtonDefaults.shapes(
                    RoundedCornerShape(Dimens.largeRadius),
                    ButtonDefaults.largePressedShape
                ),
                modifier = pushWeight().height(SLIDE_BUTTON).testTag("next_slide")
            ) {
                SlideLabel(R.drawable.sym_navigate_next, stringResource(R.string.present_next))
            }
        }
        Text(
            stringResource(R.string.present_volume_hint),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        if (!overBluetooth) {
            Card(
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
                modifier = Modifier.fillMaxWidth()
            ) {
                SwitchItem(
                    R.drawable.sym_highlight,
                    stringResource(R.string.present_spotlight),
                    null,
                    spotlight,
                    "spotlight"
                ) {
                    spotlight = it
                    actions.spotlight(it)
                }
                SwitchItem(
                    R.drawable.sym_ads_click,
                    stringResource(R.string.present_laser),
                    stringResource(R.string.present_laser_detail),
                    laser,
                    "laser"
                ) {
                    laser = it
                    actions.laser(it)
                }
            }
            if (laser) {
                HoldToPoint(actions)
                OutlinedButton(
                    onClick = actions::recenter,
                    shapes = ButtonDefaults.shapes(),
                    modifier = Modifier.pressBounce(0.95f).fillMaxWidth()
                ) {
                    Sym(R.drawable.sym_center_focus_strong, null, size = 18.dp)
                    Spacer(Modifier.width(8.dp))
                    Text(stringResource(R.string.present_recenter))
                }
            }
        }
        TalkTimerCard()
    }
}

@Composable
private fun SlideLabel(icon: Int, text: String) {
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Sym(icon, null, size = 36.dp)
        Text(text, style = MaterialTheme.typography.titleMedium)
    }
}

/** Laser pointing moves the cursor only while this pad is held, like a laser pointer's button. */
@Composable
private fun HoldToPoint(actions: InputActions) {
    var holding by remember { mutableStateOf(false) }
    val description = stringResource(R.string.present_hold_to_point)
    val c = MaterialTheme.colorScheme
    val laser = LocalExtendedColors.current
    val corner by animateDpAsState(if (holding) 56.dp else 32.dp, MaterialTheme.motionScheme.fastSpatialSpec())
    val scale by animateFloatAsState(if (holding) 0.97f else 1f, MaterialTheme.motionScheme.fastSpatialSpec())
    // The laser hue appears only here and in the companion's laser dot.
    val color by animateColorAsState(
        if (holding) laser.laser else c.surfaceContainerLow,
        MaterialTheme.motionScheme.fastEffectsSpec()
    )
    val content = if (holding) laser.onLaser else c.onSurfaceVariant
    Box(
        contentAlignment = Alignment.Center,
        modifier =
            Modifier
                .fillMaxWidth()
                .height(Dimens.bigButton + 32.dp)
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                }.clip(RoundedCornerShape(corner))
                .background(color)
                .semantics { contentDescription = description }
                .testTag("hold_to_point")
                .pointerInput(Unit) {
                    awaitPointerEventScope {
                        while (true) {
                            val pressed = awaitPointerEvent().changes.any { it.pressed }
                            if (pressed != holding) {
                                holding = pressed
                                actions.pointing(pressed)
                            }
                        }
                    }
                }
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Sym(R.drawable.sym_ads_click, null, size = 36.dp, tint = content)
            Text(
                stringResource(if (holding) R.string.present_pointing else R.string.present_hold_to_point),
                color = content,
                style = MaterialTheme.typography.titleMedium
            )
        }
    }
}

/** Talk timer with silent vibration alerts two minutes before the end and at the end. */
@Composable
private fun TalkTimerCard() {
    val context = LocalContext.current
    var minutes by remember { mutableStateOf(DEFAULT_TALK_MINUTES) }
    var timer by remember { mutableStateOf(TalkTimer(minutes * MINUTE_MS)) }
    var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    var running by remember { mutableStateOf(false) }
    LaunchedEffect(running, timer) {
        while (running) {
            now = SystemClock.elapsedRealtime()
            timer.poll(now)?.let { vibrate(context, it) }
            delay(TICK_MS)
        }
    }
    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(Modifier.padding(Dimens.cardPadding), verticalArrangement = Arrangement.spacedBy(Dimens.gap)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Sym(R.drawable.sym_timer, null)
                Spacer(Modifier.width(12.dp))
                Text(stringResource(R.string.present_timer), style = MaterialTheme.typography.titleMedium)
            }
            Text(
                formatClock(timer.remainingMs(now)),
                style = MaterialTheme.typography.displaySmall,
                modifier = Modifier.testTag("timer_clock")
            )
            if (!running) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.fillMaxWidth()) {
                    TALK_MINUTES.forEach { m ->
                        FilterChip(selected = m == minutes, onClick = {
                            minutes = m
                            timer = TalkTimer(m * MINUTE_MS)
                        }, label = { Text("$m") }, modifier = pushWeight())
                    }
                }
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.fillMaxWidth()
            ) {
                Button(onClick = {
                    now = SystemClock.elapsedRealtime()
                    if (running) timer.pause(now) else timer.start(now)
                    running = !running
                }, shapes = ButtonDefaults.shapes(), modifier = pushWeight().height(56.dp).testTag("timer_start")) {
                    Sym(if (running) R.drawable.sym_pause else R.drawable.sym_play_arrow, null, size = 18.dp)
                    Spacer(Modifier.width(8.dp))
                    Text(stringResource(if (running) R.string.present_timer_pause else R.string.present_timer_start))
                }
                IconButton(onClick = {
                    running = false
                    timer = TalkTimer(minutes * MINUTE_MS)
                }, shapes = IconButtonDefaults.shapes(), modifier = Modifier.pressBounce(0.8f)) {
                    Sym(R.drawable.sym_restart_alt, stringResource(R.string.present_timer_reset))
                }
            }
        }
    }
}

private fun vibrate(context: Context, alert: TalkTimer.Alert) {
    val vibrator =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            context.getSystemService(VibratorManager::class.java)?.defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            context.getSystemService(Vibrator::class.java)
        } ?: return
    val pattern =
        when (alert) {
            TalkTimer.Alert.TWO_MINUTES_LEFT -> longArrayOf(0, 150, 120, 150)
            TalkTimer.Alert.TIME_UP -> longArrayOf(0, 600, 200, 600)
        }
    vibrator.vibrate(VibrationEffect.createWaveform(pattern, -1))
}

/** Pro offer: what it adds, the price, the 7-day trial, and Restore Purchases. */
@Composable
fun Paywall(pro: ProUi, modifier: Modifier) {
    Column(
        modifier.verticalScroll(rememberScrollState()).testTag("paywall"),
        verticalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer)) {
            Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Sym(
                    R.drawable.sym_workspace_premium,
                    null,
                    size = 40.dp,
                    tint = MaterialTheme.colorScheme.onPrimaryContainer
                )
                Text(
                    stringResource(R.string.pro_title),
                    style = MaterialTheme.typography.headlineSmall,
                    color = MaterialTheme.colorScheme.onPrimaryContainer
                )
                Text(
                    stringResource(R.string.pro_one_time),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onPrimaryContainer
                )
            }
        }
        Feature(R.drawable.sym_navigate_next, stringResource(R.string.pro_feature_slides))
        Feature(R.drawable.sym_highlight, stringResource(R.string.pro_feature_spotlight))
        Feature(R.drawable.sym_ads_click, stringResource(R.string.pro_feature_laser))
        Feature(R.drawable.sym_timer, stringResource(R.string.pro_feature_timer))
        Feature(R.drawable.sym_keyboard, stringResource(R.string.pro_feature_keys))
        Feature(R.drawable.sym_computer, stringResource(R.string.pro_feature_computers))
        if (pro.access == ProAccess.TrialAvailable) {
            Button(
                onClick = pro.onStartTrial,
                shapes = ButtonDefaults.shapes(),
                modifier = Modifier.pressBounce(0.95f).fillMaxWidth().height(56.dp).testTag("start_trial")
            ) {
                Text(stringResource(R.string.pro_start_trial))
            }
        } else if (pro.access == ProAccess.Expired) {
            Text(stringResource(R.string.pro_trial_over), style = MaterialTheme.typography.bodySmall)
        }
        FilledTonalButton(
            onClick = pro.onBuy,
            shapes = ButtonDefaults.shapes(),
            enabled = pro.price != null,
            modifier = Modifier.pressBounce(0.95f).fillMaxWidth().height(56.dp).testTag("buy_pro")
        ) {
            Text(
                pro.price?.let { stringResource(R.string.pro_buy_price, it) }
                    ?: stringResource(R.string.pro_store_unavailable)
            )
        }
        if (pro.pending) Text(stringResource(R.string.pro_pending), style = MaterialTheme.typography.bodySmall)
        TextButton(
            onClick = pro.onRestore,
            shapes = ButtonDefaults.shapes(),
            modifier = Modifier.align(Alignment.CenterHorizontally).testTag("restore")
        ) {
            Sym(R.drawable.sym_history, null, size = 18.dp)
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.pro_restore))
        }
    }
}

@Composable
private fun Feature(icon: Int, text: String) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Sym(icon, null, tint = MaterialTheme.colorScheme.primary)
        Spacer(Modifier.width(16.dp))
        Text(text, style = MaterialTheme.typography.bodyLarge)
    }
}

private const val MINUTE_MS = 60_000L

/** Slides are what a presenter presses most: the biggest keys on the page. */
private val SLIDE_BUTTON = 160.dp
private const val TICK_MS = 250L
private const val DEFAULT_TALK_MINUTES = 20L
private val TALK_MINUTES = listOf(5L, 10L, 20L, 30L, 45L)
