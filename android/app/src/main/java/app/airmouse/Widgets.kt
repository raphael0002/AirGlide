package app.airmouse

import android.app.PendingIntent
import android.app.StatusBarManager
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.view.View
import android.widget.RemoteViews
import android.widget.Toast
import androidx.annotation.DrawableRes
import androidx.annotation.RequiresApi
import androidx.annotation.StringRes
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemColors
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.core.content.edit
import app.airmouse.core.PowerAction

/** What the home-screen remote's buttons do. Slides use the arrow keys every presentation app accepts. */
enum class RemoteAction(val intentAction: String, val combo: Combo) {
    PreviousSlide("app.airmouse.widget.PREVIOUS_SLIDE", Combo.Keys(emptySet(), Usage.LEFT)),
    NextSlide("app.airmouse.widget.NEXT_SLIDE", Combo.Keys(emptySet(), Usage.RIGHT)),
    PlayPause("app.airmouse.widget.PLAY_PAUSE", Combo.Media(Consumer.PLAY_PAUSE)),
    VolumeDown("app.airmouse.widget.VOLUME_DOWN", Combo.Media(Consumer.VOLUME_DOWN)),
    VolumeUp("app.airmouse.widget.VOLUME_UP", Combo.Media(Consumer.VOLUME_UP));

    companion object {
        fun fromIntent(action: String?): RemoteAction? = entries.firstOrNull { it.intentAction == action }
    }
}

/**
 * Home-screen remote: connection status, previous/next slide, play/pause and volume. Buttons work
 * while the phone is connected (the foreground service keeps the session alive); otherwise the
 * widget opens the app to connect. Broadcasts are explicit to this receiver, which is not exported.
 */
class RemoteWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = refresh(context)

    override fun onReceive(context: Context, intent: Intent) {
        val action = RemoteAction.fromIntent(intent.action)
        if (action == null) {
            super.onReceive(context, intent)
            return
        }
        AirSession.init(context)
        if (AirSession.state.value == LinkState.Connected) AirSession.sendCombo(action.combo)
    }

    companion object {
        private val buttons =
            mapOf(
                R.id.widget_previous to RemoteAction.PreviousSlide,
                R.id.widget_next to RemoteAction.NextSlide,
                R.id.widget_play to RemoteAction.PlayPause,
                R.id.widget_volume_down to RemoteAction.VolumeDown,
                R.id.widget_volume_up to RemoteAction.VolumeUp
            )

        /** Redraws every placed remote widget for the current connection state. */
        fun refresh(context: Context) {
            val manager = AppWidgetManager.getInstance(context)
            val ids = manager.getAppWidgetIds(ComponentName(context, RemoteWidget::class.java))
            if (ids.isEmpty()) return
            manager.updateAppWidget(ids, views(context))
        }

        fun views(context: Context): RemoteViews {
            val connected = AirSession.isInitialized && AirSession.state.value == LinkState.Connected
            val views = RemoteViews(context.packageName, R.layout.widget_remote)
            views.setTextViewText(
                R.id.widget_status,
                context.getString(if (connected) R.string.widget_connected else R.string.widget_tap_to_connect)
            )
            val open = PendingIntent.getActivity(
                context,
                0,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE
            )
            views.setOnClickPendingIntent(R.id.widget_header, open)
            for ((id, action) in buttons) {
                val pending =
                    if (connected) {
                        PendingIntent.getBroadcast(
                            context,
                            action.ordinal,
                            Intent(action.intentAction).setClass(context, RemoteWidget::class.java),
                            PendingIntent.FLAG_IMMUTABLE
                        )
                    } else {
                        open
                    }
                views.setOnClickPendingIntent(id, pending)
            }
            return views
        }
    }
}

