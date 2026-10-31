package app.airmouse

import android.view.HapticFeedbackConstants
import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.FilledTonalToggleButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedToggleButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/**
 * Keys: pick what you control (Windows, Mac, Linux or, over Bluetooth, a TV), type, and use that
 * platform's shortcuts. Function keys and the numpad sit behind "More keys" (Pro).
 */
@Composable
fun KeysPage(
    actions: InputActions,
    platform: Platform,
    overBluetooth: Boolean,
    onPlatform: (Platform) -> Unit,
    pro: ProUi,
    modifier: Modifier
) {
    val view = LocalView.current
    // Modifiers latched on the bar apply to the next key, shortcut or function key (Alt+F4).
    var latched by remember { mutableStateOf(emptySet<Int>()) }
    val choices = if (overBluetooth) Platform.entries else Platform.entries - Platform.Tv
    val shown = if (platform in choices) platform else Platform.Windows
    val run = { combo: Combo ->
        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        combo.send(actions::key) { actions.consumer(it) }
    }
    Column(modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Dimens.gap)) {
        PlatformPicker(choices, shown, onPlatform)
        if (!overBluetooth) {
            Text(
                stringResource(R.string.tv_over_bluetooth),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
        val groups = shortcutsFor(shown)
        if (shown == Platform.Tv) {
            Remote(groups.first().shortcuts, run)
            TypeCard(actions, compact = true, latched, { latched = it })
            groups.drop(1).forEach { ShortcutSection(it, run) }
        } else {
            TypeCard(actions, compact = false, latched, { latched = it })
            groups.forEach { ShortcutSection(it, run) }
            MoreKeys(pro) { usage ->
                run(Combo.Keys(latched, usage))
                latched = emptySet()
            }
        }
        PrivacyNote()
    }
}

/** Segmented choice of platform; the shortcuts below follow it. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun PlatformPicker(choices: List<Platform>, selected: Platform, onSelect: (Platform) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(stringResource(R.string.shortcuts_for), style = MaterialTheme.typography.labelLarge)
        Row(horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.fillMaxWidth()) {
            choices.forEach { p ->
                OutlinedToggleButton(
                    checked = p == selected,
                    onCheckedChange = { onSelect(p) },
                    contentPadding = PaddingValues(horizontal = 8.dp),
                    modifier = pushWeight().testTag("platform_${p.name}")
                ) {
                    Sym(p.icon, null, size = 18.dp)
                    Spacer(Modifier.width(6.dp))
                    Text(stringResource(p.label), maxLines = 1, softWrap = false)
                }
            }
        }
    }
}

/** Text field mirrored to the computer, the modifier bar and the essential keys. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun TypeCard(actions: InputActions, compact: Boolean, latched: Set<Int>, onLatched: (Set<Int>) -> Unit) {
    var sent by remember { mutableStateOf("") }
    val view = LocalView.current
    val tap = { usage: Int ->
        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        Combo.Keys(latched, usage).send(actions::key) { actions.consumer(it) }
        onLatched(emptySet())
    }
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(Dimens.cardPadding), verticalArrangement = Arrangement.spacedBy(Dimens.gap)) {
            OutlinedTextField(
                value = sent,
                onValueChange = { now ->
                    val edit = diffText(sent, now)
                    val stroke = edit.insert.singleOrNull()?.let(::keyFor)
                    if (latched.isNotEmpty() && stroke != null && edit.backspaces == 0) {
                        val held = if (stroke.shift) latched + Usage.LEFT_SHIFT else latched
                        Combo.Keys(held, stroke.usage).send(actions::key) { actions.consumer(it) }
                        onLatched(emptySet())
                    } else {
                        repeat(edit.backspaces) {
                            actions.key(Usage.BACKSPACE, true)
                            actions.key(Usage.BACKSPACE, false)
                        }
                        if (edit.insert.isNotEmpty()) actions.text(edit.insert)
                        sent = now.takeLast(MIRROR_CHARS)
                    }
                    view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                },
                label = { Text(stringResource(R.string.keys_field)) },
                leadingIcon = { Sym(R.drawable.sym_keyboard, null) },
                shape = RoundedCornerShape(16.dp),
                modifier = Modifier.fillMaxWidth().testTag("keys_field")
            )
            if (!compact) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.fillMaxWidth()) {
                    for ((label, usage) in listOf(
                        "Ctrl" to Usage.LEFT_CTRL,
                        "Alt" to Usage.LEFT_ALT,
                        "Win" to Usage.LEFT_GUI,
                        "Shift" to Usage.LEFT_SHIFT
                    )) {
                        FilledTonalToggleButton(
                            checked = usage in latched,
                            onCheckedChange = { onLatched(if (it) latched + usage else latched - usage) },
                            modifier = pushWeight()
                        ) { Text(label, maxLines = 1) }
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    KeyButton(stringResource(R.string.key_escape), pushWeight(), label = "Esc") {
                        tap(Usage.ESCAPE)
                    }
                    KeyButton(stringResource(R.string.key_tab), pushWeight(), R.drawable.sym_keyboard_tab) {
                        tap(Usage.TAB)
                    }
                    KeyButton(stringResource(R.string.key_backspace), pushWeight(), R.drawable.sym_backspace) {
                        tap(Usage.BACKSPACE)
                    }
                    KeyButton(stringResource(R.string.key_enter), pushWeight(), R.drawable.sym_keyboard_return) {
                        tap(Usage.ENTER)
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    KeyButton(stringResource(R.string.key_left), pushWeight(), R.drawable.sym_arrow_back) {
                        tap(Usage.LEFT)
                    }
                    KeyButton(stringResource(R.string.key_up), pushWeight(), R.drawable.sym_arrow_upward) {
                        tap(Usage.UP)
                    }
                    KeyButton(stringResource(R.string.key_down), pushWeight(), R.drawable.sym_arrow_downward) {
                        tap(Usage.DOWN)
                    }
                    KeyButton(stringResource(R.string.key_right), pushWeight(), R.drawable.sym_arrow_forward) {
                        tap(Usage.RIGHT)
                    }
                }
            }
        }
    }
}

@Composable
private fun KeyButton(
    description: String,
    modifier: Modifier,
    @DrawableRes icon: Int? = null,
    label: String? = null,
    onClick: () -> Unit
) {
    FilledTonalButton(
        onClick = onClick,
        shapes = ButtonDefaults.shapes(RoundedCornerShape(Dimens.smallRadius), ButtonDefaults.largePressedShape),
        modifier = modifier.height(Dimens.keyHeight).semantics { contentDescription = description }
    ) {
        if (icon != null) Sym(icon, null) else Text(label.orEmpty(), maxLines = 1)
    }
}

/** A titled grid of shortcut tiles, three per row. */
@Composable
private fun ShortcutSection(group: ShortcutGroup, run: (Combo) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionTitle(stringResource(group.title))
        group.shortcuts.chunked(COLUMNS).forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                row.forEach { s -> ShortcutTile(s, pushWeight()) { run(s.combo) } }
                repeat(COLUMNS - row.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}

@Composable
private fun ShortcutTile(shortcut: Shortcut, modifier: Modifier, onClick: () -> Unit) {
    FilledTonalButton(
        onClick = onClick,
        shapes = ButtonDefaults.shapes(RoundedCornerShape(Dimens.tileRadius), ButtonDefaults.largePressedShape),
        colors =
            ButtonDefaults.filledTonalButtonColors(
                containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                contentColor = MaterialTheme.colorScheme.onSurface
            ),
        contentPadding = PaddingValues(horizontal = 6.dp, vertical = 8.dp),
        modifier = modifier.height(Dimens.tileHeight).testTag("shortcut_${shortcut.id}")
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Sym(shortcut.icon, null, size = 22.dp, tint = MaterialTheme.colorScheme.primary)
            Text(
                stringResource(shortcut.label),
                style = MaterialTheme.typography.labelMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                textAlign = TextAlign.Center
            )
        }
    }
}

/** TV remote: a D-pad with OK in the middle, then Back, Home and Menu. */
@Composable
private fun Remote(remote: List<Shortcut>, run: (Combo) -> Unit) {
    val byId = remote.associateBy { it.id }
    val pad = @Composable { id: String ->
        val s = byId.getValue(id)
        FilledTonalIconButton(
            onClick = { run(s.combo) },
            shapes = IconButtonDefaults.shapes(
                RoundedCornerShape(Dimens.tileRadius),
                IconButtonDefaults.mediumPressedShape
            ),
            modifier = Modifier.pressBounce(0.86f).size(Dimens.dpadKey).testTag("shortcut_$id")
        ) { Sym(s.icon, stringResource(s.label), size = 32.dp) }
    }
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(
            Modifier.fillMaxWidth().padding(Dimens.cardPadding),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            pad("up")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                pad("left")
                val ok = byId.getValue("ok")
                FilledIconButton(
                    onClick = { run(ok.combo) },
                    shapes = IconButtonDefaults.shapes(CircleShape, IconButtonDefaults.mediumPressedShape),
                    modifier = Modifier.pressBounce(0.86f).size(Dimens.dpadKey).testTag("shortcut_ok")
                ) { Text(stringResource(ok.label), style = MaterialTheme.typography.titleMedium) }
                pad("right")
            }
            pad("down")
            Spacer(Modifier.height(4.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                listOf("back", "launcher", "menu").forEach { pad(it) }
            }
        }
    }
}

@Composable
fun SectionTitle(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(top = 4.dp)
    )
}

@Composable
private fun PrivacyNote() {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(bottom = 8.dp)) {
        Sym(R.drawable.sym_lock, null, size = 16.dp, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.width(8.dp))
        Text(
            stringResource(R.string.keys_privacy),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
}

private const val COLUMNS = 3
private const val MIRROR_CHARS = 200
