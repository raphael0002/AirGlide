package app.airmouse

import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothHidDevice
import android.bluetooth.BluetoothHidDeviceAppQosSettings
import android.bluetooth.BluetoothHidDeviceAppSdpSettings
import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothProfile
import android.content.Context
import android.os.SystemClock
import java.util.concurrent.Executors
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Where the Bluetooth HID mode stands. */
sealed interface BtState {
    /** This phone's manufacturer did not ship the HID device profile (or Bluetooth is absent). */
    data object Unsupported : BtState

    /** Not started yet, or stopped. */
    data object Off : BtState

    /** Registered as a mouse and keyboard; waiting for a computer or TV to connect. */
    data object Ready : BtState

    data class Connected(val host: String) : BtState
}

/**
 * Bluetooth HID mode: the phone appears to any computer or TV as a standard Bluetooth
 * mouse and keyboard, with no software on the other side. Motion comes from the same core
 * pipeline as Wi-Fi mode; reports are coalesced, so there is never a queue of stale motion.
 *
 * Callers must hold BLUETOOTH_CONNECT (Android 12+) before calling anything here.
 */
@SuppressLint("MissingPermission") // Checked by the caller before every entry point.
class BluetoothHid(context: Context) {
    private val app = context.applicationContext
    private val adapter: BluetoothAdapter? = app.getSystemService(BluetoothManager::class.java)?.adapter
    private val executor = Executors.newSingleThreadExecutor()
    private val mutableState = MutableStateFlow<BtState>(if (adapter == null) BtState.Unsupported else BtState.Off)
    private var hid: BluetoothHidDevice? = null
    private var host: BluetoothDevice? = null

    private val mouse = ByteArray(HidReports.MOUSE_SIZE)
    private val keyboard = ByteArray(HidReports.KEYBOARD_SIZE)
    private val consumer = ByteArray(HidReports.CONSUMER_SIZE)
    private val motion = RelativeMotion()
    private val wheelMotion = RelativeMotion()
    private var pendingX = 0
    private var pendingY = 0
    private var wheelUnitsY = 0
    private var wheelUnitsX = 0
    private var buttons = 0
    private var modifiers = 0
    private val keys = IntArray(6)
    private var lastReport = 0L

    val state: StateFlow<BtState> = mutableState.asStateFlow()

    /** Registers the HID app. Reports [BtState.Unsupported] if the profile is missing. */
    @Synchronized
    fun start() {
        val a = adapter ?: return
        if (hid != null) return
        val asked =
            a.getProfileProxy(
                app,
                object : BluetoothProfile.ServiceListener {
                    override fun onServiceConnected(profile: Int, proxy: BluetoothProfile) {
                        val device = proxy as BluetoothHidDevice
                        hid = device
                        val ok = device.registerApp(SDP, null, QOS, executor, callback)
                        if (!ok) mutableState.value = BtState.Unsupported
                    }

                    override fun onServiceDisconnected(profile: Int) {
                        hid = null
                        mutableState.value = BtState.Off
                    }
                },
                BluetoothProfile.HID_DEVICE
            )
        if (!asked) mutableState.value = BtState.Unsupported
    }

    /** Computers and TVs already paired with this phone, to connect to directly. */
    fun pairedHosts(): List<BluetoothDevice> = adapter?.bondedDevices?.toList().orEmpty()

    @Synchronized
    fun connect(device: BluetoothDevice) {
        hid?.connect(device)
    }

    @Synchronized
    fun stop() {
        host?.let { hid?.disconnect(it) }
        hid?.unregisterApp()
        hid?.let { adapter?.closeProfileProxy(BluetoothProfile.HID_DEVICE, it) }
        hid = null
        host = null
        mutableState.value = BtState.Off
    }

    val isConnected: Boolean get() = host != null

    /** Called on every sensor sample (and touch move) with the core's packed output counters. */
    @Synchronized
    fun onPointer(packed: Long, wheelPacked: Long) {
        val (dx, dy) = motion.delta(packed)
        val (wx, wy) = wheelMotion.delta(wheelPacked)
        pendingX += dx
        pendingY += dy
        wheelUnitsX += wx
        wheelUnitsY += wy
        val now = SystemClock.uptimeMillis()
        if (now - lastReport >= REPORT_INTERVAL_MS) flushMouse(now)
    }

