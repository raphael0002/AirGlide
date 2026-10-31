package app.airmouse

import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.InputDevice
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.ShortNavigationBar
import androidx.compose.material3.ShortNavigationBarItem
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** What the connected screen can send. Backed by [AirSession] in the app and by a recorder in tests. */
interface InputActions {
    fun touch(action: TouchAction)

    fun key(usage: Int, pressed: Boolean)

    fun text(text: String)

    fun consumer(usage: Int)

    /** Presentation: shows or hides the companion's spotlight. */
    fun spotlight(on: Boolean) = Unit

    /** Presentation: absolute laser pointing on or off. */
    fun laser(on: Boolean) = Unit

    /** Laser pointing: the current direction becomes the screen centre. */
    fun recenter() = Unit

    /** Laser pointing follows the phone only while the user holds the pointing pad. */
    fun pointing(holding: Boolean) = Unit

    /** Locks the computer or puts it to sleep (Pro). */
    fun power(action: app.airmouse.core.PowerAction) = Unit
}

/** Does nothing; the default for previews and screens that are not connected. */
object NoInputActions : InputActions {
    override fun touch(action: TouchAction) = Unit

    override fun key(usage: Int, pressed: Boolean) = Unit

    override fun text(text: String) = Unit

    override fun consumer(usage: Int) = Unit
}

/** The five modes, in bottom-bar order (Air, Touchpad, Keys first). */
enum class Mode(@StringRes val label: Int, @DrawableRes val icon: Int, @DrawableRes val selectedIcon: Int) {
    Air(R.string.mode_air, R.drawable.sym_mouse, R.drawable.sym_mouse_filled),
    Touchpad(R.string.mode_touchpad, R.drawable.sym_touch_app, R.drawable.sym_touch_app_filled),
    Keys(R.string.mode_keys, R.drawable.sym_keyboard, R.drawable.sym_keyboard_filled),
    Media(R.string.mode_media, R.drawable.sym_play_circle, R.drawable.sym_play_circle_filled),
    Present(R.string.mode_present, R.drawable.sym_co_present, R.drawable.sym_co_present_filled)
}

/**
 * Floating, compact mode bar (Material 3 Expressive floating toolbar style): a pill above the
 * content; the selected mode shows its label in a tinted indicator, the others are icons only.
 */
@Composable
fun ModeBar(selected: Mode, onSelect: (Mode) -> Unit, modifier: Modifier = Modifier) {
    Surface(
        shape = CircleShape,
        // Depth from tone, not shadow: the bar's container steps up from the black pad.
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = modifier
    ) {
        Row(
            Modifier.padding(6.dp).selectableGroup(),
            horizontalArrangement = Arrangement.spacedBy(2.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Mode.entries.forEach { mode -> ModeItem(mode, mode == selected) { onSelect(mode) } }
        }
    }
}

@Composable
private fun ModeItem(mode: Mode, active: Boolean, onClick: () -> Unit) {
    val c = MaterialTheme.colorScheme
    val background by animateColorAsState(
        if (active) c.primary else Color.Transparent,
        MaterialTheme.motionScheme.fastEffectsSpec()
    )
    val content = if (active) c.onPrimary else c.onSurfaceVariant
    val label = stringResource(mode.label)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier =
            Modifier
                .pressBounce(0.86f)
                .height(52.dp)
                .clip(CircleShape)
                .background(background)
                .selectable(
                    selected = active,
                    interactionSource = null,
                    indication = ripple(),
                    role = Role.Tab,
                    onClick = onClick
                )
                .semantics { contentDescription = label }
                .testTag("tab_${mode.ordinal}")
                .padding(horizontal = if (active) 16.dp else 14.dp)
                .animateContentSize(MaterialTheme.motionScheme.fastSpatialSpec())
    ) {
        Sym(if (active) mode.selectedIcon else mode.icon, null, tint = content)
        if (active) {
            Spacer(Modifier.width(8.dp))
            Text(label, style = MaterialTheme.typography.labelLarge, color = content, maxLines = 1)
        }
    }
}

/**
 * Touch events go to the app as they arrive instead of batched once per frame (Android 11+),
 * while the touchpad is on screen: up to a frame less latency for every move.
 */
