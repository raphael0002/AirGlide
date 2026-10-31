package app.airmouse

import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.airmouse.core.MouseButton
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Everything the screen renders. */
data class ScreenState(
    val link: LinkState,
    val hasGyroscope: Boolean,
    val details: ConnectionDetails,
    val quality: LinkQuality? = null,
    val paired: List<PairedComputer> = emptyList(),
    val manualEntry: Boolean = false,
    val slowWifi: Boolean = false,
    val feel: Feel = Feel(),
    val bluetooth: BtState = BtState.Off,
    val unlock: RemoteUnlockUi = RemoteUnlockUi()
)

/**
 * The single main screen: pairing and connection states, or once connected, the five modes
 * behind a bottom navigation bar. Numbers (round trip, jitter) stay out of the way: the app bar
 * only says something when the connection is slow; details live in Settings.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AirMouseScreen(
    state: ScreenState,
    onDetailsChange: (ConnectionDetails) -> Unit,
    onConnect: (ConnectionDetails) -> Unit,
    onDisconnect: () -> Unit,
    onClutch: (Boolean) -> Unit,
    onPress: (MouseButton, Long) -> Unit,
    onRelease: (MouseButton) -> Unit,
    onScan: () -> Unit = {},
    onShowManual: () -> Unit = {},
    onHideManual: () -> Unit = {},
    onReconnect: () -> Unit = {},
    onChoose: (PairedComputer) -> Unit = {},
    onWake: (PairedComputer) -> Unit = {},
    onUnlock: () -> Unit = {},
    onEnroll: (Boolean) -> Unit = {},
    actions: InputActions = NoInputActions,
    onAirMode: (Boolean) -> Unit = {},
    onFeel: (Feel) -> Unit = {},
    onCalibrate: () -> Float? = { null },
    onCalibrating: (Boolean) -> Unit = {},
    onBluetooth: () -> Unit = {},
    pro: ProUi = ProUi(),
    onPresenting: (Boolean) -> Unit = {},
    computerRequest: Int = 0,
    debugTools: @Composable () -> Unit = {}
) {
    var showSettings by rememberSaveable { mutableStateOf(false) }
    var showComputer by rememberSaveable { mutableStateOf(false) }
    // A widget or tile asked for something in the Computer sheet (Remote Unlock): open it.
    LaunchedEffect(computerRequest) { if (computerRequest > 0) showComputer = true }
    var mode by rememberSaveable { mutableStateOf(Mode.Air) }
    val connected = state.link == LinkState.Connected && state.hasGyroscope
    val overBluetooth = state.bluetooth is BtState.Connected
    LaunchedEffect(mode, connected) {
        onAirMode(mode == Mode.Air)
        onPresenting(connected && mode == Mode.Present)
    }
    // Short messages for what just happened; errors stay on the screen they belong to.
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val say = { text: String ->
        scope.launch {
            snackbar.currentSnackbarData?.dismiss()
            snackbar.showSnackbar(text)
        }
        Unit
    }
    val waking = stringResource(R.string.snack_waking)
    LinkMessages(state, overBluetooth, say)
    // The input modes, and the settings sheet over them, are pure black (OLED); chrome is not.
    AirMouseTheme(pureBlack = state.link == LinkState.Connected) {
        Scaffold(
            snackbarHost = {
                // Above the floating mode bar while connected.
                SnackbarHost(snackbar, Modifier.padding(bottom = if (connected) 72.dp else 0.dp))
            },
            topBar = {
                AppBar(
                    state,
                    overBluetooth,
                    onSettings = { showSettings = true },
                    onComputer = { showComputer = true },
                    onDisconnect = onDisconnect,
                    onBack = onHideManual.takeIf { manualShown(state) }
                )
            },
            containerColor = MaterialTheme.colorScheme.background
        ) { padding ->
            Box(
                Modifier
                    .fillMaxSize()
                    .padding(padding)
                    .consumeWindowInsets(padding)
                    .padding(horizontal = 16.dp, vertical = 8.dp)
            ) {
                val enter = MaterialTheme.motionScheme.defaultEffectsSpec<Float>()
                val exit = MaterialTheme.motionScheme.fastEffectsSpec<Float>()
                AnimatedContent(
                    targetState = screenOf(state),
                    transitionSpec = {
                        (fadeIn(enter) + scaleIn(enter, initialScale = 0.96f)).togetherWith(fadeOut(exit))
                    },
                    label = "screen"
                ) { screen ->
                    when (screen) {
                        Screen.NoGyroscope -> Message(R.drawable.sym_error, stringResource(R.string.no_gyroscope))

                        Screen.Connected -> Box(Modifier.fillMaxSize()) {
                            // Screen on only where the phone is held and watched (battery).
                            if (mode == Mode.Air || mode == Mode.Touchpad || mode == Mode.Present) KeepScreenOn()
                            Column {
                                if (state.slowWifi) Notice(stringResource(R.string.hint_slow_wifi))
                                ConnectedModes(
                                    mode = mode,
                                    actions = actions,
                                    air = { m -> Pointing(onClutch, onPress, onRelease, m, state.feel.leftHanded) },
                                    keys = { m ->
                                        KeysPage(
                                            actions,
                                            state.feel.platform,
                                            overBluetooth,
                                            { onFeel(state.feel.copy(platform = it)) },
                                            pro,
                                            m
                                        )
                                    },
                                    present = { m -> Presentation(actions, pro, overBluetooth, m) },
                                    // Room for the floating bar, so the last row is never hidden under it.
                                    modifier = Modifier.weight(1f).padding(bottom = 76.dp)
                                )
                            }
                            ModeBar(mode, { mode = it }, Modifier.align(Alignment.BottomCenter).padding(bottom = 4.dp))
                        }

                        Screen.Approval -> Waiting(
                            stringResource(R.string.waiting_for_approval),
                            stringResource(R.string.approval_detail),
                            onCancel = onDisconnect
                        )

                        Screen.Searching -> Waiting(
                            stringResource(
                                R.string.searching_for,
                                (state.link as? LinkState.Searching)?.name.orEmpty()
                            ),
                            stringResource(R.string.searching_detail),
                            onCancel = onDisconnect,
                            slowHint = stringResource(R.string.searching_slow)
                        )

                        Screen.Bluetooth -> Waiting(
                            stringResource(R.string.bluetooth_waiting),
                            stringResource(R.string.bluetooth_detail),
                            onCancel = onDisconnect
                        )

                        Screen.Manual -> ConnectForm(state.details, state.link, onDetailsChange, onConnect)

                        Screen.Welcome -> Welcome(
                            state.link,
                            state.paired,
                            onScan,
                            onShowManual,
                            onReconnect,
                            onChoose,
                            { computer ->
                                onWake(computer)
                                say(waking.format(computer.name))
                            },
                            onBluetooth.takeIf { state.bluetooth != BtState.Unsupported }
                        )
                    }
                }
            }
        }
        // Back from "Connect by hand" returns to the welcome screen instead of leaving the app;
        // back while searching or waiting cancels, so another way can be tried.
        BackHandler(enabled = manualShown(state), onBack = onHideManual)
        val waiting = screenOf(state) in setOf(Screen.Searching, Screen.Approval, Screen.Bluetooth)
        BackHandler(enabled = waiting, onBack = onDisconnect)
        // The computer offers a Remote Unlock share: ask here, whatever mode is showing.
        if (state.unlock.offer) EnrollDialog(onAccept = { onEnroll(true) }, onDecline = { onEnroll(false) })
        if (showComputer && state.link == LinkState.Connected && !overBluetooth) {
            ComputerSheet(
                state.paired.lastOrNull()?.name ?: stringResource(R.string.power_title),
                state.unlock,
                onUnlock,
                actions,
                pro
            ) { showComputer = false }
        }
        if (showSettings) {
            SettingsSheet(state.feel, state.quality, onFeel, onCalibrate, onCalibrating, pro, debugTools) {
                showSettings =
                    false
            }
        }
    }
}

/** App name or the computer's name, a one-line status, and the two actions. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AppBar(
    state: ScreenState,
    overBluetooth: Boolean,
    onSettings: () -> Unit,
    onComputer: () -> Unit,
    onDisconnect: () -> Unit,
    onBack: (() -> Unit)? = null
) {
    val connected = state.link == LinkState.Connected
    val title =
        when {
            overBluetooth -> stringResource(R.string.title_bluetooth)
            connected -> state.paired.lastOrNull()?.name ?: stringResource(R.string.app_name)
            else -> stringResource(R.string.app_name)
        }
    val status = status(state.link, state.quality)
    val bars = state.quality?.quality?.takeIf { connected && it != Quality.Measuring }
    TopAppBar(
        navigationIcon = {
            if (onBack != null) {
                IconButton(onClick = onBack, shapes = IconButtonDefaults.shapes(), modifier = Modifier.pressBounce()) {
                    Sym(R.drawable.sym_arrow_back, stringResource(R.string.back))
                }
            }
        },
        title = {
            Column {
                Text(title, style = MaterialTheme.typography.titleLarge, maxLines = 1)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    // Color never stands alone: bars or an icon, then the word.
                    when {
                        bars != null -> SignalBars(bars)

                        state.link is LinkState.Failed ->
                            Sym(R.drawable.sym_error, null, size = 14.dp, tint = MaterialTheme.colorScheme.error)
                    }
                    if (bars != null || state.link is LinkState.Failed) Spacer(Modifier.width(6.dp))
                    Text(
                        status,
                        // Tabular figures so the live round trip doesn't jitter.
                        style = MaterialTheme.typography.labelMedium.copy(fontFeatureSettings = "tnum"),
                        color = MaterialTheme.colorScheme.onSurface,
                        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
                    )
                }
            }
        },
        actions = {
            // Lock, Remote Unlock and sleep: whole-computer actions, apart from the modes.
            if (connected && !overBluetooth) {
                IconButton(
                    onClick = onComputer,
                    shapes = IconButtonDefaults.shapes(),
                    modifier = Modifier.pressBounce().testTag("computer")
                ) {
                    Sym(R.drawable.sym_lock, stringResource(R.string.computer_controls))
                }
            }
            if (connected) {
                IconButton(
                    onClick = onDisconnect,
                    shapes = IconButtonDefaults.shapes(),
                    modifier = Modifier.pressBounce()
                ) {
                    Sym(R.drawable.sym_link_off, stringResource(R.string.disconnect))
                }
            }
            IconButton(
                onClick = onSettings,
                shapes = IconButtonDefaults.shapes(),
                modifier = Modifier.pressBounce().testTag("settings")
            ) {
                Sym(R.drawable.sym_settings, stringResource(R.string.settings))
            }
        },
        colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background)
    )
}

/** What the screen shows, in priority order. */
private enum class Screen { NoGyroscope, Connected, Approval, Searching, Bluetooth, Manual, Welcome }

