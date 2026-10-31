package app.airmouse

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import java.util.concurrent.Executor
import java.util.concurrent.Executors

/**
 * Finds AirGlide companions on the local network over mDNS/DNS-SD (`NsdManager`).
 * Each resolved service is reported with its address and key fingerprint; the caller decides
 * whether it is a paired computer.
 */
class Discovery(context: Context) {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val executor: Executor = Executors.newSingleThreadExecutor()
    private var listener: NsdManager.DiscoveryListener? = null

    /** Starts discovery; [onFound] runs on a background thread. Calling again restarts it. */
    fun start(onFound: (DiscoveredService) -> Unit) {
        stop()
        val l =
            object : NsdManager.DiscoveryListener {
                override fun onServiceFound(info: NsdServiceInfo) = resolve(info, onFound)

                override fun onServiceLost(info: NsdServiceInfo) = Unit

                override fun onDiscoveryStarted(serviceType: String) = Unit

                override fun onDiscoveryStopped(serviceType: String) = Unit

                override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) = Unit

                override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = Unit
            }
        listener = l
        runCatching { nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, l) }
    }

    fun stop() {
        listener?.let { runCatching { nsd.stopServiceDiscovery(it) } }
        listener = null
    }

    private fun resolve(info: NsdServiceInfo, onFound: (DiscoveredService) -> Unit) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            val callback =
                object : NsdManager.ServiceInfoCallback {
                    override fun onServiceUpdated(resolved: NsdServiceInfo) {
                        report(resolved, resolved.hostAddresses.mapNotNull { it.hostAddress }, onFound)
                        runCatching { nsd.unregisterServiceInfoCallback(this) }
                    }

                    override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) = Unit

                    override fun onServiceLost() = Unit

                    override fun onServiceInfoCallbackUnregistered() = Unit
                }
            runCatching { nsd.registerServiceInfoCallback(info, executor, callback) }
        } else {
            resolveLegacy(info, onFound)
        }
    }

    // Android 9-13 have only resolveService (deprecated from API 34, where the branch above runs).
    @Suppress("DEPRECATION")
    private fun resolveLegacy(info: NsdServiceInfo, onFound: (DiscoveredService) -> Unit) {
        val listener =
            object : NsdManager.ResolveListener {
                override fun onServiceResolved(resolved: NsdServiceInfo) =
                    report(resolved, listOfNotNull(resolved.host?.hostAddress), onFound)

                override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) = Unit
            }
        runCatching { nsd.resolveService(info, listener) }
    }

    private fun report(info: NsdServiceInfo, hosts: List<String>, onFound: (DiscoveredService) -> Unit) {
        val fingerprint = info.attributes[FINGERPRINT]?.toString(Charsets.US_ASCII) ?: return
        // Prefer IPv4: home routers and the companion's bind address are usually IPv4.
        val host = hosts.firstOrNull { !it.contains(':') } ?: hosts.firstOrNull() ?: return
        onFound(DiscoveredService(fingerprint, host.substringBefore('%'), info.port))
    }

    private companion object {
        const val SERVICE_TYPE = "_airmouse._udp"
        const val FINGERPRINT = "fp"
    }
}