/** Quick Settings tile: shows whether the phone controls a computer; tap disconnects or opens the app. */
class AirMouseTile : TileService() {
    override fun onStartListening() {
        AirSession.init(this)
        val connected = AirSession.state.value == LinkState.Connected
        qsTile?.apply {
            state = if (connected) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                subtitle = getString(if (connected) R.string.widget_connected else R.string.status_disconnected)
            }
            updateTile()
        }
    }

    override fun onClick() {
        AirSession.init(this)
        if (AirSession.state.value == LinkState.Connected) {
            AirSession.disconnect()
            onStartListening()
            return
        }
        openAndCollapse(mainScreen())
    }
}

/**
 * Actions a widget or tile opens the app for, because they need the screen: Remote Unlock asks
 * for a biometric, Wake shows the search. Each comes in through its own activity-alias that is
 * not exported, so only this app's widgets and tiles can reach it; another app can start the main
 * screen, but that never asks for an unlock.
 */
enum class OpenAction(val alias: String) {
    Unlock("app.airmouse.UnlockShortcut"),
    Wake("app.airmouse.WakeShortcut");

    fun intent(context: Context): Intent = Intent().setClassName(context, alias).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    fun pendingIntent(context: Context): PendingIntent =
        PendingIntent.getActivity(context, ordinal + 1, intent(context), PendingIntent.FLAG_IMMUTABLE)

    companion object {
        fun from(component: String?): OpenAction? = entries.firstOrNull { it.alias == component }
    }
}

/** Widget actions that need no screen: sent straight to the connected computer. */
enum class ComputerAction(val intentAction: String) {
    Lock("app.airmouse.widget.LOCK");

    companion object {
        fun fromIntent(action: String?): ComputerAction? = entries.firstOrNull { it.intentAction == action }
    }
}

/** Locks the connected computer (Pro, like the Computer sheet); false when it cannot. */
private fun lockComputer(context: Context): Boolean {
    AirSession.init(context)
    Pro.init(context)
    if (AirSession.state.value != LinkState.Connected || !Pro.access.value.unlocked) return false
    AirSession.power(PowerAction.LOCK)
    return true
}

/**
 * Home-screen Computer widget: Unlock (opens the app for the biometric), Lock (sent at once while
 * connected) and Wake (once the companion has said which card to wake). Broadcasts are explicit to
 * this receiver, which is not exported.
 */
class ComputerWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = refresh(context)

    override fun onReceive(context: Context, intent: Intent) {
        if (ComputerAction.fromIntent(intent.action) == ComputerAction.Lock) {
            lockComputer(context)
            return
        }
        super.onReceive(context, intent)
    }

    companion object {
        /** Redraws every placed Computer widget for the current connection and computer. */
        fun refresh(context: Context) {
            val manager = AppWidgetManager.getInstance(context)
            val ids = manager.getAppWidgetIds(ComponentName(context, ComputerWidget::class.java))
            if (ids.isEmpty()) return
            manager.updateAppWidget(ids, views(context))
        }

        fun views(context: Context): RemoteViews {
            val ready = AirSession.isInitialized
            val connected = ready && AirSession.state.value == LinkState.Connected
            val computer = if (ready) AirSession.paired.value.lastOrNull() else null
            val views = RemoteViews(context.packageName, R.layout.widget_computer)
            val state = context.getString(if (connected) R.string.widget_connected else R.string.widget_tap_to_connect)
            views.setTextViewText(
                R.id.widget_computer_status,
                computer?.let { context.getString(R.string.widget_status_named, it.name, state) } ?: state
            )
            val open = PendingIntent.getActivity(
                context,
                0,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                PendingIntent.FLAG_IMMUTABLE
            )
            views.setOnClickPendingIntent(R.id.widget_computer_header, open)
            views.setOnClickPendingIntent(R.id.widget_unlock, OpenAction.Unlock.pendingIntent(context))
            val lock =
                if (connected) {
                    PendingIntent.getBroadcast(
                        context,
                        0,
                        Intent(ComputerAction.Lock.intentAction).setClass(context, ComputerWidget::class.java),
                        PendingIntent.FLAG_IMMUTABLE
                    )
                } else {
                    open
                }
            views.setOnClickPendingIntent(R.id.widget_lock, lock)
            // Wake only while the computer is away and its network card is known.
            val canWake = !connected && computer?.mac?.isNotEmpty() == true
            views.setViewVisibility(R.id.widget_wake, if (canWake) View.VISIBLE else View.GONE)
            views.setOnClickPendingIntent(R.id.widget_wake, OpenAction.Wake.pendingIntent(context))
            return views
        }
    }
}