private fun screenOf(state: ScreenState): Screen = when {
    !state.hasGyroscope -> Screen.NoGyroscope
    state.link == LinkState.Connected -> Screen.Connected
    state.link == LinkState.WaitingForApproval -> Screen.Approval
    state.link is LinkState.Searching -> Screen.Searching
    state.bluetooth == BtState.Ready -> Screen.Bluetooth
    state.manualEntry -> Screen.Manual
    else -> Screen.Welcome
}

private fun manualShown(state: ScreenState) = screenOf(state) == Screen.Manual

/** Announces connection changes: connected, lost (reconnecting) and a chosen disconnect. */
@Composable
private fun LinkMessages(state: ScreenState, overBluetooth: Boolean, say: (String) -> Unit) {
    var previous by remember { mutableStateOf(state.link) }
    val name = state.paired.lastOrNull()?.name.orEmpty()
    val connectedText =
        if (overBluetooth) stringResource(R.string.snack_bluetooth) else stringResource(R.string.snack_connected, name)
    val lost = stringResource(R.string.snack_lost)
    val disconnected = stringResource(R.string.snack_disconnected)
    LaunchedEffect(state.link) {
        val was = previous
        previous = state.link
        when {
            state.link == LinkState.Connected && was != LinkState.Connected -> say(connectedText)
            was == LinkState.Connected && state.link is LinkState.Searching -> say(lost)
            was == LinkState.Connected && state.link == LinkState.Disconnected -> say(disconnected)
        }
    }
}

