package app.airmouse

import android.annotation.SuppressLint
import android.content.ComponentName
import android.content.Context
import android.content.SharedPreferences
import android.net.ConnectivityManager
import android.net.wifi.WifiInfo
import android.os.Build
import android.os.SystemClock
import android.service.quicksettings.TileService
import androidx.core.content.edit
import app.airmouse.core.AirLink
import app.airmouse.core.LinkException
import app.airmouse.core.MouseButton
import app.airmouse.core.PowerAction
import app.airmouse.core.UnlockStatus
import app.airmouse.core.keyFingerprint
import app.airmouse.core.parsePairing
import app.airmouse.core.wakeTo
import java.net.Inet4Address
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Process-wide link to the companion, shared by the UI and [PointerService].
 *
 * Pairing happens once, by QR code. After that the phone reconnects on its own whenever the
 * screen is visible: first at the computer's last address, then wherever mDNS finds it.
 * The sensor thread calls [onGyro]/[onGravity]; [AirLink] is internally synchronised.
 */
object AirSession {
    private lateinit var appContext: Context
    private lateinit var link: AirLink
    private lateinit var prefs: SharedPreferences
    private lateinit var discovery: Discovery
    private lateinit var settings: SharedPreferences

    /** Bluetooth HID mode. Holds only the application context, so this is no leak. */
    @SuppressLint("StaticFieldLeak")
    lateinit var bluetooth: BluetoothHid
        private set

    private val mutableState = MutableStateFlow<LinkState>(LinkState.Disconnected)
    private val mutableVisible = MutableStateFlow(false)
    private val mutableQuality = MutableStateFlow<LinkQuality?>(null)
    private val mutablePaired = MutableStateFlow<List<PairedComputer>>(emptyList())
    private val mutableSlowWifi = MutableStateFlow(false)
    private val found = MutableStateFlow<PairedComputer?>(null)
    private val mutableUnlock = MutableStateFlow(RemoteUnlockUi())
    private lateinit var vault: UnlockVault
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val connecting = Mutex()
    private var pairJob: Job? = null
    private var autoJob: Job? = null

    /** False after the user taps Disconnect, until they ask to connect again. */
    @Volatile private var autoConnect = true

    /** False until the runtime permissions the network needs are granted. */
    @Volatile var networkAllowed = false
        set(value) {
            field = value
            maybeAutoConnect()
        }

    /** Connection state for the UI. */
    val state: StateFlow<LinkState> = mutableState.asStateFlow()

    /** Whether the air-mouse screen is visible; sensors and reconnection run only while it is. */
    val visible: StateFlow<Boolean> = mutableVisible.asStateFlow()

    /** Latency for the status row while connected; refreshed four times a second. */
    val quality: StateFlow<LinkQuality?> = mutableQuality.asStateFlow()

    /** True while connected over 2.4 GHz Wi-Fi, where latency spikes are common. */
    val slowWifi: StateFlow<Boolean> = mutableSlowWifi.asStateFlow()

    /** Computers paired with this phone, most recent last. */
    val paired: StateFlow<List<PairedComputer>> = mutablePaired.asStateFlow()

    /** True while the thumb holds the move pad. Read on the sensor thread. */
    @Volatile var clutch = false

    private val mutableAirMode = MutableStateFlow(true)
    private val mutableCalibrating = MutableStateFlow(false)

    /** True while Air mode is on screen: the volume keys then click. */
    var airMode: Boolean
        get() = mutableAirMode.value
        set(value) {
            mutableAirMode.value = value
        }

    /** Settings is measuring the gyro's noise: the sensors run whatever page is showing. */
    var calibrating: Boolean
        get() = mutableCalibrating.value
        set(value) {
            mutableCalibrating.value = value
        }

    /** The Present tab is showing: volume keys turn slides. */
    @Volatile var presenting = false

    private val mutableLaser = MutableStateFlow(false)

    /** Laser pointing is on: [PointerService] also streams the game rotation vector. */
    val laser: StateFlow<Boolean> = mutableLaser.asStateFlow()

    /**
     * Whether anything on screen uses the gyroscope (Air mode, laser pointing, calibration). The
     * sensors and their ~400 packets a second stop otherwise: Keys, Media and Touchpad don't need
     * them, and the link stays alive on a 20 Hz heartbeat (battery).
     */
    val needsMotion =
        combine(mutableAirMode, mutableLaser, mutableCalibrating) { air, laser, cal -> air || laser || cal }