    @Synchronized
    fun button(index: Int, pressed: Boolean) {
        buttons = if (pressed) buttons or (1 shl index) else buttons and (1 shl index).inv()
        flushMouse(SystemClock.uptimeMillis())
    }

    @Synchronized
    fun key(usage: Int, pressed: Boolean) {
        if (usage in Usage.LEFT_CTRL..0xE7) {
            val bit = 1 shl (usage - Usage.LEFT_CTRL)
            modifiers = if (pressed) modifiers or bit else modifiers and bit.inv()
        } else if (pressed) {
            val free = keys.indexOf(0)
            if (free >= 0 && usage !in keys) keys[free] = usage
        } else {
            keys.indices.filter { keys[it] == usage }.forEach { keys[it] = 0 }
        }
        HidReports.keyboard(keyboard, modifiers, keys.filter { it != 0 }.toIntArray())
        send(HidReports.KEYBOARD_ID, keyboard)
    }

    /** Types text with US-layout key presses; characters without a key are skipped. */
    @Synchronized
    fun type(text: String) {
        for (c in text) {
            val stroke = keyFor(c) ?: continue
            if (stroke.shift) key(Usage.LEFT_SHIFT, true)
            key(stroke.usage, true)
            key(stroke.usage, false)
            if (stroke.shift) key(Usage.LEFT_SHIFT, false)
        }
    }

    @Synchronized
    fun consumer(usage: Int, pressed: Boolean) {
        HidReports.consumer(consumer, if (pressed) usage else 0)
        send(HidReports.CONSUMER_ID, consumer)
    }

    private fun flushMouse(now: Long) {
        val notchesY = wheelUnitsY / WHEEL_DELTA
        val notchesX = wheelUnitsX / WHEEL_DELTA
        wheelUnitsY -= notchesY * WHEEL_DELTA
        wheelUnitsX -= notchesX * WHEEL_DELTA
        if (pendingX == 0 && pendingY == 0 && notchesX == 0 && notchesY == 0 && now - lastReport < REPORT_INTERVAL_MS) {
            return
        }
        HidReports.mouse(mouse, buttons, pendingX, pendingY, notchesY, notchesX)
        pendingX = 0
        pendingY = 0
        lastReport = now
        send(HidReports.MOUSE_ID, mouse)
    }

    private fun send(id: Int, report: ByteArray) {
        val device = host ?: return
        hid?.sendReport(device, id, report)
    }

    private val callback =
        object : BluetoothHidDevice.Callback() {
            override fun onAppStatusChanged(pluggedDevice: BluetoothDevice?, registered: Boolean) {
                mutableState.value = if (registered) BtState.Ready else BtState.Off
                if (registered && pluggedDevice != null) hid?.connect(pluggedDevice)
            }

            override fun onConnectionStateChanged(device: BluetoothDevice, state: Int) {
                when (state) {
                    BluetoothProfile.STATE_CONNECTED -> {
                        host = device
                        motion.reset()
                        wheelMotion.reset()
                        mutableState.value = BtState.Connected(device.name ?: device.address)
                    }

                    BluetoothProfile.STATE_DISCONNECTED -> if (device == host) {
                        host = null
                        buttons = 0
                        modifiers = 0
                        keys.fill(0)
                        mutableState.value = BtState.Ready
                    }
                }
            }
        }

    private companion object {
        /** 7.5 ms, the shortest Bluetooth HID polling interval hosts commonly use. */
        const val REPORT_INTERVAL_MS = 7L
        const val WHEEL_DELTA = 120

        val SDP =
            BluetoothHidDeviceAppSdpSettings(
                "AirGlide",
                "AirGlide pointer and keyboard",
                "AirGlide",
                BluetoothHidDevice.SUBCLASS1_COMBO,
                HidReports.DESCRIPTOR
            )

        /** Guaranteed service with low latency (owner's playbook); values as in AOSP's HID samples. */
        val QOS =
            BluetoothHidDeviceAppQosSettings(
                BluetoothHidDeviceAppQosSettings.SERVICE_GUARANTEED,
                800,
                9,
                0,
                11_250,
                BluetoothHidDeviceAppQosSettings.MAX
            )
    }
}