/** One-line status. Once measured, the round trip and its word ("8 ms · Good"). */
@Composable
private fun status(link: LinkState, quality: LinkQuality?): String = when (link) {
    LinkState.Connected -> when (quality?.quality) {
        Quality.Good -> stringResource(R.string.status_quality, quality.label, stringResource(R.string.quality_good))
        Quality.Fair -> stringResource(R.string.status_quality, quality.label, stringResource(R.string.quality_fair))
        Quality.Poor -> stringResource(R.string.status_quality, quality.label, stringResource(R.string.quality_poor))
        Quality.NoReply -> stringResource(R.string.status_no_reply)
        Quality.Measuring, null -> stringResource(R.string.status_connected)
    }

    LinkState.Connecting -> stringResource(R.string.status_connecting)

    LinkState.Disconnected -> stringResource(R.string.status_disconnected)

    LinkState.WaitingForApproval -> stringResource(R.string.status_waiting)

    is LinkState.Searching -> stringResource(R.string.status_searching)

    is LinkState.Failed -> stringResource(R.string.status_failed)
}

/** First run (or after Disconnect): one main action, then every other way to connect as tiles. */
@Composable
private fun Welcome(
    link: LinkState,
    paired: List<PairedComputer>,
    onScan: () -> Unit,
    onShowManual: () -> Unit,
    onReconnect: () -> Unit,
    onChoose: (PairedComputer) -> Unit,
    onWake: (PairedComputer) -> Unit,
    onBluetooth: (() -> Unit)?
) {
    val last = paired.lastOrNull()
    val tiles = buildList {
        if (last != null && last.mac.isNotEmpty()) {
            add(
                ActionTile(
                    R.drawable.sym_power_settings_new,
                    stringResource(R.string.wake_computer, last.name),
                    "wake"
                ) {
                    onWake(last)
                }
            )
        }
        if (last !=
            null
        ) {
            add(ActionTile(R.drawable.sym_qr_code_scanner, stringResource(R.string.scan_new_code), "scan", onScan))
        }
        add(ActionTile(R.drawable.sym_edit, stringResource(R.string.manual_title), "manual", onShowManual))
        if (onBluetooth !=
            null
        ) {
            add(
                ActionTile(
                    R.drawable.sym_bluetooth,
                    stringResource(R.string.bluetooth_short),
                    "use_bluetooth",
                    onBluetooth
                )
            )
        }
    }
    Column(
        verticalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState())
    ) {
        Spacer(Modifier.height(16.dp))
        Box(
            contentAlignment = Alignment.Center,
            modifier =
                Modifier
                    .size(72.dp)
                    .clip(RoundedCornerShape(24.dp))
                    .background(MaterialTheme.colorScheme.primaryContainer)
        ) {
            Image(
                painterResource(R.drawable.brand_symbol),
                contentDescription = null,
                colorFilter = ColorFilter.tint(MaterialTheme.colorScheme.onPrimaryContainer),
                modifier = Modifier.size(40.dp)
            )
        }
        Spacer(Modifier.height(4.dp))
        Text(
            stringResource(if (last == null) R.string.welcome_title else R.string.welcome_back_title),
            style = MaterialTheme.typography.headlineMedium
        )
        Text(
            stringResource(if (last == null) R.string.welcome_subtitle else R.string.welcome_back_subtitle),
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        AnimatedVisibility(link is LinkState.Failed) {
            (link as? LinkState.Failed)?.let { ErrorCard(stringResource(it.reason.message())) }
        }
        Spacer(Modifier.height(4.dp))
        // One filled action: reconnect once paired, otherwise pair.
        Button(
            onClick = if (last != null) onReconnect else onScan,
            shapes = ButtonDefaults.shapes(),
            modifier = Modifier.pressBounce(0.96f).fillMaxWidth().height(64.dp)
        ) {
            Sym(if (last != null) R.drawable.sym_computer else R.drawable.sym_qr_code_scanner, null)
            Spacer(Modifier.width(12.dp))
            Text(
                if (last !=
                    null
                ) {
                    stringResource(R.string.connect_to, last.name)
                } else {
                    stringResource(R.string.scan_pairing_code)
                },
                style = MaterialTheme.typography.titleMedium
            )
        }
        tiles.chunked(2).forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth().height(96.dp)) {
                row.forEach { tile -> Tile(tile, pushWeight()) }
                if (row.size == 1) Spacer(Modifier.weight(1f))
            }
        }
        // Pro keeps several computers: the others, most recent first.
        if (paired.size > 1) {
            SectionTitle(stringResource(R.string.other_computers))
            paired.dropLast(1).asReversed().forEach { computer ->
                OutlinedButton(
                    onClick = { onChoose(computer) },
                    shapes = ButtonDefaults.shapes(),
                    modifier = Modifier.pressBounce(0.96f).fillMaxWidth().heightIn(min = 56.dp)
                ) {
                    Sym(R.drawable.sym_computer, null)
                    Spacer(Modifier.width(12.dp))
                    Text(stringResource(R.string.connect_to, computer.name))
                }
            }
        }
        Spacer(Modifier.height(8.dp))
    }
}