    /** True while input goes to a Bluetooth host instead of the Wi-Fi companion. */
    @Volatile var overBluetooth = false
        private set

    private val mutableFeel = MutableStateFlow(Feel())

    /** Pointer feel and layout preferences. */
    val feel: StateFlow<Feel> = mutableFeel.asStateFlow()

    /** Remote Unlock for the connected computer. */
    val unlock: StateFlow<RemoteUnlockUi> = mutableUnlock.asStateFlow()

    /** A widget or tile asked to unlock: the screen runs it once the computer is connected. */
    val unlockRequested = MutableStateFlow(false)

    /** True once [init] has run in this process. */
    val isInitialized: Boolean get() = ::link.isInitialized

    /** Loads the Keystore-protected identity and the paired list. Safe to call repeatedly. */
    @Synchronized
    fun init(context: Context) {
        if (::link.isInitialized) return
        appContext = context.applicationContext
        val identity = IdentityStore(appContext).load()
        link = AirLink.createWithIdentity(identity)
        identity.fill(0)
        prefs = appContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        mutablePaired.value = decodePaired(prefs.getString(KEY_PAIRED, "").orEmpty())
        discovery = Discovery(appContext)
        vault = UnlockVault(appContext)
        bluetooth = BluetoothHid(appContext)
        settings = appContext.getSharedPreferences(SETTINGS, Context.MODE_PRIVATE)
        val saved =
            Feel(
                snappiness = settings.getFloat(KEY_SNAPPINESS, 0.5f),
                noiseFloorDps = settings.getFloat(KEY_FLOOR, DEFAULT_FLOOR),
                leftHanded = settings.getBoolean(KEY_LEFT_HANDED, false),
                crashReports = settings.getBoolean(KEY_CRASH_REPORTS, false),
                platform =
                    Platform.entries.firstOrNull { it.name == settings.getString(KEY_PLATFORM, null) }
                        ?: Platform.Windows
            )
        applyFeel(saved)
        // Keep the home-screen remote and the tile in step with the connection.
        scope.launch {
            combine(mutableState, mutablePaired) { _, _ -> }.collect {
                RemoteWidget.refresh(appContext)
                ComputerWidget.refresh(appContext)
                for (tile in listOf(AirMouseTile::class.java, UnlockTile::class.java, LockTile::class.java)) {
                    TileService.requestListeningState(appContext, ComponentName(appContext, tile))
                }
            }
        }
        scope.launch {
            bluetooth.state.collect { bt ->
                overBluetooth = bt is BtState.Connected
                if (bt is BtState.Connected) {
                    mutableState.value = LinkState.Connected
                    PointerService.start(appContext)
                } else if (mutableState.value == LinkState.Connected && !link.stats().connected) {
                    mutableState.value = LinkState.Disconnected
                }
            }
        }
    }

    /** Applies and remembers the feel and layout. */
    fun applyFeel(feel: Feel) {
        if (feel.crashReports != mutableFeel.value.crashReports || !::settings.isInitialized) {
            CrashReports.apply(appContext, feel.crashReports)
        }
        mutableFeel.value = feel
        link.setSnappiness(feel.snappiness.toDouble())
        link.setNoiseFloorDps(feel.noiseFloorDps.toDouble())
        if (::settings.isInitialized) {
            settings.edit {
                putFloat(KEY_SNAPPINESS, feel.snappiness)
                putFloat(KEY_FLOOR, feel.noiseFloorDps)
                putBoolean(KEY_LEFT_HANDED, feel.leftHanded)
                putBoolean(KEY_CRASH_REPORTS, feel.crashReports)
                putString(KEY_PLATFORM, feel.platform.name)
            }
        }
    }

    /**
     * Calibration ("lay the phone flat for 2 seconds"): sets the deadzone from the
     * measured gyro noise. Returns the new floor, or null if the phone has not been still.
     */
    fun calibrate(): Float? {
        val noise = link.measuredNoiseDps()
        if (noise < 0) return null
        val floor = (noise * NOISE_TO_FLOOR).toFloat().coerceIn(MIN_FLOOR, MAX_FLOOR)
        applyFeel(mutableFeel.value.copy(noiseFloorDps = floor))
        return floor
    }

