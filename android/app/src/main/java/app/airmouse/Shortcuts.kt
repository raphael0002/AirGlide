package app.airmouse

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes

/** What the phone controls; shortcuts differ per platform. TV means Android TV, Google TV or Fire TV over Bluetooth. */
enum class Platform(@StringRes val label: Int, @DrawableRes val icon: Int) {
    Windows(R.string.platform_windows, R.drawable.sym_desktop_windows),
    Mac(R.string.platform_mac, R.drawable.sym_laptop_mac),
    Linux(R.string.platform_linux, R.drawable.sym_terminal),
    Tv(R.string.platform_tv, R.drawable.sym_tv)
}

/** A key combination (modifiers held around one key) or a consumer-control key (TV, media). */
sealed interface Combo {
    data class Keys(val modifiers: Set<Int>, val key: Int) : Combo

    data class Media(val usage: Int) : Combo

    /** Presses modifiers in order, taps the key, releases modifiers in reverse order. */
    fun send(key: (Int, Boolean) -> Unit, consumer: (Int) -> Unit) {
        when (this) {
            is Keys -> {
                modifiers.forEach { key(it, true) }
                key(this.key, true)
                key(this.key, false)
                modifiers.reversed().forEach { key(it, false) }
            }

            is Media -> consumer(usage)
        }
    }
}

data class Shortcut(val id: String, @StringRes val label: Int, @DrawableRes val icon: Int, val combo: Combo)

data class ShortcutGroup(@StringRes val title: Int, val shortcuts: List<Shortcut>)

private fun keys(vararg modifiersThenKey: Int) =
    Combo.Keys(modifiersThenKey.dropLast(1).toSet(), modifiersThenKey.last())

private const val CTRL = Usage.LEFT_CTRL
private const val SHIFT = Usage.LEFT_SHIFT
private const val ALT = Usage.LEFT_ALT
private const val GUI = Usage.LEFT_GUI

/**
 * The shortcuts each platform documents for these actions (Microsoft "Keyboard shortcuts in
 * Windows", Apple "Mac keyboard shortcuts", GNOME and KDE defaults, Android TV key layouts).
 */
fun shortcutsFor(platform: Platform): List<ShortcutGroup> = when (platform) {
    Platform.Windows -> windows()
    Platform.Mac -> mac()
    Platform.Linux -> linux()
    Platform.Tv -> tv()
}

private fun editing(cmd: Int, redo: Combo) = ShortcutGroup(
    R.string.group_editing,
    listOf(
        Shortcut("copy", R.string.sc_copy, R.drawable.sym_content_copy, keys(cmd, Usage.C)),
        Shortcut("cut", R.string.sc_cut, R.drawable.sym_content_cut, keys(cmd, Usage.X)),
        Shortcut("paste", R.string.sc_paste, R.drawable.sym_content_paste, keys(cmd, Usage.V)),
        Shortcut("undo", R.string.sc_undo, R.drawable.sym_undo, keys(cmd, Usage.Z)),
        Shortcut("redo", R.string.sc_redo, R.drawable.sym_redo, redo),
        Shortcut("select_all", R.string.sc_select_all, R.drawable.sym_select_all, keys(cmd, Usage.A)),
        Shortcut("find", R.string.sc_find, R.drawable.sym_search, keys(cmd, Usage.F)),
        Shortcut("save", R.string.sc_save, R.drawable.sym_save, keys(cmd, Usage.S))
    )
)