private class ActionTile(@DrawableRes val icon: Int, val label: String, val tag: String, val onClick: () -> Unit)

/** A way to connect: icon over its name, tonal, the same shape as the Media and Present keys. */
@Composable
private fun Tile(tile: ActionTile, modifier: Modifier) {
    FilledTonalButton(
        onClick = tile.onClick,
        shapes = ButtonDefaults.shapes(RoundedCornerShape(Dimens.largeRadius), ButtonDefaults.largePressedShape),
        colors =
            ButtonDefaults.filledTonalButtonColors(
                containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                contentColor = MaterialTheme.colorScheme.onSurface
            ),
        contentPadding = PaddingValues(8.dp),
        modifier = modifier.fillMaxHeight().testTag(tile.tag)
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Sym(tile.icon, null, size = 28.dp, tint = MaterialTheme.colorScheme.primary)
            Text(
                tile.label,
                style = MaterialTheme.typography.labelLarge,
                textAlign = TextAlign.Center,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

@Composable
private fun ErrorCard(text: String) {
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer)) {
        Row(Modifier.padding(16.dp), verticalAlignment = Alignment.Top) {
            Sym(R.drawable.sym_error, null, tint = MaterialTheme.colorScheme.onErrorContainer)
            Spacer(Modifier.width(12.dp))
            Text(
                text,
                color = MaterialTheme.colorScheme.onErrorContainer,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.testTag("error").semantics { liveRegion = LiveRegionMode.Assertive }
            )
        }
    }
}

/** A short warning above the modes (for example, 2.4 GHz Wi-Fi), in the fair signal family. */
@Composable
private fun Notice(text: String) {
    val ext = LocalExtendedColors.current
    Card(
        colors = CardDefaults.cardColors(containerColor = ext.fairContainer),
        modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp)
    ) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Sym(R.drawable.sym_signal_wifi_bad, null, tint = ext.onFairContainer)
            Spacer(Modifier.width(12.dp))
            Text(
                text,
                style = MaterialTheme.typography.bodySmall,
                color = ext.onFairContainer
            )
        }
    }
}