    /** Switches to Bluetooth HID mode: no companion needed. */
    fun useBluetooth() {
        autoConnect = false
        autoJob?.cancel()
        discovery.stop()
        link.disconnect()
        bluetooth.start()
    }

    fun touchMove(dx: Float, dy: Float) {
        link.touchMove(dx, dy)
        if (overBluetooth) bluetooth.onPointer(link.pointerCounters(), link.wheelCounters())
    }

    fun scroll(dx: Float, dy: Float) {
        link.scroll(dx, dy)
        if (overBluetooth) bluetooth.onPointer(link.pointerCounters(), link.wheelCounters())
    }

    fun key(usage: Int, pressed: Boolean) =
        if (overBluetooth) bluetooth.key(usage, pressed) else link.key(usage.toUByte(), pressed)

    fun tapKey(usage: Int) {
        key(usage, true)
        key(usage, false)
    }

    fun consumer(usage: Int, pressed: Boolean) = if (overBluetooth) {
        bluetooth.consumer(usage, pressed)
    } else {
        link.consumer(usage.toUShort(), pressed)
    }

    /** Mac zoom: wheel units gathered into Cmd+plus and Cmd+minus presses. */
    private var zoomCarry = 0f

    /**
     * Applies a touchpad gesture with the shortcuts of the platform chosen on the Keys page:
     * zoom is Ctrl+wheel (Cmd+plus/minus on a Mac, which has no injectable pinch), the app
     * switcher holds Alt (Cmd on a Mac), and multi-finger swipes use [gestureCombo].
     */
    fun touch(action: TouchAction) {
        val platform = mutableFeel.value.platform
        val button = { b: TouchButton ->
            when (b) {
                TouchButton.Left -> MouseButton.LEFT
                TouchButton.Right -> MouseButton.RIGHT
                TouchButton.Middle -> MouseButton.MIDDLE
            }
        }
        when (action) {
            is TouchAction.Move -> touchMove(action.dx, action.dy)

            is TouchAction.Scroll -> scroll(action.dx, action.dy)

            is TouchAction.Click -> {
                press(button(action.button), SystemClock.uptimeMillis())
                release(button(action.button))
            }

            is TouchAction.Press -> press(button(action.button), SystemClock.uptimeMillis())

            is TouchAction.Release -> release(button(action.button))

            is TouchAction.Zoom -> if (platform == Platform.Mac) {
                zoomCarry += action.steps
                while (zoomCarry >= WHEEL_NOTCH) {
                    zoomCarry -= WHEEL_NOTCH
                    sendCombo(Combo.Keys(setOf(Usage.LEFT_GUI), Usage.EQUAL))
                }
                while (zoomCarry <= -WHEEL_NOTCH) {
                    zoomCarry += WHEEL_NOTCH
                    sendCombo(Combo.Keys(setOf(Usage.LEFT_GUI), Usage.MINUS))
                }
            } else {
                key(Usage.LEFT_CTRL, true)
                scroll(0f, action.steps)
                key(Usage.LEFT_CTRL, false)
            }

            is TouchAction.Swipe -> gestureCombo(platform, action.fingers, action.direction)?.let(::sendCombo)

            TouchAction.AppSwitch.Start -> {
                key(appSwitchModifier(platform), true)
                tapKey(Usage.TAB)
            }

            TouchAction.AppSwitch.Next -> tapKey(Usage.TAB)

            TouchAction.AppSwitch.Previous -> {
                key(Usage.LEFT_SHIFT, true)
                tapKey(Usage.TAB)
                key(Usage.LEFT_SHIFT, false)
            }

            TouchAction.AppSwitch.End -> key(appSwitchModifier(platform), false)
        }
    }

    /** Presses a shortcut: modifiers around the key, or one consumer key. */
    fun sendCombo(combo: Combo) = combo.send(::key) { usage ->
        consumer(usage, true)
        consumer(usage, false)
    }

    /** Types text. Never logged or stored. */
    fun typeText(text: String) = if (overBluetooth) bluetooth.type(text) else link.typeText(text)

    /** Pairs using the text of a scanned QR code, waiting for the user to allow it on the computer. */
    fun pair(code: String) {
        val info =
            try {
                parsePairing(code)
            } catch (_: LinkException) {
                mutableState.value = LinkState.Failed(FailureReason.InvalidPairingCode)
                return
            }
        val computer =
            PairedComputer(
                info.fingerprint,
                info.keyHex,
                info.name,
                info.host,
                info.port.toInt(),
                info.remoteHost.orEmpty()
            )
        pairJob?.cancel()
        pairJob = scope.launch { pairWith(computer, info.tokenHex) }
    }