private fun browser(cmd: Int, back: Combo, forward: Combo, refresh: Combo) = ShortcutGroup(
    R.string.group_browser,
    listOf(
        Shortcut("back", R.string.sc_back, R.drawable.sym_arrow_back, back),
        Shortcut("forward", R.string.sc_forward, R.drawable.sym_arrow_forward, forward),
        Shortcut("refresh", R.string.sc_refresh, R.drawable.sym_refresh, refresh),
        Shortcut("new_tab", R.string.sc_new_tab, R.drawable.sym_tab, keys(cmd, Usage.T)),
        Shortcut("close_tab", R.string.sc_close_tab, R.drawable.sym_tab_close, keys(cmd, Usage.W)),
        Shortcut("reopen_tab", R.string.sc_reopen_tab, R.drawable.sym_history, keys(cmd, SHIFT, Usage.T)),
        Shortcut("address", R.string.sc_address, R.drawable.sym_link, keys(cmd, Usage.L)),
        Shortcut("zoom_in", R.string.sc_zoom_in, R.drawable.sym_zoom_in, keys(cmd, Usage.EQUAL)),
        Shortcut("zoom_out", R.string.sc_zoom_out, R.drawable.sym_zoom_out, keys(cmd, Usage.MINUS)),
        Shortcut("zoom_reset", R.string.sc_zoom_reset, R.drawable.sym_fit_screen, keys(cmd, Usage.N0))
    )
)

private fun windows() = listOf(
    ShortcutGroup(
        R.string.group_system,
        listOf(
            Shortcut("launcher", R.string.sc_start, R.drawable.sym_apps, keys(GUI)),
            Shortcut("search", R.string.sc_search, R.drawable.sym_search, keys(GUI, Usage.S)),
            Shortcut("task_view", R.string.sc_task_view, R.drawable.sym_view_carousel, keys(GUI, Usage.TAB)),
            Shortcut("desktop", R.string.sc_desktop, R.drawable.sym_desktop_windows, keys(GUI, Usage.D)),
            Shortcut(
                "screenshot",
                R.string.sc_screenshot,
                R.drawable.sym_screenshot_monitor,
                keys(GUI, SHIFT, Usage.S)
            ),
            Shortcut("files", R.string.sc_files, R.drawable.sym_folder, keys(GUI, Usage.E)),
            Shortcut("settings", R.string.sc_settings, R.drawable.sym_settings, keys(GUI, Usage.I)),
            Shortcut(
                "task_manager",
                R.string.sc_task_manager,
                R.drawable.sym_browse_activity,
                keys(CTRL, SHIFT, Usage.ESCAPE)
            ),
            Shortcut("run", R.string.sc_run, R.drawable.sym_terminal, keys(GUI, Usage.R))
        )
    ),
    ShortcutGroup(
        R.string.group_windows,
        listOf(
            Shortcut("switch_app", R.string.sc_switch_app, R.drawable.sym_swap_horiz, keys(ALT, Usage.TAB)),
            Shortcut("close_window", R.string.sc_close_window, R.drawable.sym_close, keys(ALT, Usage.F4)),
            Shortcut("minimize", R.string.sc_minimize, R.drawable.sym_minimize, keys(GUI, Usage.DOWN)),
            Shortcut("maximize", R.string.sc_maximize, R.drawable.sym_keyboard_double_arrow_up, keys(GUI, Usage.UP)),
            Shortcut("fullscreen", R.string.sc_fullscreen, R.drawable.sym_fullscreen, keys(Usage.F11))
        )
    ),
    editing(CTRL, keys(CTRL, Usage.Y)),
    browser(CTRL, keys(ALT, Usage.LEFT), keys(ALT, Usage.RIGHT), keys(Usage.F5))
)