/** Opens [intent] (one of this app's screens) from a Quick Settings tile and closes the shade. */
private fun TileService.openAndCollapse(intent: Intent) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        val code = intent.component?.className.hashCode()
        startActivityAndCollapse(PendingIntent.getActivity(this, code, intent, PendingIntent.FLAG_IMMUTABLE))
    } else {
        // Android 13 and older only accept an Intent here.
        @Suppress("DEPRECATION", "StartActivityAndCollapseDeprecated")
        startActivityAndCollapse(intent)
    }
}

private fun Context.mainScreen(): Intent =
    Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

/** Quick Settings tile: unlock the computer with a fingerprint or face (opens the app to ask). */
class UnlockTile : TileService() {
    override fun onTileAdded() = markTile(this, UnlockTile::class.java, true)

    override fun onTileRemoved() = markTile(this, UnlockTile::class.java, false)

    override fun onStartListening() {
        AirSession.init(this)
        val name = AirSession.paired.value.lastOrNull()?.name
        qsTile?.apply {
            state = if (name != null) Tile.STATE_INACTIVE else Tile.STATE_UNAVAILABLE
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) subtitle = name
            updateTile()
        }
    }

    override fun onClick() {
        // The phone may be locked: unlock it first so the biometric prompt can show.
        unlockAndRun { openAndCollapse(OpenAction.Unlock.intent(this)) }
    }
}

/** Quick Settings tile: lock the connected computer at once; otherwise opens the app. */
class LockTile : TileService() {
    override fun onTileAdded() = markTile(this, LockTile::class.java, true)

    override fun onTileRemoved() = markTile(this, LockTile::class.java, false)

    override fun onStartListening() {
        AirSession.init(this)
        val connected = AirSession.state.value == LinkState.Connected
        qsTile?.apply {
            state = if (connected) Tile.STATE_INACTIVE else Tile.STATE_UNAVAILABLE
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                subtitle = getString(if (connected) R.string.widget_connected else R.string.status_disconnected)
            }
            updateTile()
        }
    }

    override fun onClick() {
        if (lockComputer(this)) {
            qsTile?.apply {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) subtitle = getString(R.string.tile_locked)
                updateTile()
            }
            return
        }
        openAndCollapse(mainScreen())
    }
}

/**
 * Settings rows that put the widgets on the home screen and the tiles in Quick Settings with one
 * tap, through the system's own confirmation prompts. Rows the phone cannot offer are left out.
 */
@Composable
fun HomeShortcuts(colors: ListItemColors) {
    val context = LocalContext.current
    val widgets = AppWidgetManager.getInstance(context)
    if (widgets.isRequestPinAppWidgetSupported) {
        AddRow(
            R.drawable.sym_computer,
            R.string.add_computer_widget,
            R.string.computer_widget_description,
            "add_computer_widget",
            colors
        ) {
            pinWidget(context, widgets, ComputerWidget::class.java)
        }
        AddRow(
            R.drawable.sym_play_circle,
            R.string.add_remote_widget,
            R.string.widget_description,
            "add_remote_widget",
            colors
        ) {
            pinWidget(context, widgets, RemoteWidget::class.java)
        }
    }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        TileRow(
            UnlockTile::class.java,
            R.drawable.sym_fingerprint,
            R.string.tile_unlock_label,
            R.string.add_unlock_tile_hint,
            "add_unlock_tile",
            colors
        )
        TileRow(
            LockTile::class.java,
            R.drawable.sym_lock,
            R.string.tile_lock_label,
            R.string.add_lock_tile_hint,
            "add_lock_tile",
            colors
        )
    }
}