    /** Connects with typed details: pairs if a token was entered, otherwise reconnects. */
    fun connectManually(details: ConnectionDetails) {
        val (host, port) = details.address() ?: run {
            mutableState.value = LinkState.Failed(FailureReason.InvalidAddress)
            return
        }
        val key = details.key.trim().lowercase()
        val computer = PairedComputer(keyFingerprint(key), key, host, host, port)
        pairJob?.cancel()
        pairJob = scope.launch {
            if (details.token.isBlank()) {
                mutableState.value = LinkState.Connecting
                if (tryConnect(computer, reportFailure = true)) remember(computer)
            } else {
                pairWith(computer, details.token.trim().lowercase())
            }
        }
    }

    /** The user asked to connect to their paired computer again. */
    fun reconnect() {
        autoConnect = true
        // A tap always starts a fresh search, even if an earlier one is still winding down.
        autoJob?.cancel()
        autoJob = null
        maybeAutoConnect()
    }

    /** Records that the OS refused something the connection needs. */
    fun fail(reason: FailureReason) {
        mutableState.value = LinkState.Failed(reason)
    }

    /** The user ended the session; no automatic reconnection until [reconnect]. */
    fun disconnect() {
        if (::bluetooth.isInitialized) bluetooth.stop()
        autoConnect = false
        autoJob?.cancel()
        pairJob?.cancel()
        discovery.stop()
        link.disconnect()
        clutch = false
        mutableState.value = LinkState.Disconnected
        mutableQuality.value = null
    }

    /** Called by the activity on start/stop; sensors and reconnection pause while hidden. */
    fun setVisible(visible: Boolean) {
        mutableVisible.value = visible
        // Hidden: no heartbeat either, so the radio rests and the computer sees the phone go.
        if (::link.isInitialized) link.setPresent(visible)
        if (visible) {
            maybeAutoConnect()
        } else {
            clutch = false
            autoJob?.cancel()
            discovery.stop()
        }
    }

    private suspend fun pairWith(computer: PairedComputer, tokenHex: String) {
        autoJob?.cancel()
        connecting.withLock {
            mutableState.value = LinkState.WaitingForApproval
            val deadline = SystemClock.elapsedRealtime() + APPROVAL_WAIT_MS
            while (true) {
                currentCoroutineContext().ensureActive()
                try {
                    link.connect(computer.host, computer.port.toUShort(), computer.keyHex, tokenHex)
                    // Cancelled while the handshake ran: don't go live behind the user's back.
                    if (!currentCoroutineContext().isActive) {
                        link.disconnect()
                        return
                    }
                    break
                } catch (_: LinkException.Timeout) {
                    // Unapproved phones get no reply: keep asking until the user answers.
                    if (SystemClock.elapsedRealtime() > deadline) {
                        mutableState.value = LinkState.Failed(FailureReason.ApprovalTimeout)
                        return
                    }
                } catch (e: LinkException) {
                    mutableState.value = LinkState.Failed(e.toFailureReason())
                    return
                }
            }
            remember(computer)
            autoConnect = true
            onConnected()
        }
    }

    /** Tries one address; on success the session is live. */
    private suspend fun tryConnect(computer: PairedComputer, reportFailure: Boolean): Boolean = connecting.withLock {
        if (mutableState.value == LinkState.Connected) return@withLock true
        try {
            link.connect(computer.host, computer.port.toUShort(), computer.keyHex, null)
            // Cancelled while the handshake ran: don't go live behind the user's back.
            if (!currentCoroutineContext().isActive) {
                link.disconnect()
                return@withLock false
            }
            onConnected()
            true
        } catch (e: LinkException) {
            if (reportFailure) mutableState.value = LinkState.Failed(e.toFailureReason())
            false
        }
    }