private fun mac() = listOf(
    ShortcutGroup(
        R.string.group_system,
        listOf(
            Shortcut("launcher", R.string.sc_spotlight, R.drawable.sym_search, keys(GUI, Usage.SPACE)),
            Shortcut("task_view", R.string.sc_mission_control, R.drawable.sym_view_carousel, keys(CTRL, Usage.UP)),
            Shortcut("desktop", R.string.sc_desktop, R.drawable.sym_desktop_windows, keys(GUI, Usage.F3)),
            Shortcut(
                "screenshot",
                R.string.sc_screenshot,
                R.drawable.sym_screenshot_monitor,
                keys(GUI, SHIFT, Usage.N4)
            ),
            Shortcut("files", R.string.sc_finder, R.drawable.sym_folder, keys(GUI, ALT, Usage.SPACE)),
            Shortcut("settings", R.string.sc_app_settings, R.drawable.sym_settings, keys(GUI, Usage.COMMA)),
            Shortcut(
                "task_manager",
                R.string.sc_force_quit,
                R.drawable.sym_browse_activity,
                keys(GUI, ALT, Usage.ESCAPE)
            )
        )
    ),
    ShortcutGroup(
        R.string.group_windows,
        listOf(
            Shortcut("switch_app", R.string.sc_switch_app, R.drawable.sym_swap_horiz, keys(GUI, Usage.TAB)),
            Shortcut("close_window", R.string.sc_close_window, R.drawable.sym_close, keys(GUI, Usage.W)),
            Shortcut("quit", R.string.sc_quit, R.drawable.sym_power_settings_new, keys(GUI, Usage.Q)),
            Shortcut("minimize", R.string.sc_minimize, R.drawable.sym_minimize, keys(GUI, Usage.M)),
            Shortcut("fullscreen", R.string.sc_fullscreen, R.drawable.sym_fullscreen, keys(CTRL, GUI, Usage.F))
        )
    ),
    editing(GUI, keys(GUI, SHIFT, Usage.Z)),
    browser(GUI, keys(GUI, Usage.LEFT_BRACKET), keys(GUI, Usage.RIGHT_BRACKET), keys(GUI, Usage.R))
)

private fun linux() = listOf(
    ShortcutGroup(
        R.string.group_system,
        listOf(
            Shortcut("launcher", R.string.sc_activities, R.drawable.sym_apps, keys(GUI)),
            Shortcut("desktop", R.string.sc_desktop, R.drawable.sym_desktop_windows, keys(GUI, Usage.D)),
            Shortcut("screenshot", R.string.sc_screenshot, R.drawable.sym_screenshot_monitor, keys(Usage.PRINT_SCREEN)),
            Shortcut("files", R.string.sc_files, R.drawable.sym_folder, keys(GUI, Usage.E)),
            Shortcut("terminal", R.string.sc_terminal, R.drawable.sym_terminal, keys(CTRL, ALT, Usage.T)),
            Shortcut("run", R.string.sc_run, R.drawable.sym_browse_activity, keys(ALT, Usage.F2))
        )
    ),
    ShortcutGroup(
        R.string.group_windows,
        listOf(
            Shortcut("switch_app", R.string.sc_switch_app, R.drawable.sym_swap_horiz, keys(ALT, Usage.TAB)),
            Shortcut("close_window", R.string.sc_close_window, R.drawable.sym_close, keys(ALT, Usage.F4)),
            Shortcut("minimize", R.string.sc_minimize, R.drawable.sym_minimize, keys(GUI, Usage.H)),
            Shortcut("maximize", R.string.sc_maximize, R.drawable.sym_keyboard_double_arrow_up, keys(GUI, Usage.UP)),
            Shortcut("fullscreen", R.string.sc_fullscreen, R.drawable.sym_fullscreen, keys(Usage.F11))
        )
    ),
    editing(CTRL, keys(CTRL, SHIFT, Usage.Z)),
    browser(CTRL, keys(ALT, Usage.LEFT), keys(ALT, Usage.RIGHT), keys(Usage.F5))
)

