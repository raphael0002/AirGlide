package app.airmouse

import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.hypot

/** Mouse buttons the touchpad can press. */
enum class TouchButton { Left, Right, Middle }

/** Direction of a multi-finger swipe; Tap is a multi-finger tap with no travel. */
enum class SwipeDirection { Up, Down, Left, Right, Tap }

/** What a touchpad gesture asks the computer to do. Scroll and zoom are in wheel units (120 = one notch). */
sealed interface TouchAction {
    data class Move(val dx: Float, val dy: Float) : TouchAction

    data class Click(val button: TouchButton) : TouchAction

    data class Press(val button: TouchButton) : TouchAction

    data class Release(val button: TouchButton) : TouchAction

    /** +dy scrolls up, +dx right. */
    data class Scroll(val dx: Float, val dy: Float) : TouchAction

    /** +steps zooms in (Ctrl + wheel up). */
    data class Zoom(val steps: Float) : TouchAction

    /** A one-shot multi-finger gesture: 3-finger up/down, 4- or 5-finger swipe or tap. */
    data class Swipe(val fingers: Int, val direction: SwipeDirection) : TouchAction

    /** Three-finger swipe: Start holds Alt and opens the switcher; Next/Previous move; End releases Alt. */
    enum class AppSwitch : TouchAction { Start, Next, Previous, End }
}

/**
 * Touchpad gesture recogniser, Windows precision touchpad style: one finger moves and taps, two
 * fingers scroll (with inertia), pinch to zoom and tap for a right click, three fingers tap for a
 * middle click, swipe sideways to switch apps or up and down for one-shot gestures, and four or
 * five fingers tap or swipe in any direction. Double-tap and hold drags (with drag lock). Pure
 * logic: feed it pointer events with their times and apply the returned actions.
 */
class TouchpadGestures(private val sensitivity: Float = 1.6f, private val wheelPerPixel: Float = 4f) {
    private data class Finger(var x: Float, var y: Float, val downAt: Long, val startX: Float, val startY: Float)

    private val fingers = linkedMapOf<Int, Finger>()
    private var maxFingers = 0
    private var gestureStart = 0L
    private var moved = false
    private var lastTapUp = Long.MIN_VALUE / 2
    private var dragging = false
    private var dragLocked = false
    private var switching = false
    private var switchTravel = 0f

    /** Centroid travel of a 3+ finger gesture before it commits to a direction. */
    private var multiTravel = 0f to 0f
    private var multiDone = false
    private var spread = 0f
    private var velocity = 0f to 0f
    private var lastMoveAt = 0L
    private var gliding = false

    fun down(id: Int, x: Float, y: Float, t: Long): List<TouchAction> {
        gliding = false
        val out = mutableListOf<TouchAction>()
        if (fingers.isEmpty()) {
            gestureStart = t
            moved = false
            maxFingers = 0
            multiTravel = 0f to 0f
            multiDone = false
            if (!dragLocked && t - lastTapUp < DOUBLE_TAP_MS) {
                dragging = true
                out += TouchAction.Press(TouchButton.Left)
            }
        }
        fingers[id] = Finger(x, y, t, x, y)
        maxFingers = maxOf(maxFingers, fingers.size)
        if (fingers.size == 2) spread = spreadOf()
        return out
    }

    fun move(id: Int, x: Float, y: Float, t: Long): List<TouchAction> {
        val f = fingers[id] ?: return emptyList()
        val dx = x - f.x
        val dy = y - f.y
        if (hypot(x - f.startX, y - f.startY) > TAP_SLOP) moved = true
        f.x = x
        f.y = y
        val out = mutableListOf<TouchAction>()
        when (fingers.size) {
            1 -> if (maxFingers == 1) out += TouchAction.Move(dx * sensitivity, dy * sensitivity)

            2 -> if (maxFingers == 2) {
                val newSpread = spreadOf()
                val pinch = newSpread - spread
                // Natural scrolling, as on Windows precision touchpads: content follows the fingers.
                // Each finger reports separately; halve so a two-finger move counts once.
                val sx = -dx * wheelPerPixel / 2
                val sy = dy * wheelPerPixel / 2
                // One finger moving moves the centroid by half its travel; compare against that.
                if (abs(pinch) > (abs(dx) + abs(dy)) / 2) {
                    out += TouchAction.Zoom(pinch * ZOOM_PER_PIXEL)
                } else {
                    out += TouchAction.Scroll(sx, sy)
                    val dt = (t - lastMoveAt).coerceAtLeast(1)
                    velocity = (sx / dt) to (sy / dt)
                    lastMoveAt = t
                }
                spread = newSpread
            }

            else -> if (fingers.size >= 3) out += multiFinger(dx / fingers.size, dy / fingers.size)
        }
        return out
    }

