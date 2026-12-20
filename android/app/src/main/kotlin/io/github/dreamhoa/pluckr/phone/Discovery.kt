package io.github.dreamhoa.pluckr.phone

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import java.net.Inet4Address

/** 找附近的电脑：NSD 找 `_pluckr._tcp`（电脑端用 DnsServiceRegister 宣告）。界面可见时开着，不可见就停。回调都在主线程。 */
class Discovery(context: Context, private val onChange: (List<Found>) -> Unit) {
    data class Found(val name: String, val address: Address)

    private val nsd = context.applicationContext.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val main = Handler(Looper.getMainLooper())
    private val found = linkedMapOf<String, Found>()
    private val queue = ArrayDeque<NsdServiceInfo>()
    private var resolving = false
    private var listener: NsdManager.DiscoveryListener? = null
    /** 第几轮查找：stop 时加一，已经排进主线程的旧一轮回调对不上就丢掉 */
    private var round = 0

    fun start() {
        if (listener != null) return
        // 停着的这段时间收不到「电脑下线」：上次找到的作废，重新找（在线的马上又会出现）
        if (found.isNotEmpty()) {
            found.clear()
            onChange(emptyList())
        }
        val l = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(serviceType: String) {}
            override fun onDiscoveryStopped(serviceType: String) {}
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                main.post { if (listener === this) listener = null }
            }
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onServiceFound(info: NsdServiceInfo) {
                main.post { if (listener === this) { queue.addLast(info); next() } }
            }
            override fun onServiceLost(info: NsdServiceInfo) {
                main.post {
                    if (listener === this && found.remove(info.serviceName) != null) onChange(found.values.toList())
                }
            }
        }
        listener = l
        try {
            nsd.discoverServices("_pluckr._tcp", NsdManager.PROTOCOL_DNS_SD, l)
        } catch (_: Exception) {
            listener = null
        }
    }

    fun stop() {
        val l = listener ?: return
        listener = null
        round++
        queue.clear()
        try { nsd.stopServiceDiscovery(l) } catch (_: Exception) {}
    }

    // resolveService 一次只能做一个，排队
    @Suppress("DEPRECATION")
    private fun next() {
        if (resolving) return
        val info = queue.removeFirstOrNull() ?: return
        resolving = true
        val r = round
        nsd.resolveService(info, object : NsdManager.ResolveListener {
            override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                main.post { resolving = false; next() }
            }
            override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                main.post {
                    resolving = false
                    // 旧一轮的结果不要，但队列里可能已经排着新一轮的，照样接着做
                    val ip = if (Build.VERSION.SDK_INT >= 34) {
                        serviceInfo.hostAddresses.filterIsInstance<Inet4Address>().firstOrNull()
                    } else {
                        serviceInfo.host as? Inet4Address
                    }
                    if (r == round && ip?.hostAddress != null) {
                        found[serviceInfo.serviceName] = Found(serviceInfo.serviceName, Address(ip.hostAddress!!, serviceInfo.port))
                        onChange(found.values.toList())
                    }
                    next()
                }
            }
        })
    }
}
