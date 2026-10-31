package app.airmouse

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.airmouse.core.PowerAction
import app.airmouse.core.UnlockStatus

/**
 * Everything done to the whole computer (lock, Remote Unlock, sleep), in one sheet opened from the
 * app bar, apart from the media and key controls so none of it is pressed by accident.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ComputerSheet(
    name: String,
    unlock: RemoteUnlockUi,
    onUnlock: () -> Unit,
    actions: InputActions,
    pro: ProUi,
    onDismiss: () -> Unit
) {
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(start = 24.dp, end = 24.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(name, style = MaterialTheme.typography.headlineSmall)
                Text(
                    stringResource(R.string.computer_hint),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            UnlockCard(unlock, onUnlock)
            PowerRow(actions, pro)
        }
    }
}

/**
 * Remote Unlock: unlock the connected computer's lock screen with a
 * biometric once the computer has handed this phone its share; until then, how to set it up.
 */
@Composable
private fun UnlockCard(unlock: RemoteUnlockUi, onUnlock: () -> Unit) {
    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh),
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Sym(R.drawable.sym_fingerprint, null, tint = MaterialTheme.colorScheme.primary)
                Spacer(Modifier.width(12.dp))
                Text(stringResource(R.string.unlock_title), style = MaterialTheme.typography.titleMedium)
            }
            Text(
                stringResource(if (unlock.enrolled) R.string.unlock_hint else R.string.unlock_setup_hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            if (unlock.enrolled) {
                Button(
                    onClick = onUnlock,
                    shapes = ButtonDefaults.shapes(),
                    enabled = !unlock.busy,
                    modifier = Modifier.pressBounce(0.94f).fillMaxWidth().height(64.dp).testTag("remote_unlock")
                ) {
                    Sym(R.drawable.sym_fingerprint, null)
                    Spacer(Modifier.width(12.dp))
                    Text(
                        stringResource(if (unlock.busy) R.string.unlock_working else R.string.unlock_button),
                        style = MaterialTheme.typography.titleMedium
                    )
                }
            }
            unlock.status?.let {
                Text(
                    stringResource(unlockMessage(it)),
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (it == UnlockStatus.UNLOCKED) {
                        MaterialTheme.colorScheme.onSurface
                    } else {
                        MaterialTheme.colorScheme.error
                    },
                    modifier = Modifier.testTag("unlock_status").semantics { liveRegion = LiveRegionMode.Polite }
                )
            }
        }
    }
}

/** The computer offers a Remote Unlock share: set it up here with a biometric, or not now. */
@Composable
fun EnrollDialog(onAccept: () -> Unit, onDecline: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDecline,
        icon = { Sym(R.drawable.sym_fingerprint, null) },
        title = { Text(stringResource(R.string.unlock_enroll_title)) },
        text = { Text(stringResource(R.string.unlock_enroll_text)) },
        confirmButton = {
            TextButton(
                onClick = onAccept,
                shapes = ButtonDefaults.shapes(),
                modifier = Modifier.testTag("enroll_accept")
            ) {
                Text(stringResource(R.string.unlock_enroll_accept))
            }
        },
        dismissButton = {
            TextButton(onClick = onDecline, shapes = ButtonDefaults.shapes()) { Text(stringResource(R.string.cancel)) }
        }
    )
}

/** Lock and sleep the computer (Pro). Sleep asks first: it ends the session. */
@Composable
private fun PowerRow(actions: InputActions, pro: ProUi) {
    if (!pro.access.unlocked) {
        Row(Modifier.fillMaxWidth().testTag("power_offer"), verticalAlignment = Alignment.CenterVertically) {
            Sym(R.drawable.sym_workspace_premium, null, size = 18.dp, tint = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.width(8.dp))
            Text(stringResource(R.string.power_pro), style = MaterialTheme.typography.bodySmall)
        }
        return
    }
    var confirmSleep by remember { mutableStateOf(false) }
    if (confirmSleep) {
        AlertDialog(
            onDismissRequest = { confirmSleep = false },
            icon = { Sym(R.drawable.sym_bedtime, null) },
            title = { Text(stringResource(R.string.power_sleep_title)) },
            text = { Text(stringResource(R.string.power_sleep_text)) },
            confirmButton = {
                TextButton(onClick = {
                    confirmSleep = false
                    actions.power(PowerAction.SLEEP)
                }, shapes = ButtonDefaults.shapes(), modifier = Modifier.testTag("confirm_sleep")) {
                    Text(stringResource(R.string.power_sleep))
                }
            },
            dismissButton = {
                TextButton(onClick = {
                    confirmSleep = false
                }, shapes = ButtonDefaults.shapes()) { Text(stringResource(R.string.cancel)) }
            }
        )
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth().height(88.dp)) {
        PowerButton(R.drawable.sym_lock, R.string.power_lock, "power_lock", pushWeight()) {
            actions.power(PowerAction.LOCK)
        }
        PowerButton(R.drawable.sym_bedtime, R.string.power_sleep, "power_sleep", pushWeight()) { confirmSleep = true }
    }
}

@Composable
private fun PowerButton(icon: Int, label: Int, tag: String, modifier: Modifier, onClick: () -> Unit) {
    FilledTonalButton(
        onClick = onClick,
        shapes = ButtonDefaults.shapes(RoundedCornerShape(Dimens.largeRadius), ButtonDefaults.largePressedShape),
        modifier = modifier.fillMaxHeight().testTag(tag)
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Sym(icon, null, size = 28.dp)
            Text(stringResource(label), style = MaterialTheme.typography.titleSmall)
        }
    }
}