/**
 * Something is in progress: the expressive loading indicator, what is happening, what to check
 * once it takes long, and always a way out.
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Waiting(title: String, detail: String, onCancel: () -> Unit, slowHint: String? = null) {
    var slow by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(SLOW_AFTER_MS)
        slow = true
    }
    Column(
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = Modifier.fillMaxSize().padding(24.dp)
    ) {
        LoadingIndicator(Modifier.size(80.dp))
        Text(
            title,
            style = MaterialTheme.typography.titleLarge,
            textAlign = TextAlign.Center,
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
        )
        Text(
            detail,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center
        )
        AnimatedVisibility(slow && slowHint != null) {
            Text(
                slowHint.orEmpty(),
                style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center,
                modifier =
                    Modifier
                        .clip(RoundedCornerShape(Dimens.smallRadius))
                        .background(MaterialTheme.colorScheme.surfaceContainerHigh)
                        .padding(16.dp)
                        .semantics { liveRegion = LiveRegionMode.Polite }
            )
        }
        Spacer(Modifier.height(8.dp))
        OutlinedButton(
            onClick = onCancel,
            shapes = ButtonDefaults.shapes(),
            modifier = Modifier.pressBounce().heightIn(min = 48.dp).testTag("cancel")
        ) { Text(stringResource(R.string.cancel)) }
    }
}

/** Connect by hand: the address and two codes the computer shows under "Can't scan?". */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun ConnectForm(
    details: ConnectionDetails,
    link: LinkState,
    onDetailsChange: (ConnectionDetails) -> Unit,
    onConnect: (ConnectionDetails) -> Unit
) {
    val busy = link == LinkState.Connecting
    // Scrolls so Connect stays reachable while the keyboard shrinks the window.
    Column(
        verticalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier.fillMaxSize().verticalScroll(rememberScrollState())
    ) {
        Text(stringResource(R.string.manual_title), style = MaterialTheme.typography.headlineSmall)
        Text(
            stringResource(R.string.manual_intro),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        AnimatedVisibility(link is LinkState.Failed) {
            (link as? LinkState.Failed)?.let { ErrorCard(stringResource(it.reason.message())) }
        }
        OutlinedTextField(
            value = details.host,
            onValueChange = { onDetailsChange(details.copy(host = it.trim())) },
            label = { Text(stringResource(R.string.field_host)) },
            supportingText = { Text(stringResource(R.string.manual_host_hint)) },
            isError = details.host.isNotBlank() && details.address() == null,
            singleLine = true,
            enabled = !busy,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false),
            modifier = Modifier.fillMaxWidth().testTag("host")
        )
        CodeField(details.key, KEY_HEX_LENGTH, R.string.field_key, "key", R.string.manual_count, !busy) {
            onDetailsChange(details.copy(key = it))
        }
        CodeField(details.token, TOKEN_HEX_LENGTH, R.string.field_token, "token", R.string.manual_token_hint, !busy) {
            onDetailsChange(details.copy(token = it))
        }
        Button(
            onClick = { onConnect(details) },
            shapes = ButtonDefaults.shapes(),
            enabled = details.isComplete && !busy,
            modifier = Modifier.pressBounce(0.96f).fillMaxWidth().height(56.dp).testTag("connect")
        ) {
            if (busy) {
                LoadingIndicator(Modifier.size(24.dp))
                Spacer(Modifier.width(12.dp))
                Text(stringResource(R.string.connecting))
            } else {
                Sym(R.drawable.sym_computer, null)
                Spacer(Modifier.width(12.dp))
                Text(stringResource(R.string.connect))
            }
        }
        Spacer(Modifier.height(8.dp))
    }
}