@Composable
private fun UnbufferedTouch() {
    val view = LocalView.current
    DisposableEffect(view) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            view.requestUnbufferedDispatch(InputDevice.SOURCE_CLASS_POINTER)
        }
        onDispose {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) view.requestUnbufferedDispatch(0)
        }
    }
}

/** The selected mode's content. Only the bar switches modes: a swipe in Air would move the pointer. */
@Composable
fun ConnectedModes(
    mode: Mode,
    actions: InputActions,
    air: @Composable (Modifier) -> Unit,
    modifier: Modifier = Modifier,
    keys: @Composable (Modifier) -> Unit = {},
    present: @Composable (Modifier) -> Unit = {}
) {
    val content = modifier.fillMaxSize().padding(top = 8.dp)
    when (mode) {
        Mode.Air -> air(content)
        Mode.Touchpad -> Touchpad(actions, content)
        Mode.Keys -> keys(content)
        Mode.Media -> Media(actions, content)
        Mode.Present -> present(content)
    }
}

/** Multi-touch surface driven by [TouchpadGestures]; inertia runs at display rate after lift. */
@Composable
private fun Touchpad(actions: InputActions, modifier: Modifier) {
    UnbufferedTouch()
    val gestures = remember { TouchpadGestures() }
    val view = LocalView.current
    val description = stringResource(R.string.touchpad_description)
    var gliding by remember { mutableIntStateOf(0) }
    LaunchedEffect(gliding) {
        var last = System.nanoTime()
        while (true) {
            delay(FRAME_MS)
            val now = System.nanoTime()
            val step = gestures.fling((now - last) / 1_000_000) ?: break
            last = now
            actions.touch(step)
        }
    }
    val apply = { list: List<TouchAction> ->
        list.forEach {
            if (it is TouchAction.Click) view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
            actions.touch(it)
        }
    }
    Box(
        contentAlignment = Alignment.Center,
        modifier =
            modifier
                .clip(RoundedCornerShape(32.dp))
                .background(MaterialTheme.colorScheme.surfaceContainerLow)
                .testTag("touchpad")
                .semantics { contentDescription = description }
                .pointerInput(Unit) {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent()
                            for (c in event.changes) {
                                val id = c.id.value.toInt()
                                val t = c.uptimeMillis
                                when {
                                    c.pressed && !c.previousPressed -> apply(
                                        gestures.down(id, c.position.x, c.position.y, t)
                                    )

                                    c.pressed -> {
                                        // Points the screen sampled between frames, then the newest.
                                        for (h in c.historical) {
                                            apply(gestures.move(id, h.position.x, h.position.y, h.uptimeMillis))
                                        }
                                        apply(gestures.move(id, c.position.x, c.position.y, t))
                                    }

                                    c.previousPressed -> {
                                        apply(gestures.up(id, t))
                                        if (event.type == PointerEventType.Release) gliding++
                                    }
                                }
                                c.consume()
                            }
                        }
                    }
                }
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Sym(R.drawable.sym_touch_app, null, size = 40.dp, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                stringResource(R.string.touchpad_hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    }
}

private fun tap(actions: InputActions, usage: Int) {
    actions.key(usage, true)
    actions.key(usage, false)
}

/**
 * Media controls (volume, play/pause, seek, mute), and only those. Three bands fill the
 * page, playback biggest, so each key is a large target you can hit without looking; seek uses the
 * arrow keys players understand.
 */
