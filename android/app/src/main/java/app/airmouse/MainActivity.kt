package app.airmouse

import android.Manifest
import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.Sensor
import android.hardware.SensorManager
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.core.content.edit
import app.airmouse.core.MouseButton
import app.airmouse.core.PowerAction
import app.airmouse.core.defaultPort
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Entry point: the single air-mouse screen. */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val sensors = getSystemService(SensorManager::class.java)
        val hasGyroscope =
            sensors.getDefaultSensor(Sensor.TYPE_GYROSCOPE) != null &&
                sensors.getDefaultSensor(Sensor.TYPE_GRAVITY) != null
        // Only public values: the companion's address and public key. No secrets in preferences.
        val prefs = getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val saved =
            ConnectionDetails(
                host = prefs.getString(KEY_HOST, "").orEmpty(),
                port = prefs.getString(KEY_PORT, null) ?: defaultPort().toString(),
                key = prefs.getString(KEY_COMPANION_PUBLIC_KEY, "").orEmpty()
            )
        AirSession.init(this)
        Pro.init(this)
        AirSession.networkAllowed = hasLocalNetworkAccess()
        if (savedInstanceState == null) handleOpen(intent)
        setContent {
            AirMouseTheme {
                val link by AirSession.state.collectAsState()
                val quality by AirSession.quality.collectAsState()
                val paired by AirSession.paired.collectAsState()
                val slowWifi by AirSession.slowWifi.collectAsState()
                val feel by AirSession.feel.collectAsState()
                val bluetooth by AirSession.bluetooth.state.collectAsState()
                val unlock by AirSession.unlock.collectAsState()
                val proAccess by Pro.access.collectAsState()
                val proPrice by Pro.price.collectAsState()
                val proPending by Pro.pending.collectAsState()
                var details by remember { mutableStateOf(saved) }
                var manual by remember { mutableStateOf(false) }
                var pending by remember { mutableStateOf<(() -> Unit)?>(null) }
                val scope = rememberCoroutineScope()
                val permissions =
                    rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
                        // Notifications are optional; local network access is not.
                        AirSession.networkAllowed = hasLocalNetworkAccess()
                        if (AirSession.networkAllowed) {
                            pending?.invoke()
                        } else {
                            AirSession.fail(
                                FailureReason.LocalNetworkDenied
                            )
                        }
                        pending = null
                    }
                val btPermissions =
                    rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
                        if (granted.values.all { it }) pending?.invoke()
                        pending = null
                    }
                val withBluetoothPermissions = { action: () -> Unit ->
                    val missing = missingBluetoothPermissions()
                    if (missing.isEmpty()) {
                        action()
                    } else {
                        pending = action
                        btPermissions.launch(missing.toTypedArray())
                    }
                }
                val withPermissions = { action: () -> Unit ->
                    val missing = missingPermissions()
                    if (missing.isEmpty()) {
                        action()
                    } else {
                        pending = action
                        permissions.launch(missing.toTypedArray())
                    }
                }
                var onboarded by remember { mutableStateOf(prefs.getBoolean(KEY_ONBOARDED, false)) }
                if (!onboarded) {
                    Onboarding(onDone = {
                        prefs.edit { putBoolean(KEY_ONBOARDED, true) }
                        onboarded = true
                    })
                    return@AirMouseTheme
                }
                // A widget or tile asked to unlock: once connected, show the Computer sheet and ask.
                val unlockRequested by AirSession.unlockRequested.collectAsState()
                var computerRequest by remember { mutableIntStateOf(0) }
                LaunchedEffect(unlockRequested, link, bluetooth) {
                    if (!unlockRequested) return@LaunchedEffect
                    if (link == LinkState.Connected && bluetooth !is BtState.Connected) {
                        AirSession.unlockRequested.value = false
                        computerRequest++
                        remoteUnlock()
                    } else {
                        // Never ask out of the blue later: the request lapses if no connection comes.
                        delay(UNLOCK_REQUEST_MS)
                        AirSession.unlockRequested.value = false
                    }
                }
                AirMouseScreen(
                    computerRequest = computerRequest,
                    state =
                        ScreenState(
                            link, hasGyroscope, details, quality, paired, manual, slowWifi, feel, bluetooth, unlock
                        ),
                    onDetailsChange = { details = it },
                    onConnect = {
                        withPermissions {
                            prefs.edit {
                                putString(KEY_HOST, details.host.trim())
                                putString(KEY_PORT, details.port.trim())
                                putString(KEY_COMPANION_PUBLIC_KEY, details.key.trim())
                            }
                            AirSession.connectManually(details)
                        }
                    },
                    onDisconnect = { scope.launch(Dispatchers.IO) { AirSession.disconnect() } },
                    onClutch = { AirSession.clutch = it },
                    onPress = AirSession::press,
                    onRelease = AirSession::release,
                    onScan = {
                        manual = false
                        withPermissions { scanPairingCode() }
                    },
                    onShowManual = { manual = true },
                    onHideManual = { manual = false },
                    onReconnect = { withPermissions { AirSession.reconnect() } },
                    onChoose = { computer -> withPermissions { AirSession.use(computer) } },
                    onWake = { computer -> withPermissions { AirSession.wake(computer) } },
                    onUnlock = ::remoteUnlock,
                    onEnroll = ::enrollRemoteUnlock,
                    actions = sessionActions,
                    onAirMode = { AirSession.airMode = it },
                    onFeel = AirSession::applyFeel,
                    onCalibrate = AirSession::calibrate,
                    onCalibrating = { AirSession.calibrating = it },
                    onBluetooth = {
                        withBluetoothPermissions {
                            AirSession.useBluetooth()
                            requestDiscoverable()
                        }
                    },
                    pro =
                        ProUi(
                            proAccess,
                            proPrice,
                            proPending,
                            onStartTrial = Pro::startTrial,
                            onBuy = { Pro.buy(this@MainActivity) },
                            onRestore = Pro::restore
                        ),
                    onPresenting = { presenting ->
                        AirSession.presenting = presenting
                        if (!presenting) AirSession.setLaser(false)
                    },
                    debugTools = { if (BuildConfig.DEBUG) TraceRecorder() }
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleOpen(intent)
    }

    /**
     * A widget or tile opened the app for [OpenAction] (only possible through this app's private
     * aliases): Unlock reconnects if needed and asks once connected; Wake sends the magic packet.
     */
    private fun handleOpen(intent: Intent?) {
        val action = OpenAction.from(intent?.component?.className) ?: return
        val computer = AirSession.paired.value.lastOrNull() ?: return
        if (!hasLocalNetworkAccess()) return
        when (action) {
            OpenAction.Unlock -> {
                AirSession.unlockRequested.value = true
                val link = AirSession.state.value
                if (link == LinkState.Disconnected || link is LinkState.Failed) AirSession.reconnect()
            }

            OpenAction.Wake -> AirSession.wake(computer)
        }
    }

    override fun onStart() {
        super.onStart()
        AirSession.setVisible(true)
    }

    override fun onStop() {
        AirSession.setVisible(false)
        super.onStop()
    }

    private val sessionActions =
        object : InputActions {
            override fun touch(action: TouchAction) = AirSession.touch(action)

            override fun key(usage: Int, pressed: Boolean) = AirSession.key(usage, pressed)

            override fun text(text: String) = AirSession.typeText(text)

            override fun spotlight(on: Boolean) = AirSession.spotlight(on)

            override fun laser(on: Boolean) = AirSession.setLaser(on)

            override fun recenter() = AirSession.recenter()

            override fun power(action: PowerAction) = AirSession.power(action)

            override fun pointing(holding: Boolean) {
                AirSession.clutch = holding
            }

            override fun consumer(usage: Int) {
                AirSession.consumer(usage, true)
                AirSession.consumer(usage, false)
            }
        }

    /**
     * Volume keys click in Air mode: physical keys give a click with no screen jolt.
     * Down is left click, up is right click. Elsewhere they keep changing the phone's volume.
     */
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        slideKey(keyCode)?.let { usage ->
            if (event.repeatCount == 0) {
                AirSession.key(usage, true)
                AirSession.key(usage, false)
            }
            return true
        }
        val button = volumeButton(keyCode) ?: return super.onKeyDown(keyCode, event)
        if (event.repeatCount == 0) AirSession.press(button, event.eventTime)
        return true
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        if (slideKey(keyCode) != null) return true
        val button = volumeButton(keyCode) ?: return super.onKeyUp(keyCode, event)
        AirSession.release(button)
        return true
    }

    /** On the Present tab with Pro, volume down shows the next slide and volume up the previous. */
    private fun slideKey(keyCode: Int): Int? {
        val presenting = AirSession.presenting && Pro.access.value.unlocked
        if (!presenting || AirSession.state.value != LinkState.Connected) return null
        return when (keyCode) {
            KeyEvent.KEYCODE_VOLUME_DOWN -> Usage.RIGHT
            KeyEvent.KEYCODE_VOLUME_UP -> Usage.LEFT
            else -> null
        }
    }

    private fun volumeButton(keyCode: Int): MouseButton? {
        if (!AirSession.airMode || AirSession.state.value != LinkState.Connected) return null
        return when (keyCode) {
            KeyEvent.KEYCODE_VOLUME_DOWN -> MouseButton.LEFT
            KeyEvent.KEYCODE_VOLUME_UP -> MouseButton.RIGHT
            else -> null
        }
    }

    /** Remote Unlock: ask the computer for a challenge, then a biometric that opens this phone's share. */
    private fun remoteUnlock() {
        AirSession.requestUnlock { cipher ->
            askBiometric(
                this,
                getString(R.string.unlock_prompt_title, AirSession.paired.value.lastOrNull()?.name.orEmpty()),
                getString(R.string.unlock_prompt_subtitle),
                cipher,
                onApproved = AirSession::approveUnlock,
                onCancelled = AirSession::cancelUnlock
            )
        }
    }

    /** Remote Unlock setup: the user agreed (or not) to keep this computer's share behind a biometric. */
    private fun enrollRemoteUnlock(accept: Boolean) {
        val cipher = if (accept && hasStrongBiometric(this)) AirSession.enrollCipher() else null
        if (cipher == null) {
            AirSession.declineEnrollment()
            return
        }
        askBiometric(
            this,
            getString(R.string.unlock_enroll_title),
            getString(R.string.unlock_prompt_subtitle),
            cipher,
            onApproved = AirSession::enroll,
            onCancelled = AirSession::declineEnrollment
        )
    }

    /** Bluetooth runtime permissions (Android 12+): connect to hosts, and become discoverable. */
    private fun missingBluetoothPermissions(): List<String> = if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
        emptyList()
    } else {
        listOf(Manifest.permission.BLUETOOTH_CONNECT, Manifest.permission.BLUETOOTH_ADVERTISE)
            .filter { ContextCompat.checkSelfPermission(this, it) != PackageManager.PERMISSION_GRANTED }
    }

    /** Asks the system to make the phone visible so the computer can pair with it. */
    private fun requestDiscoverable() {
        runCatching {
            startActivity(
                Intent(BluetoothAdapter.ACTION_REQUEST_DISCOVERABLE)
                    .putExtra(BluetoothAdapter.EXTRA_DISCOVERABLE_DURATION, DISCOVERABLE_SECONDS)
            )
        }
    }

    /**
     * Google Play services shows the scanner, so the app never needs the camera permission and
     * only receives the decoded text, which the Rust core then validates.
     */
    private fun scanPairingCode() {
        val options =
            GmsBarcodeScannerOptions
                .Builder()
                .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
                .enableAutoZoom()
                .build()
        GmsBarcodeScanning
            .getClient(this, options)
            .startScan()
            .addOnSuccessListener { barcode -> AirSession.pair(barcode.rawValue.orEmpty()) }
            .addOnFailureListener { AirSession.fail(FailureReason.ScannerUnavailable) }
    }

    private fun hasLocalNetworkAccess() = Build.VERSION.SDK_INT < LOCAL_NETWORK_SDK ||
        ContextCompat.checkSelfPermission(this, LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

    /**
     * Runtime permissions the connection needs that are not granted yet: local network access
     * (Android 17+, required to reach the computer) and notifications (Android 13+, so the user
     * always sees that the phone is controlling a computer).
     */
    private fun missingPermissions(): List<String> = buildList {
        if (Build.VERSION.SDK_INT >= LOCAL_NETWORK_SDK) add(LOCAL_NETWORK)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) add(Manifest.permission.POST_NOTIFICATIONS)
    }.filter { ContextCompat.checkSelfPermission(this, it) != PackageManager.PERMISSION_GRANTED }

    /** Debug builds only, inside Settings: live round-trip percentiles and the trace recorder. */
    @Composable
    private fun TraceRecorder() {
        var recording by remember { mutableStateOf(false) }
        var saved by remember { mutableStateOf<String?>(null) }
        val latency by produceState("") {
            while (true) {
                value = AirSession.debugLatency()
                delay(DEBUG_REFRESH_MS)
            }
        }
        Column(
            Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Text(
                stringResource(R.string.section_diagnostics),
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.primary
            )
            Text(latency, style = MaterialTheme.typography.bodySmall, modifier = Modifier.testTag("debug_latency"))
            OutlinedButton(onClick = {
                if (recording) {
                    val dir = File(filesDir, "traces").apply { mkdirs() }
                    val file = File(dir, "trace-${System.currentTimeMillis()}.csv")
                    file.writeText(AirSession.stopRecording("${Build.MANUFACTURER} ${Build.MODEL}"))
                    saved = "files/traces/${file.name}"
                } else {
                    AirSession.startRecording()
                    saved = null
                }
                recording = !recording
            }, shapes = ButtonDefaults.shapes()) {
                Text(stringResource(if (recording) R.string.trace_stop else R.string.trace_start))
            }
            saved?.let { Text(stringResource(R.string.trace_saved, it), style = MaterialTheme.typography.bodySmall) }
        }
    }

    private companion object {
        const val PREFS = "connection"
        const val KEY_HOST = "host"
        const val KEY_PORT = "port"
        const val KEY_COMPANION_PUBLIC_KEY = "companion_public_key"
        const val KEY_ONBOARDED = "onboarded"

        // A compile-time string; only requested when SDK_INT >= LOCAL_NETWORK_SDK.
        @SuppressLint("InlinedApi")
        const val LOCAL_NETWORK = Manifest.permission.ACCESS_LOCAL_NETWORK
        const val LOCAL_NETWORK_SDK = 37
        const val DISCOVERABLE_SECONDS = 120
        const val DEBUG_REFRESH_MS = 500L
        const val UNLOCK_REQUEST_MS = 60_000L
    }
}
