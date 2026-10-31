package app.airmouse

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp

/** USB HID usages of the full keyboard (HID Usage Tables, Keyboard/Keypad page). */
private val FUNCTION_KEYS = (1..12).map { "F$it" to 0x39 + it }
private val NAVIGATION_KEYS =
    listOf("Ins" to 0x49, "Del" to 0x4C, "Home" to 0x4A, "End" to 0x4D, "PgUp" to 0x4B, "PgDn" to 0x4E)
private val NUMPAD =
    listOf(
        listOf("7" to 0x5F, "8" to 0x60, "9" to 0x61, "/" to 0x54),
        listOf("4" to 0x5C, "5" to 0x5D, "6" to 0x5E, "*" to 0x55),
        listOf("1" to 0x59, "2" to 0x5A, "3" to 0x5B, "-" to 0x56),
        listOf("0" to 0x62, "." to 0x63, "⏎" to 0x58, "+" to 0x57)
    )

/**
 * Full keyboard (Pro): function keys, navigation keys and a numpad.
 * [press] taps a key with whatever modifiers the bar has latched (so Alt+F4 works).
 */
@Composable
fun MoreKeys(pro: ProUi, press: (Int) -> Unit) {
    if (!pro.access.unlocked) {
        Row(Modifier.testTag("more_keys_offer"), verticalAlignment = Alignment.CenterVertically) {
            Sym(R.drawable.sym_workspace_premium, null, size = 18.dp, tint = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.width(8.dp))
            Text(
                stringResource(R.string.more_keys_pro),
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.weight(1f)
            )
            TextButton(
                onClick = if (pro.access ==
                    ProAccess.TrialAvailable
                ) {
                    pro.onStartTrial
                } else {
                    pro.onBuy
                },
                shapes = ButtonDefaults.shapes()
            ) {
                Text(stringResource(if (pro.access == ProAccess.TrialAvailable) R.string.pro_try else R.string.pro_get))
            }
        }
        return
    }
    var open by rememberSaveable { mutableStateOf(false) }
    OutlinedButton(onClick = {
        open = !open
    }, shapes = ButtonDefaults.shapes(), modifier = Modifier.pressBounce(0.95f).fillMaxWidth().testTag("more_keys")) {
        Text(stringResource(R.string.more_keys))
        Spacer(Modifier.width(8.dp))
        Sym(if (open) R.drawable.sym_keyboard_arrow_up else R.drawable.sym_keyboard_arrow_down, null, size = 18.dp)
    }
    if (!open) return
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionTitle(stringResource(R.string.function_keys))
        FUNCTION_KEYS.chunked(6).forEach { KeyRow(it, press) }
        KeyRow(NAVIGATION_KEYS, press)
        SectionTitle(stringResource(R.string.numpad))
        NUMPAD.forEach { row -> KeyRow(row, press, tagPrefix = "numpad_") }
    }
}

@Composable
private fun KeyRow(keys: List<Pair<String, Int>>, press: (Int) -> Unit, tagPrefix: String? = null) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), modifier = Modifier.fillMaxWidth()) {
        keys.forEach { (label, usage) ->
            val tag = tagPrefix?.let { Modifier.testTag(it + label) } ?: Modifier
            FilledTonalButton(
                onClick = { press(usage) },
                shapes = ButtonDefaults.shapes(
                    RoundedCornerShape(Dimens.smallRadius),
                    ButtonDefaults.largePressedShape
                ),
                contentPadding = androidx.compose.foundation.layout.PaddingValues(0.dp),
                modifier = pushWeight().height(Dimens.keyHeight).then(tag)
            ) { Text(label, maxLines = 1) }
        }
    }
}