    private fun maybeAutoConnect() {
        if (!::link.isInitialized || !networkAllowed || !autoConnect || !mutableVisible.value) return
        if (mutableState.value == LinkState.Connected || mutableState.value == LinkState.WaitingForApproval) return
        val computer = mutablePaired.value.lastOrNull() ?: return
        if (autoJob?.isActive == true) return
        found.value = null
        discovery.start { service -> matchDiscovered(mutablePaired.value, service)?.let { found.value = it } }
        autoJob =
            scope.launch {
                while (isActive && mutableState.value != LinkState.Connected) {
                    mutableState.value = LinkState.Searching(computer.name)
                    val last = mutablePaired.value.lastOrNull() ?: computer
                    if (tryConnect(last, reportFailure = false)) break
                    // Away from home: the computer's private-VPN address (option A), if paired with one.
                    val remote = last.viaRemote()
                    if (remote != null && tryConnect(remote, reportFailure = false)) break
                    // Wait for mDNS to report where the computer is now, then try there.
                    val there = withTimeoutOrNull(DISCOVERY_WAIT_MS) { found.first { it != null } }
                    if (there != null && tryConnect(there, reportFailure = false)) {
                        remember(there)
                        break
                    }
                    delay(RETRY_MS)
                }
                discovery.stop()
            }
    }

    private fun onConnected() {
        mutableState.value = LinkState.Connected
        mutableSlowWifi.value = wifiFrequencyMhz()?.let(::isSlowWifiBand) ?: false
        PointerService.start(appContext)
        watchQuality()
    }