    /**
     * Three or more fingers: wait for [COMMIT] px of centroid travel, then three fingers moving
     * sideways drive the app switcher; any other swipe fires once, with the most fingers that
     * touched (so a fourth finger landing late still counts).
     */
    private fun multiFinger(dx: Float, dy: Float): List<TouchAction> {
        val out = mutableListOf<TouchAction>()
        if (switching) {
            switchTravel += dx
            while (switchTravel > SWITCH_STEP) {
                switchTravel -= SWITCH_STEP
                out += TouchAction.AppSwitch.Next
            }
            while (switchTravel < -SWITCH_STEP) {
                switchTravel += SWITCH_STEP
                out += TouchAction.AppSwitch.Previous
            }
            return out
        }
        if (multiDone) return out
        multiTravel = (multiTravel.first + dx) to (multiTravel.second + dy)
        val (tx, ty) = multiTravel
        if (hypot(tx, ty) < COMMIT) return out
        val horizontal = abs(tx) > abs(ty)
        if (maxFingers == 3 && horizontal) {
            switching = true
            switchTravel = 0f
            out += TouchAction.AppSwitch.Start
        } else {
            multiDone = true
            val direction =
                when {
                    horizontal && tx > 0 -> SwipeDirection.Right
                    horizontal -> SwipeDirection.Left
                    ty > 0 -> SwipeDirection.Down
                    else -> SwipeDirection.Up
                }
            out += TouchAction.Swipe(maxFingers, direction)
        }
        return out
    }

    fun up(id: Int, t: Long): List<TouchAction> {
        fingers.remove(id) ?: return emptyList()
        if (fingers.isNotEmpty()) return emptyList()
        val out = mutableListOf<TouchAction>()
        val tap = !moved && t - gestureStart < TAP_MS
        when {
            switching -> {
                switching = false
                switchTravel = 0f
                out += TouchAction.AppSwitch.End
            }

            dragging && !moved && !dragLocked && maxFingers == 1 -> {
                // Double tap without moving: a double click.
                dragging = false
                out += TouchAction.Release(TouchButton.Left)
                out += TouchAction.Click(TouchButton.Left)
            }

            dragging && !dragLocked -> dragLocked = true

            // drag lock: stays down until the next tap
            dragLocked && tap -> {
                dragLocked = false
                dragging = false
                out += TouchAction.Release(TouchButton.Left)
            }

            tap && maxFingers == 1 -> {
                out += TouchAction.Click(TouchButton.Left)
                lastTapUp = t
            }

            tap && maxFingers == 2 -> out += TouchAction.Click(TouchButton.Right)

            tap && maxFingers == 3 -> out += TouchAction.Click(TouchButton.Middle)

            tap && maxFingers >= 4 && !multiDone -> out += TouchAction.Swipe(maxFingers, SwipeDirection.Tap)

            maxFingers == 2 && t - lastMoveAt < FLING_WINDOW_MS -> gliding = true
        }
        return out
    }

    /** One inertia step after a two-finger scroll, or null once it has stopped. */
    fun fling(dtMs: Long): TouchAction.Scroll? {
        if (!gliding) return null
        val decay = exp(-dtMs / FLING_TIME_CONSTANT_MS).toFloat()
        velocity = velocity.first * decay to velocity.second * decay
        if (hypot(velocity.first, velocity.second) < FLING_STOP) {
            gliding = false
            return null
        }
        return TouchAction.Scroll(velocity.first * dtMs, velocity.second * dtMs)
    }

    private fun spreadOf(): Float {
        val f = fingers.values.toList()
        return if (f.size < 2) 0f else hypot(f[0].x - f[1].x, f[0].y - f[1].y)
    }

    private companion object {
        const val TAP_MS = 250L
        const val DOUBLE_TAP_MS = 300L
        const val TAP_SLOP = 12f
        const val SWITCH_STEP = 60f
        const val COMMIT = 60f
        const val ZOOM_PER_PIXEL = 2f
        const val FLING_WINDOW_MS = 60L
        const val FLING_TIME_CONSTANT_MS = 325.0
        const val FLING_STOP = 0.05f
    }
}