@Composable
private fun Media(actions: InputActions, modifier: Modifier) {
    val view = LocalView.current
    val press = { usage: Int ->
        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        actions.consumer(usage)
    }
    val seek = { usage: Int ->
        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        tap(actions, usage)
    }
    Column(modifier.padding(bottom = 4.dp), verticalArrangement = Arrangement.spacedBy(Dimens.gap)) {
        MediaRow(Modifier.weight(1.4f)) {
            MediaKey(R.drawable.sym_skip_previous, R.string.media_previous, pushWeight()) { press(Consumer.PREVIOUS) }
            MediaKey(R.drawable.sym_play_pause, R.string.media_play_pause, pushWeight(1.5f), primary = true) {
                press(Consumer.PLAY_PAUSE)
            }
            MediaKey(R.drawable.sym_skip_next, R.string.media_next, pushWeight()) { press(Consumer.NEXT) }
        }
        MediaRow(Modifier.weight(1f)) {
            MediaKey(R.drawable.sym_fast_rewind, R.string.media_seek_back, pushWeight()) { seek(Usage.LEFT) }
            MediaKey(R.drawable.sym_fast_forward, R.string.media_seek_forward, pushWeight()) { seek(Usage.RIGHT) }
        }
        MediaRow(Modifier.weight(1f)) {
            MediaKey(R.drawable.sym_volume_down, R.string.media_volume_down, pushWeight()) {
                press(Consumer.VOLUME_DOWN)
            }
            MediaKey(R.drawable.sym_volume_off, R.string.media_mute, pushWeight()) { press(Consumer.MUTE) }
            MediaKey(R.drawable.sym_volume_up, R.string.media_volume_up, pushWeight()) { press(Consumer.VOLUME_UP) }
        }
    }
}

@Composable
private fun MediaRow(modifier: Modifier, content: @Composable RowScope.() -> Unit) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        modifier = modifier.fillMaxWidth().heightIn(min = 72.dp),
        content = content
    )
}

/** A media key: icon over its name; the primary one (play/pause) is filled and bigger. */
@Composable
private fun MediaKey(
    @DrawableRes icon: Int,
    @StringRes label: Int,
    modifier: Modifier,
    primary: Boolean = false,
    onClick: () -> Unit
) {
    val shapes = ButtonDefaults.shapes(RoundedCornerShape(Dimens.largeRadius), ButtonDefaults.largePressedShape)
    val content: @Composable RowScope.() -> Unit = {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Sym(icon, null, size = if (primary) 48.dp else 32.dp)
            Text(
                stringResource(label),
                style = if (primary) MaterialTheme.typography.titleMedium else MaterialTheme.typography.labelLarge,
                textAlign = TextAlign.Center,
                maxLines = 2
            )
        }
    }
    val m = modifier.fillMaxHeight()
    val padding = PaddingValues(8.dp)
    if (primary) {
        Button(onClick = onClick, shapes = shapes, modifier = m, contentPadding = padding, content = content)
    } else {
        FilledTonalButton(
            onClick = onClick,
            shapes = shapes,
            modifier = m,
            colors =
                ButtonDefaults.filledTonalButtonColors(
                    containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                    contentColor = MaterialTheme.colorScheme.onSurface
                ),
            contentPadding = padding,
            content = content
        )
    }
}

