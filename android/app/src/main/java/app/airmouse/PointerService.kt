package app.airmouse

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Process
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * Foreground service (type `connectedDevice`) that runs while a companion is connected.
 *
 * It owns the sensor loop on a dedicated high-priority thread at the fastest rate the device
 * allows, and the low-latency Wi-Fi lock. Sensors run only while the air-mouse screen is visible.
 */
class PointerService :
    Service(),
    SensorEventListener {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private lateinit var sensors: SensorManager
    private var sensorThread: HandlerThread? = null
    private var sensorHandler: Handler? = null
    private var wifiLock: WifiManager.WifiLock? = null

    override fun onCreate() {
        super.onCreate()
        sensors = getSystemService(SensorManager::class.java)
        ServiceCompat.startForeground(
            this,
            NOTIFICATION_ID,
            notification(),
            if (Build.VERSION.SDK_INT >=
                Build.VERSION_CODES.Q
            ) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
            } else {
                0
            }
        )
        acquireWifiLock()
        scope.launch {
            AirSession.visible.collect { visible ->
                // Back in front: make sure Wi-Fi power save is still off.
                if (visible) wifiLock?.acquire()
            }
        }
        // Sensors only while the app shows and something on screen uses them (battery).
        scope.launch {
            combine(AirSession.visible, AirSession.needsMotion) { visible, needed -> visible && needed }
                .distinctUntilChanged()
                .collect { if (it) startSensors() else stopSensors() }
        }
        scope.launch { AirSession.laser.collect { if (it) startRotation() else stopRotation() } }
        scope.launch {
            AirSession.state.first { it != LinkState.Connected }
            stopSelf()
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_DISCONNECT) {
            scope.launch(Dispatchers.IO) { AirSession.disconnect() }
        }
        return START_NOT_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        stopSensors()
        wifiLock?.release()
        scope.cancel()
        super.onDestroy()
    }

    override fun onSensorChanged(event: SensorEvent) {
        val v = event.values
        when (event.sensor.type) {
            Sensor.TYPE_GYROSCOPE -> AirSession.onGyro(event.timestamp, v[0], v[1], v[2])
            Sensor.TYPE_GRAVITY -> AirSession.onGravity(v[0], v[1], v[2])
            Sensor.TYPE_GAME_ROTATION_VECTOR -> AirSession.onRotation(event.timestamp, v)
        }
    }

    override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) = Unit

    private fun startSensors() {
        if (sensorThread != null) return
        val gyro = sensors.getDefaultSensor(Sensor.TYPE_GYROSCOPE) ?: return
        val gravity = sensors.getDefaultSensor(Sensor.TYPE_GRAVITY) ?: return
        // A per-device fact for diagnostics: the fastest rate this gyroscope can report.
        if (gyro.minDelay > 0) AirSession.gyroMaxHz = 1_000_000 / gyro.minDelay
        val thread = HandlerThread("air-sensors", Process.THREAD_PRIORITY_URGENT_DISPLAY).apply { start() }
        val handler = Handler(thread.looper)
        // SENSOR_DELAY_FASTEST: the sensor's maximum rate; above 200 Hz needs HIGH_SAMPLING_RATE_SENSORS.
        sensors.registerListener(this, gravity, SensorManager.SENSOR_DELAY_FASTEST, handler)
        sensors.registerListener(this, gyro, SensorManager.SENSOR_DELAY_FASTEST, handler)
        sensorThread = thread
        sensorHandler = handler
        if (AirSession.laser.value) startRotation()
    }

    /** Laser pointing: game rotation vector, no magnetometer, so no magnetic interference. */
    private fun startRotation() {
        val handler = sensorHandler ?: return
        val rotation = sensors.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR) ?: return
        sensors.registerListener(this, rotation, SensorManager.SENSOR_DELAY_GAME, handler)
    }

    private fun stopRotation() {
        sensors.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR)?.let { sensors.unregisterListener(this, it) }
    }

    private fun stopSensors() {
        val thread = sensorThread ?: return
        sensors.unregisterListener(this)
        thread.quitSafely()
        sensorThread = null
        sensorHandler = null
    }

    /** Disables Wi-Fi power save while the app is in the foreground with the screen on (Android 10+). */
    private fun acquireWifiLock() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
        val wifi = applicationContext.getSystemService(WifiManager::class.java) ?: return
        wifiLock =
            wifi.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "airmouse:pointer").apply {
                setReferenceCounted(false)
                acquire()
            }
    }

    private fun notification(): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL_ID, getString(R.string.channel_connection), NotificationManager.IMPORTANCE_LOW)
        )
        val open =
            PendingIntent.getActivity(
                this,
                0,
                Intent(this, MainActivity::class.java),
                PendingIntent.FLAG_IMMUTABLE
            )
        val disconnect =
            PendingIntent.getService(
                this,
                1,
                Intent(this, PointerService::class.java).setAction(ACTION_DISCONNECT),
                PendingIntent.FLAG_IMMUTABLE
            )
        return NotificationCompat
            .Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_pointer)
            .setContentTitle(getString(R.string.notification_title))
            .setContentText(getString(R.string.notification_text))
            .setContentIntent(open)
            .addAction(0, getString(R.string.disconnect), disconnect)
            .setOngoing(true)
            .build()
    }

    companion object {
        private const val CHANNEL_ID = "connection"
        private const val NOTIFICATION_ID = 1
        private const val ACTION_DISCONNECT = "app.airmouse.DISCONNECT"

        fun start(context: Context) = context.startForegroundService(Intent(context, PointerService::class.java))
    }
}