/** A hex code: anything else typed or pasted is dropped, and it shows in groups of four. */
@Composable
private fun CodeField(
    value: String,
    length: Int,
    label: Int,
    tag: String,
    hint: Int,
    enabled: Boolean,
    onChange: (String) -> Unit
) {
    OutlinedTextField(
        value = value,
        onValueChange = { onChange(hexOnly(it, length)) },
        label = { Text(stringResource(label)) },
        supportingText = { Text(stringResource(hint, value.length, length)) },
        isError = value.isNotEmpty() && value.length != length,
        enabled = enabled,
        visualTransformation = FourGroups,
        textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace),
        keyboardOptions =
            KeyboardOptions(
                keyboardType = KeyboardType.Ascii,
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false
            ),
        modifier = Modifier.fillMaxWidth().testTag(tag)
    )
}

/** Shows hex as "abcd ef01 23" while the value stays plain; the cursor maps across the spaces. */
private val FourGroups =
    VisualTransformation { text ->
        val raw = text.text
        TransformedText(
            AnnotatedString(groupsOfFour(raw)),
            object : OffsetMapping {
                override fun originalToTransformed(offset: Int) = if (offset == 0) 0 else offset + (offset - 1) / 4

                override fun transformedToOriginal(offset: Int) = (offset - offset / 5).coerceIn(0, raw.length)
            }
        )
    }

private fun FailureReason.message(): Int = when (this) {
    FailureReason.InvalidAddress -> R.string.error_invalid_address
    FailureReason.InvalidKey -> R.string.error_invalid_key
    FailureReason.Unreachable -> R.string.error_unreachable
    FailureReason.Timeout -> R.string.error_timeout
    FailureReason.Internal -> R.string.error_internal
    FailureReason.LocalNetworkDenied -> R.string.error_local_network_denied
    FailureReason.InvalidPairingCode -> R.string.error_invalid_pairing_code
    FailureReason.ApprovalTimeout -> R.string.error_approval_timeout
    FailureReason.ScannerUnavailable -> R.string.error_scanner_unavailable
}

/** Air mode: the move pad (the clutch) above two click zones. */
@Composable
internal fun Pointing(
    onClutch: (Boolean) -> Unit,
    onPress: (MouseButton, Long) -> Unit,
    onRelease: (MouseButton) -> Unit,
    modifier: Modifier,
    leftHanded: Boolean = false
) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        MovePad(onClutch, Modifier.weight(1f))
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.height(120.dp)) {
            // Left-handed: mirror the zones so the primary button sits under the left thumb's reach.
            val zones =
                listOf(
                    Triple(MouseButton.LEFT, R.string.left_click, R.drawable.sym_left_click),
                    Triple(MouseButton.RIGHT, R.string.right_click, R.drawable.sym_right_click)
                )
            for ((button, label, icon) in if (leftHanded) zones.reversed() else zones) {
                ClickZone(button, stringResource(label), icon, onPress, onRelease, Modifier.weight(1f))
            }
        }
    }
}