    /** Frequency of the active Wi-Fi network (Android 10+); not location-sensitive data. */
    private fun wifiFrequencyMhz(): Int? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return null
        val connectivity = appContext.getSystemService(ConnectivityManager::class.java) ?: return null
        val caps = connectivity.getNetworkCapabilities(connectivity.activeNetwork) ?: return null
        return (caps.transportInfo as? WifiInfo)?.frequency
    }

    /** The user picked one of their paired computers: it becomes the one to connect to. */
    fun use(computer: PairedComputer) {
        val list = upsert(mutablePaired.value, computer)
        mutablePaired.value = list
        prefs.edit { putString(KEY_PAIRED, encodePaired(list)) }
        reconnect()
    }

    private fun remember(computer: PairedComputer) {
        val list = rememberComputer(mutablePaired.value, computer, multiple = Pro.access.value.unlocked)
        mutablePaired.value = list
        prefs.edit { putString(KEY_PAIRED, encodePaired(list)) }
    }

    private fun connectedFingerprint(): String? =
        if (mutableState.value == LinkState.Connected) mutablePaired.value.lastOrNull()?.fingerprint else null

    /** Whether this phone holds a share for the connected computer, and whether one is on offer. */
    private fun refreshUnlock() {
        val fingerprint = connectedFingerprint()
        mutableUnlock.value =
            mutableUnlock.value.copy(
                enrolled = fingerprint != null && vault.has(fingerprint),
                offer = fingerprint != null && link.enrollmentOffer() != null
            )
    }

    /** Remote Unlock setup: a cipher to seal the offered share, once the user approves. */
    fun enrollCipher(): javax.crypto.Cipher? {
        val fingerprint = connectedFingerprint() ?: return null
        if (link.enrollmentOffer() == null) return null
        // Fails without an enrolled biometric or screen lock: then nothing is set up.
        return runCatching { vault.sealingCipher(fingerprint) }.getOrNull()
    }

    /** Seals the offered share with the biometric-approved [cipher] and tells the computer. */
    fun enroll(cipher: javax.crypto.Cipher) {
        val fingerprint = connectedFingerprint() ?: return
        val offer = link.enrollmentOffer() ?: return
        vault.seal(fingerprint, cipher, offer.share)
        runCatching { link.ackEnrollment(offer.enrollment) }
        refreshUnlock()
    }

    /** The user declined to set Remote Unlock up: stop asking while this offer stands. */
    fun declineEnrollment() {
        mutableUnlock.value = mutableUnlock.value.copy(offer = false)
    }

    /**
     * Asks the computer for a challenge; [onChallenge] gets the cipher that opens this phone's
     * share once the user approves with a biometric. A refusal (not set up, turned off) ends up
     * in [unlock] instead.
     */
    fun requestUnlock(onChallenge: (javax.crypto.Cipher) -> Unit) {
        val fingerprint = connectedFingerprint() ?: return
        val cipher = vault.openingCipher(fingerprint)
        if (cipher == null) {
            // A new fingerprint or face was enrolled: the share is gone; set up again.
            mutableUnlock.value = RemoteUnlockUi(enrolled = false, status = UnlockStatus.UNAVAILABLE)
            return
        }
        mutableUnlock.value = mutableUnlock.value.copy(busy = true, status = null)
        scope.launch {
            link.requestUnlock()
            val answered = withTimeoutOrNull(UNLOCK_WAIT_MS) {
                var waited = 0L
                while (link.unlockChallenge() == null && link.unlockResult() == null) {
                    delay(UNLOCK_POLL_MS)
                    waited += UNLOCK_POLL_MS
                    // A datagram can be lost on Wi-Fi: ask again; the computer repeats its challenge.
                    if (waited % UNLOCK_REPEAT_MS == 0L) link.repeatUnlockRequest()
                }
            }
            val result = link.unlockResult()
            when {
                answered == null -> finishUnlock(UnlockStatus.UNAVAILABLE)
                result != null -> finishUnlock(result)
                else -> withContext(Dispatchers.Main) { onChallenge(cipher) }
            }
        }
    }

    /** The user approved: open the share, send it for the live challenge, wipe it, wait. */
    fun approveUnlock(cipher: javax.crypto.Cipher) {
        val fingerprint = connectedFingerprint()
        val nonce = link.unlockChallenge()
        val share = fingerprint?.let { runCatching { vault.open(it, cipher) }.getOrNull() }
        if (nonce == null || share == null) {
            finishUnlock(UnlockStatus.STALE)
            return
        }
        try {
            link.approveUnlock(nonce, share)
        } finally {
            share.fill(0)
        }
        scope.launch {
            withTimeoutOrNull(UNLOCK_WAIT_MS) { while (link.unlockResult() == null) delay(UNLOCK_POLL_MS) }
            finishUnlock(link.unlockResult() ?: UnlockStatus.UNAVAILABLE)
        }
    }

    /** The user cancelled the biometric prompt. */
    fun cancelUnlock() = finishUnlock(null)

    private fun finishUnlock(status: UnlockStatus?) {
        mutableUnlock.value = mutableUnlock.value.copy(busy = false, status = status)
    }

    /** Stores the connected computer's Wake-on-LAN card once its companion has said which. */
    private fun rememberWakeAddress() {
        val mac = link.companionMac() ?: return
        val current = mutablePaired.value.lastOrNull() ?: return
        if (current.mac != mac) remember(current.copy(mac = mac))
    }

    /**
     * Wakes [computer] from sleep (Wake-on-LAN) and starts looking for it: the magic packet goes to
     * the limited broadcast and this Wi-Fi's subnet broadcast. Nothing answers it, so success shows
     * only when the computer's companion comes back.
     */
    fun wake(computer: PairedComputer) {
        if (computer.mac.isEmpty()) return
        scope.launch {
            val sent = runCatching { wakeTo(computer.mac, wakeTargets()) }.isSuccess
            if (!sent) {
                mutableState.value = LinkState.Failed(FailureReason.Unreachable)
                return@launch
            }
            use(computer)
        }
    }

    /** Where magic packets go: every IPv4 subnet broadcast of the active network, plus 255.255.255.255. */
    private fun wakeTargets(): List<String> {
        val connectivity = appContext.getSystemService(ConnectivityManager::class.java)
        val addresses = connectivity?.getLinkProperties(connectivity.activeNetwork)?.linkAddresses.orEmpty()
        val subnets = addresses.mapNotNull { a ->
            (a.address as? Inet4Address)?.let { subnetBroadcast(it.address, a.prefixLength) }
        }
        // Port 9 ("discard") by convention; network cards ignore the port.
        return (subnets + "255.255.255.255").distinct().map { "$it:9" }
    }

    /** Refreshes the latency readout, and reconnects silently when the computer stops answering. */
    private fun watchQuality() {
        scope.launch {
            while (isActive && mutableState.value == LinkState.Connected) {
                val s = link.stats()
                mutableQuality.value = linkQuality(s.rttP95Us.toInt(), s.msSinceEcho.toInt(), s.rttSamples.toInt())
                rememberWakeAddress()
                refreshUnlock()
                if (s.msSinceEcho.toInt() > LOST_AFTER_MS && autoConnect) {
                    link.disconnect()
                    mutableQuality.value = null
                    mutableState.value = LinkState.Disconnected
                    maybeAutoConnect()
                    return@launch
                }
                delay(QUALITY_REFRESH_MS)
            }
        }
    }

    fun onGravity(x: Float, y: Float, z: Float) = link.onGravity(x, y, z)

    /** Laser pointing on or off (Wi-Fi only: recentering needs the companion). */
    fun setLaser(on: Boolean) {
        if (mutableLaser.value == on) return
        clutch = false
        link.setLaserMode(on)
        mutableLaser.value = on
    }

    fun recenter() = link.recenter()

    fun spotlight(on: Boolean) = link.spotlight(on)

    fun power(action: PowerAction) = link.power(action)

    /** One game rotation vector sample (`values`: x, y, z and, from API 18, w). */
    fun onRotation(timestampNs: Long, v: FloatArray) {
        val w = if (v.size >
            3
        ) {
            v[3]
        } else {
            kotlin.math.sqrt((1f - v[0] * v[0] - v[1] * v[1] - v[2] * v[2]).coerceAtLeast(0f))
        }
        link.onRotationVector(timestampNs, v[0], v[1], v[2], w, clutch)
    }

    fun onGyro(timestampNs: Long, x: Float, y: Float, z: Float) {
        link.onGyro(timestampNs, x, y, z, clutch)
        if (overBluetooth) bluetooth.onPointer(link.pointerCounters(), link.wheelCounters())
    }

    /** A click zone was touched at [eventUptimeMs] (touch clock). */
    fun press(button: MouseButton, eventUptimeMs: Long) {
        link.press(
            button,
            touchToSensorNanos(eventUptimeMs, SystemClock.elapsedRealtimeNanos(), SystemClock.uptimeMillis())
        )
        if (overBluetooth) {
            bluetooth.onPointer(link.pointerCounters(), link.wheelCounters())
            bluetooth.button(button.ordinal, true)
        }
    }

    fun release(button: MouseButton) {
        link.release(button)
        if (overBluetooth) bluetooth.button(button.ordinal, false)
    }

    /** Debug builds: round-trip percentiles for comparing against a network baseline. */
    fun debugLatency(): String {
        val s = link.stats()
        return "n=${s.rttSamples} p50=${formatRttMs(s.rttP50Us)} p95=${formatRttMs(s.rttP95Us)} " +
            "p99=${formatRttMs(s.rttP99Us)} ms · gyro max $gyroMaxHz Hz"
    }

    /** The gyroscope's fastest rate on this phone (0 until sensors start), for diagnostics. */
    @Volatile
    var gyroMaxHz = 0

    /** Debug builds: start capturing raw sensor samples for golden-trace tests. */
    fun startRecording() = link.startRecording(MAX_RECORDED_SAMPLES)

    /** Debug builds: stop capturing and return the CSV trace. */
    fun stopRecording(device: String): String = link.stopRecording(device)

    private const val SETTINGS = "settings"
    private const val KEY_SNAPPINESS = "snappiness"
    private const val KEY_FLOOR = "noise_floor_dps"
    private const val KEY_LEFT_HANDED = "left_handed"
    private const val KEY_CRASH_REPORTS = "crash_reports"
    private const val KEY_PLATFORM = "platform"
    private const val DEFAULT_FLOOR = 0.3f
    private const val MIN_FLOOR = 0.1f
    private const val MAX_FLOOR = 0.6f
    private const val NOISE_TO_FLOOR = 2.0
    private const val WHEEL_NOTCH = 120f
    private const val PREFS = "connection"
    private const val KEY_PAIRED = "paired_computers"
    private const val MAX_RECORDED_SAMPLES = 200_000u
    private const val QUALITY_REFRESH_MS = 250L
    private const val UNLOCK_WAIT_MS = 5_000L
    private const val UNLOCK_POLL_MS = 20L
    private const val UNLOCK_REPEAT_MS = 300L
    private const val APPROVAL_WAIT_MS = 60_000L
    private const val DISCOVERY_WAIT_MS = 3_000L
    private const val RETRY_MS = 2_000L
    private const val LOST_AFTER_MS = 3_000
}

/** How the pointer feels and where the click zones sit. */
data class Feel(
    /** 0 = steadiest, 1 = snappiest. */
    val snappiness: Float = 0.5f,
    /** Soft-deadzone floor in deg/s, set by calibration. */
    val noiseFloorDps: Float = 0.3f,
    val leftHanded: Boolean = false,
    /** The user opted in to crash reports ([CrashReports]). */
    val crashReports: Boolean = false,
    /** What the phone controls, for the shortcuts on the Keys page. */
    val platform: Platform = Platform.Windows
)