/**
 * A Quick Settings tile row. Add asks Android and every answer is shown: when the tile is already
 * there Android adds nothing and says nothing. A tile already in Quick Settings shows as Added.
 */
@RequiresApi(Build.VERSION_CODES.TIRAMISU)
@Composable
private fun TileRow(
    tile: Class<out TileService>,
    @DrawableRes icon: Int,
    @StringRes label: Int,
    @StringRes detail: Int,
    tag: String,
    colors: ListItemColors
) {
    val context = LocalContext.current
    var added by remember { mutableStateOf(isTileAdded(context, tile)) }
    AddRow(icon, label, detail, tag, colors, added) {
        addTile(context, tile, label, icon) { added = it }
    }
}

@Composable
private fun AddRow(
    @DrawableRes icon: Int,
    @StringRes title: Int,
    @StringRes detail: Int,
    tag: String,
    colors: ListItemColors,
    added: Boolean = false,
    onAdd: () -> Unit
) {
    ListItem(
        leadingContent = { Sym(icon, null) },
        headlineContent = { Text(stringResource(title)) },
        supportingContent = { Text(stringResource(detail)) },
        trailingContent = {
            if (added) {
                // Still tappable: Android then says where to find it.
                TextButton(onClick = onAdd, shapes = ButtonDefaults.shapes(), modifier = Modifier.testTag(tag)) {
                    Text(stringResource(R.string.added))
                }
            } else {
                OutlinedButton(
                    onClick = onAdd,
                    shapes = ButtonDefaults.shapes(),
                    modifier = Modifier.pressBounce().testTag(tag)
                ) { Text(stringResource(R.string.add)) }
            }
        },
        colors = colors
    )
}

@RequiresApi(Build.VERSION_CODES.TIRAMISU)
private fun addTile(
    context: Context,
    tile: Class<out TileService>,
    @StringRes label: Int,
    @DrawableRes icon: Int,
    onAdded: (Boolean) -> Unit
) {
    val name = context.getString(label)
    val manager = context.getSystemService(StatusBarManager::class.java)
    if (manager == null) {
        toast(context, context.getString(R.string.tile_add_failed, name))
        return
    }
    manager.requestAddTileService(
        ComponentName(context, tile),
        name,
        Icon.createWithResource(context, icon),
        context.mainExecutor
    ) { result ->
        val inQuickSettings =
            result == StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED ||
                result == StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED
        if (inQuickSettings) markTile(context, tile, true)
        onAdded(inQuickSettings)
        when (result) {
            StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED -> toast(
                context,
                context.getString(R.string.tile_added, name)
            )

            StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED ->
                toast(context, context.getString(R.string.tile_already_added, name))

            StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_NOT_ADDED -> Unit

            else -> toast(context, context.getString(R.string.tile_add_failed, name))
        }
    }
}

private fun pinWidget(context: Context, widgets: AppWidgetManager, widget: Class<*>) {
    if (!widgets.requestPinAppWidget(ComponentName(context, widget), null, null)) {
        toast(context, context.getString(R.string.widget_add_failed))
    }
}

private fun toast(context: Context, text: String) = Toast.makeText(context, text, Toast.LENGTH_LONG).show()

/** Whether a tile is in Quick Settings, as its service last heard (onTileAdded/onTileRemoved). */
private fun isTileAdded(context: Context, tile: Class<*>): Boolean =
    context.getSharedPreferences(TILES, Context.MODE_PRIVATE).getBoolean(tile.simpleName, false)

private fun markTile(context: Context, tile: Class<*>, added: Boolean) =
    context.getSharedPreferences(TILES, Context.MODE_PRIVATE).edit { putBoolean(tile.simpleName, added) }

private const val TILES = "tiles"