/** Large hold-to-move area: the pointer moves only while a finger rests here (the clutch). */
@Composable
private fun MovePad(onClutch: (Boolean) -> Unit, modifier: Modifier) {
    var held by remember { mutableStateOf(false) }
    val description = stringResource(R.string.move_pad)
    val c = MaterialTheme.colorScheme
    val corner by animateDpAsState(if (held) 56.dp else 32.dp, MaterialTheme.motionScheme.fastSpatialSpec())
    val scale by animateFloatAsState(if (held) 0.98f else 1f, MaterialTheme.motionScheme.fastSpatialSpec())
    // Neutral at rest; aqua only while the cursor is live.
    val color by animateColorAsState(
        if (held) c.tertiaryContainer else c.surfaceContainerLow,
        MaterialTheme.motionScheme.fastEffectsSpec()
    )
    val content = if (held) c.onTertiaryContainer else c.onSurfaceVariant
    Box(
        contentAlignment = Alignment.Center,
        modifier =
            modifier
                .fillMaxWidth()
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                }
                .clip(RoundedCornerShape(corner))
                .background(color)
                .semantics { contentDescription = description }
                .pointerInput(Unit) {
                    awaitEachGesture {
                        awaitFirstDown(requireUnconsumed = false)
                        held = true
                        onClutch(true)
                        try {
                            do {
                                val event = awaitPointerEvent()
                            } while (event.changes.any { it.pressed })
                        } finally {
                            held = false
                            onClutch(false)
                        }
                    }
                }
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Sym(R.drawable.sym_drag_pan, null, size = 40.dp, tint = content)
            Text(
                stringResource(if (held) R.string.move_pad_active else R.string.move_pad_hint),
                color = content,
                style = MaterialTheme.typography.titleMedium
            )
        }
    }
}

@Composable
private fun ClickZone(
    button: MouseButton,
    label: String,
    icon: Int,
    onPress: (MouseButton, Long) -> Unit,
    onRelease: (MouseButton) -> Unit,
    modifier: Modifier
) {
    var held by remember { mutableStateOf(false) }
    val view = LocalView.current
    val c = MaterialTheme.colorScheme
    val corner by animateDpAsState(if (held) 40.dp else 28.dp, MaterialTheme.motionScheme.fastSpatialSpec())
    val scale by animateFloatAsState(if (held) 0.94f else 1f, MaterialTheme.motionScheme.fastSpatialSpec())
    val color by animateColorAsState(
        if (held) c.surfaceContainerHighest else c.surfaceContainerHigh,
        MaterialTheme.motionScheme.fastEffectsSpec()
    )
    val content = c.onSurface
    Box(
        contentAlignment = Alignment.Center,
        modifier =
            modifier
                .fillMaxSize()
                .graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                }
                .clip(RoundedCornerShape(corner))
                .background(color)
                .semantics {
                    contentDescription = label
                    role = Role.Button
                    onClick {
                        onPress(button, SystemClock.uptimeMillis())
                        onRelease(button)
                        true
                    }
                }.pointerInput(button) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        held = true
                        view.performHapticFeedback(android.view.HapticFeedbackConstants.KEYBOARD_TAP)
                        onPress(button, down.uptimeMillis)
                        try {
                            waitForUpOrCancellation()
                        } finally {
                            held = false
                            onRelease(button)
                        }
                    }
                }
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Sym(icon, null, size = 32.dp, tint = content)
            Text(label, color = content, style = MaterialTheme.typography.labelLarge)
        }
    }
}

@Composable
private fun Message(icon: Int, text: String) {
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Sym(icon, null, size = 48.dp, tint = MaterialTheme.colorScheme.error)
        Text(text, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)
    }
}

/** Air mode keeps the screen on: Wi-Fi low-latency mode only applies with the screen on. */
@Composable
private fun KeepScreenOn() {
    val view = LocalView.current
    DisposableEffect(view) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
}

/** After this long, a search says what to check. */
private const val SLOW_AFTER_MS = 8_000L