/** Settings as a bottom sheet: pointer feel, layout, calibration, privacy and diagnostics. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsSheet(
    feel: Feel,
    quality: LinkQuality?,
    onFeel: (Feel) -> Unit,
    onCalibrate: () -> Float?,
    onCalibrating: (Boolean) -> Unit,
    pro: ProUi,
    debugTools: @Composable () -> Unit,
    onDismiss: () -> Unit
) {
    var calibrating by remember { mutableStateOf(false) }
    var result by remember { mutableStateOf<String?>(null) }
    val done = stringResource(R.string.calibration_done)
    val failed = stringResource(R.string.calibration_failed)
    if (calibrating) {
        // The gyro runs only while something needs it: ask for it during the measurement.
        DisposableEffect(Unit) {
            onCalibrating(true)
            onDispose { onCalibrating(false) }
        }
        LaunchedEffect(Unit) {
            delay(CALIBRATION_MS)
            result = onCalibrate()?.let { String.format(java.util.Locale.ROOT, done, it) } ?: failed
            calibrating = false
        }
    }
    val transparent = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Text(
                stringResource(R.string.settings),
                style = MaterialTheme.typography.headlineSmall,
                modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp)
            )
            Section(stringResource(R.string.section_pointer))
            Column(Modifier.padding(horizontal = 24.dp)) {
                Text(stringResource(R.string.feel_label), style = MaterialTheme.typography.bodyLarge)
                Slider(
                    value = feel.snappiness,
                    onValueChange = { onFeel(feel.copy(snappiness = it)) },
                    modifier = Modifier.fillMaxWidth().testTag("feel")
                )
                Row {
                    Text(
                        stringResource(R.string.feel_steady),
                        style = MaterialTheme.typography.labelMedium,
                        modifier = Modifier.weight(1f)
                    )
                    Text(stringResource(R.string.feel_snappy), style = MaterialTheme.typography.labelMedium)
                }
            }
            SwitchItem(
                R.drawable.sym_back_hand,
                stringResource(R.string.left_handed),
                null,
                feel.leftHanded,
                "left_handed"
            ) { onFeel(feel.copy(leftHanded = it)) }
            ListItem(
                leadingContent = { Sym(R.drawable.sym_my_location, null) },
                headlineContent = { Text(stringResource(R.string.calibrate)) },
                supportingContent = {
                    Text(
                        result ?: stringResource(if (calibrating) R.string.calibrating else R.string.calibrate_hint)
                    )
                },
                trailingContent = {
                    OutlinedButton(onClick = {
                        calibrating = true
                        result = null
                    }, shapes = ButtonDefaults.shapes(), enabled = !calibrating, modifier = Modifier.pressBounce()) {
                        Text(stringResource(R.string.calibrate_action))
                    }
                },
                colors = transparent
            )
            if (BuildConfig.PAYMENTS_ENABLED) Section(stringResource(R.string.section_pro))
            if (BuildConfig.PAYMENTS_ENABLED) {
                ListItem(
                    leadingContent = { Sym(R.drawable.sym_workspace_premium, null) },
                    headlineContent = { Text(stringResource(R.string.pro_title)) },
                    supportingContent = { Text(proStatus(pro.access)) },
                    trailingContent = {
                        OutlinedButton(
                            onClick = pro.onRestore,
                            shapes = ButtonDefaults.shapes(),
                            modifier = Modifier.pressBounce()
                        ) {
                            Sym(R.drawable.sym_history, null, size = 18.dp)
                            Spacer(Modifier.width(8.dp))
                            Text(stringResource(R.string.pro_restore_short))
                        }
                    },
                    colors = transparent
                )
            }
            Section(stringResource(R.string.section_shortcuts))
            HomeShortcuts(transparent)
            if (CrashReports.available) {
                Section(stringResource(R.string.section_privacy))
                SwitchItem(
                    R.drawable.sym_bug_report,
                    stringResource(R.string.crash_reports),
                    stringResource(R.string.crash_reports_detail),
                    feel.crashReports,
                    "crash_reports"
                ) { onFeel(feel.copy(crashReports = it)) }
            }
            if (quality != null && quality.quality != Quality.Measuring) {
                Section(stringResource(R.string.section_connection))
                ListItem(
                    leadingContent = { Sym(R.drawable.sym_monitoring, null) },
                    headlineContent = { Text(stringResource(R.string.round_trip)) },
                    supportingContent = { Text(quality.label) },
                    colors = transparent
                )
            }
            debugTools()
        }
    }
}

@Composable
private fun proStatus(access: ProAccess): String = when (access) {
    ProAccess.Owned -> stringResource(R.string.pro_owned)
    is ProAccess.Trial -> pluralStringResource(R.plurals.pro_trial_status, access.daysLeft, access.daysLeft)
    ProAccess.TrialAvailable -> stringResource(R.string.pro_not_owned)
    ProAccess.Expired -> stringResource(R.string.pro_trial_over)
}

@Composable
private fun Section(title: String) {
    Text(
        title,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 16.dp, bottom = 4.dp)
    )
}

/** A list row whose whole surface toggles its switch (not just the switch itself). */
@Composable
fun SwitchItem(
    @DrawableRes icon: Int,
    title: String,
    detail: String?,
    checked: Boolean,
    tag: String,
    onChange: (Boolean) -> Unit
) {
    ListItem(
        leadingContent = { Sym(icon, null) },
        headlineContent = { Text(title) },
        supportingContent = detail?.let { { Text(it) } },
        trailingContent = { Switch(checked = checked, onCheckedChange = null) },
        colors = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
        modifier =
            Modifier
                .pressBounce(0.97f)
                .testTag(tag)
                .toggleable(value = checked, role = Role.Switch, onValueChange = onChange)
    )
}

private const val FRAME_MS = 16L
private const val CALIBRATION_MS = 2_500L
