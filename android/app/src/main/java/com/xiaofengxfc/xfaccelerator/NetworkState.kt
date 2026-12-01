package com.xiaofengxfc.xfaccelerator

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import org.json.JSONObject

/**
 * 网络类型：WebView 里的 navigator.connection 在 Android 上给不出真实链路类型
 * （VPN 打开时常常只剩 effectiveType="4g" 这种网络质量），界面就把「移动网络」显示成「4G」。
 * 这里用 ConnectivityManager 取真实类型：VPN 网络本身不算，要找它底下的物理链路。
 */
object NetworkState {
    fun detect(context: Context): JSONObject {
        val manager = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            ?: return JSONObject().put("type", "unknown")
        val networks = try { manager.allNetworks } catch (_: Exception) { emptyArray() }
        var bestType: String? = null
        var bestScore = -1
        for (network in networks) {
            val caps = try { manager.getNetworkCapabilities(network) } catch (_: Exception) { null } ?: continue
            val type = typeOf(caps) ?: continue
            // 有网优先，能通外网（validated）最优先；Wi-Fi/有线之间优先 Wi-Fi。
            var score = 0
            if (caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)) score += 2
            if (caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)) score += 4
            if (type == "wifi" || type == "ethernet") score += 1
            if (score > bestScore) {
                bestScore = score
                bestType = type
            }
        }
        // 至少要能上网才拿来当当前网络：Wi-Fi 连着但没有外网时该显示蜂窝。
        if (bestType != null && bestScore >= 2) return JSONObject().put("type", bestType)
        // 兜底：看默认网络（VPN 打开时它本身是 VPN，拿不到物理类型就报未知）。
        val active = try { manager.activeNetwork } catch (_: Exception) { null }
        val caps = active?.let { try { manager.getNetworkCapabilities(it) } catch (_: Exception) { null } }
        val direct = caps?.let { typeOf(it) }
        if (direct != null) return JSONObject().put("type", direct)
        return JSONObject().put("type", if (networks.isEmpty()) "none" else "unknown")
    }

    private fun typeOf(caps: NetworkCapabilities): String? {
        return when {
            caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
            caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
            caps.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH) -> "bluetooth"
            else -> null
        }
    }
}