private fun tv() = listOf(
    ShortcutGroup(
        R.string.group_remote,
        listOf(
            Shortcut("up", R.string.key_up, R.drawable.sym_keyboard_arrow_up, keys(Usage.UP)),
            Shortcut("left", R.string.key_left, R.drawable.sym_keyboard_arrow_left, keys(Usage.LEFT)),
            Shortcut("ok", R.string.sc_ok, R.drawable.sym_radio_button_checked, keys(Usage.ENTER)),
            Shortcut("right", R.string.key_right, R.drawable.sym_keyboard_arrow_right, keys(Usage.RIGHT)),
            Shortcut("down", R.string.key_down, R.drawable.sym_keyboard_arrow_down, keys(Usage.DOWN)),
            Shortcut("back", R.string.sc_back, R.drawable.sym_arrow_back, Combo.Media(Consumer.AC_BACK)),
            Shortcut("launcher", R.string.sc_home, R.drawable.sym_home, Combo.Media(Consumer.AC_HOME)),
            Shortcut("menu", R.string.sc_menu, R.drawable.sym_menu, Combo.Media(Consumer.MENU))
        )
    ),
    ShortcutGroup(
        R.string.group_tv,
        listOf(
            Shortcut("search", R.string.sc_search, R.drawable.sym_search, Combo.Media(Consumer.AC_SEARCH)),
            Shortcut(
                "channel_up",
                R.string.sc_channel_up,
                R.drawable.sym_keyboard_double_arrow_up,
                Combo.Media(Consumer.CHANNEL_UP)
            ),
            Shortcut(
                "channel_down",
                R.string.sc_channel_down,
                R.drawable.sym_keyboard_double_arrow_down,
                Combo.Media(Consumer.CHANNEL_DOWN)
            ),
            Shortcut("power", R.string.sc_power, R.drawable.sym_power_settings_new, Combo.Media(Consumer.POWER))
        )
    )
)

/** The modifier the app switcher holds: Command on a Mac (Cmd+Tab), Alt elsewhere. */
fun appSwitchModifier(platform: Platform): Int = if (platform == Platform.Mac) GUI else ALT

/**
 * What a multi-finger touchpad gesture does on each platform, following its own trackpad defaults
 * (Windows precision touchpad, macOS trackpad, GNOME). Five fingers do what four do. Three-finger
 * left and right are the live app switcher, handled separately.
 */
fun gestureCombo(platform: Platform, fingers: Int, direction: SwipeDirection): Combo? {
    val n = fingers.coerceAtMost(4)
    return when (platform) {
        Platform.Windows -> when (n to direction) {
            3 to SwipeDirection.Up, 4 to SwipeDirection.Up -> keys(GUI, Usage.TAB)
            3 to SwipeDirection.Down, 4 to SwipeDirection.Down -> keys(GUI, Usage.D)
            4 to SwipeDirection.Left -> keys(CTRL, GUI, Usage.LEFT)
            4 to SwipeDirection.Right -> keys(CTRL, GUI, Usage.RIGHT)
            4 to SwipeDirection.Tap -> keys(GUI, Usage.N)
            else -> null
        }

        Platform.Mac -> when (n to direction) {
            3 to SwipeDirection.Up, 4 to SwipeDirection.Up -> keys(CTRL, Usage.UP)
            3 to SwipeDirection.Down, 4 to SwipeDirection.Down -> keys(CTRL, Usage.DOWN)
            4 to SwipeDirection.Left -> keys(CTRL, Usage.LEFT)
            4 to SwipeDirection.Right -> keys(CTRL, Usage.RIGHT)
            4 to SwipeDirection.Tap -> keys(GUI, Usage.SPACE)
            else -> null
        }

        Platform.Linux -> when (n to direction) {
            3 to SwipeDirection.Up, 4 to SwipeDirection.Up -> keys(GUI)
            3 to SwipeDirection.Down, 4 to SwipeDirection.Down -> keys(GUI, Usage.D)
            4 to SwipeDirection.Left -> keys(GUI, Usage.PAGE_UP)
            4 to SwipeDirection.Right -> keys(GUI, Usage.PAGE_DOWN)
            4 to SwipeDirection.Tap -> keys(GUI, Usage.V)
            else -> null
        }

        Platform.Tv -> when (direction) {
            SwipeDirection.Left -> Combo.Media(Consumer.AC_BACK)
            SwipeDirection.Up -> Combo.Media(Consumer.AC_HOME)
            SwipeDirection.Tap -> Combo.Media(Consumer.MENU)
            else -> null
        }
    }
}
