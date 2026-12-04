package io.sysflow.feature.network

import io.sysflow.core.ui.components.ChartPoint
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

/**
 * The phase-1 network items, exactly as the module reported them.
 *
 * Every field is nullable because the module omits an item it cannot read instead of inventing a
 * value: a device with `/proc/net/tcp` hidden reports no socket count at all, and one in airplane
 * mode reports `link: "none"` with no default interface.
 */
data class NetworkValues(
    val rxKb: Long? = null,
    val txKb: Long? = null,
    val link: String? = null,
    val defaultIface: String? = null,
    val tcpEstablished: Int? = null,
)

internal fun networkValues(payload: JsonObject): NetworkValues = NetworkValues(
    rxKb = payload["network.rx_kb"]?.jsonPrimitive?.longOrNull,
    txKb = payload["network.tx_kb"]?.jsonPrimitive?.longOrNull,
    link = payload["network.link"]?.jsonPrimitive?.contentOrNull,
    defaultIface = payload["network.default_iface"]?.jsonPrimitive?.contentOrNull,
    tcpEstablished = payload["network.tcp_established"]?.jsonPrimitive?.intOrNull,
)

/** Whether an interface is worth a row: up, addressed, carrying traffic, or the default route. */
internal fun NetworkInterface.isRelevant(defaultIface: String? = null): Boolean =
    up ||
        addresses.isNotEmpty() ||
        (rxKb ?: 0) > 0 ||
        (txKb ?: 0) > 0 ||
        (defaultIface != null && name == defaultIface)

/**
 * `network interfaces` → `egress`: the interface the kernel would send an internet packet out of.
 *
 * The legacy `/proc` tables behind `network.link`/`network.default_iface` are not authoritative on
 * Android once two networks are up (Wi-Fi + cellular), so the verb adds this lookup and the page
 * shows it as 「当前出口」.
 */
data class Egress(val iface: String, val kind: String)

internal fun egressOf(payload: JsonObject): Egress? {
    val value = payload["egress"] as? JsonObject ?: return null
    val iface = value["iface"]?.jsonPrimitive?.contentOrNull ?: return null
    return Egress(
        iface = iface,
        kind = value["kind"]?.jsonPrimitive?.contentOrNull ?: "unknown",
    )
}

/** One interface out of `network interfaces`. */
data class NetworkInterface(
    val name: String,
    val kind: String,
    val up: Boolean,
    val carrier: Boolean? = null,
    val mtu: Int? = null,
    val mac: String? = null,
    val speedMbps: Int? = null,
    val rxKb: Long? = null,
    val txKb: Long? = null,
    val addresses: List<String> = emptyList(),
) {
    /** A short state word for the row badge. */
    val state: String
        get() = when {
            !up -> "未启用"
            carrier == false -> "无载波"
            else -> "已连接"
        }
}

internal fun networkInterfaceList(payload: JsonObject): List<NetworkInterface> =
    (payload["ifaces"] as? JsonArray)
        ?.mapNotNull { element -> (element as? JsonObject)?.toInterface() }
        ?: emptyList()

private fun JsonObject.toInterface(): NetworkInterface? {
    val name = this["name"]?.jsonPrimitive?.contentOrNull ?: return null
    return NetworkInterface(
        name = name,
        kind = this["kind"]?.jsonPrimitive?.contentOrNull ?: "unknown",
        up = this["up"]?.jsonPrimitive?.booleanOrNull == true,
        carrier = this["carrier"]?.jsonPrimitive?.booleanOrNull,
        mtu = this["mtu"]?.jsonPrimitive?.intOrNull,
        mac = this["mac"]?.jsonPrimitive?.contentOrNull,
        speedMbps = this["speed_mbps"]?.jsonPrimitive?.intOrNull,
        rxKb = this["rx_kb"]?.jsonPrimitive?.longOrNull,
        txKb = this["tx_kb"]?.jsonPrimitive?.longOrNull,
        addresses = (this["addresses"] as? JsonArray)
            ?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
            ?: emptyList(),
    )
}

/** The three modes Android's Private DNS understands (protocol §3.29). */
val DNS_MODES: List<String> = listOf("off", "opportunistic", "hostname")

/**
 * `network dns`.
 *
 * `mode` is null when the ROM leaves `private_dns_mode` unset (`settings get` prints the literal
 * `null`) — that is "system default", not "off". `hostname` is reported for `hostname` and
 * `opportunistic` modes, because Android's "Automatic" mode also carries the provider specifier
 * (`mode=opportunistic` + `<provider>.dns.nextdns.io` on the reference device). `off` ignores it.
 */
data class DnsState(
    val mode: String? = null,
    val hostname: String? = null,
    val supportedModes: List<String> = DNS_MODES,
    val mismatch: Boolean = false,
)

internal fun dnsState(payload: JsonObject): DnsState = DnsState(
    mode = payload["mode"]?.jsonPrimitive?.contentOrNull,
    hostname = payload["hostname"]?.jsonPrimitive?.contentOrNull,
    supportedModes = (payload["supported_modes"] as? JsonArray)
        ?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
        ?.takeIf { it.isNotEmpty() }
        ?: DNS_MODES,
    mismatch = payload["mismatch"]?.jsonPrimitive?.booleanOrNull == true,
)

/**
 * `network data-saver`.
 *
 * `enabled` is null when neither backend could be read — "unknown" must not render as off.
 */
data class DataSaverState(
    val enabled: Boolean? = null,
    val source: String? = null,
    val mismatch: Boolean = false,
)

internal fun dataSaverState(payload: JsonObject): DataSaverState = DataSaverState(
    enabled = payload["enabled"]?.jsonPrimitive?.booleanOrNull,
    source = payload["source"]?.jsonPrimitive?.contentOrNull,
    mismatch = payload["mismatch"]?.jsonPrimitive?.booleanOrNull == true,
)

/** Which backend answered, in words a user can act on. */
internal fun dataSaverSourceLabel(source: String?): String = when (source) {
    "cmd netpolicy" -> "系统策略"
    "settings" -> "系统设置（回退）"
    null -> "未知来源"
    else -> source
}

/** Chinese name for a Private DNS mode; unknown values are shown as-is. */
internal fun dnsModeLabel(mode: String?): String = when (mode) {
    "off" -> "关闭"
    "opportunistic" -> "自动（机会式）"
    "hostname" -> "指定主机名"
    null -> "系统默认"
    else -> mode
}

/** `[[ts, value], …]` out of a `history` envelope; null points are skipped. */
internal fun seriesPoints(history: JsonObject, key: String): List<ChartPoint> {
    val series = history["series"] as? JsonObject ?: return emptyList()
    val points = series[key] as? JsonArray ?: return emptyList()
    return points.mapNotNull { point ->
        val pair = point as? JsonArray ?: return@mapNotNull null
        val ts = pair.getOrNull(0)?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
        val value = pair.getOrNull(1)?.jsonPrimitive?.floatOrNull ?: return@mapNotNull null
        ChartPoint(ts, value)
    }
}

/**
 * `kB` as a readable size. The module counts in 1024-byte units (protocol §3.29), so the division
 * here is binary as well - a "kB" on this page means the same thing it means in 储存管理.
 */
internal fun formatKb(kb: Long?): String {
    val value = kb ?: return "—"
    return when {
        value >= 1_048_576 -> String.format("%.1f GB", value / 1_048_576.0)
        value >= 1024 -> String.format("%.1f MB", value / 1024.0)
        else -> "$value KB"
    }
}

/** Chinese name for an interface kind (`wifi`, `mobile`, …). */
internal fun kindLabel(kind: String): String = when (kind) {
    "wifi" -> "Wi-Fi"
    "mobile" -> "移动数据"
    "ethernet" -> "以太网"
    "vpn" -> "VPN"
    "loopback" -> "本地回环"
    else -> "其它"
}

/** One `ESTABLISHED` TCP/TCPv6 row from `network connections`. */
data class NetworkConnection(
    val proto: String,
    val local: String,
    val remote: String,
    val state: String,
    val uid: Int? = null,
    val pkg: String? = null,
    val pid: Int? = null,
)

data class ConnectionsResult(
    val partial: Boolean = false,
    val elapsedMs: Long = 0,
    val limit: Int = 50,
    val totalEstablished: Int = 0,
    val otherSockets: Int = 0,
    val connections: List<NetworkConnection> = emptyList(),
)

internal fun connectionsResult(payload: JsonObject): ConnectionsResult {
    val rows = (payload["connections"] as? JsonArray).orEmpty().mapNotNull { entry ->
        val obj = entry as? JsonObject ?: return@mapNotNull null
        val proto = obj["proto"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
        val local = obj["local"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
        val remote = obj["remote"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
        NetworkConnection(
            proto = proto,
            local = local,
            remote = remote,
            state = obj["state"]?.jsonPrimitive?.contentOrNull ?: "ESTABLISHED",
            uid = obj["uid"]?.jsonPrimitive?.intOrNull,
            pkg = obj["package"]?.jsonPrimitive?.contentOrNull,
            pid = obj["pid"]?.jsonPrimitive?.intOrNull,
        )
    }
    return ConnectionsResult(
        partial = payload["partial"]?.jsonPrimitive?.booleanOrNull == true,
        elapsedMs = payload["elapsed_ms"]?.jsonPrimitive?.longOrNull ?: 0L,
        limit = payload["limit"]?.jsonPrimitive?.intOrNull ?: 50,
        totalEstablished = payload["total_established"]?.jsonPrimitive?.intOrNull ?: rows.size,
        otherSockets = payload["other_sockets"]?.jsonPrimitive?.intOrNull ?: 0,
        connections = rows,
    )
}

internal fun uidLabel(uid: Int?): String = when (uid) {
    null -> "未知 UID"
    0 -> "内核 / root (UID 0)"
    1000 -> "Android 系统 (UID 1000)"
    1001 -> "电话服务 (UID 1001)"
    1010 -> "WLAN (UID 1010)"
    1073 -> "网络服务 (UID 1073)"
    else -> "UID $uid"
}

/** Packages locked in UI to mirror the module's fixed protection gate (`FIXED_DENYLIST`). */
internal val FIREWALL_PROTECTED_PACKAGES = setOf(
    "io.sysflow",
    "android",
    "com.android.systemui",
    "com.android.phone",
    "com.android.server.telecom",
    "com.android.settings",
    "com.android.providers.telephony",
)

data class FirewallStatus(
    val enabled: Boolean = false,
    val backend: String = "iptables",
    val ipv6: Boolean = false,
    val jumpInstalled: Boolean = false,
    val rulesV4: Int = 0,
    val rulesV6: Int = 0,
    val rulesExpected: Int = 0,
    val blockedWifi: Set<String> = emptySet(),
    val blockedMobile: Set<String> = emptySet(),
    val synced: Boolean = true,
)

internal fun firewallStatus(payload: JsonObject): FirewallStatus {
    val rules = payload["rules"] as? JsonObject
    val blocked = payload["blocked"] as? JsonObject
    val wifi = (blocked?.get("wifi") as? JsonArray).orEmpty()
        .mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
        .toSet()
    val mobile = (blocked?.get("mobile") as? JsonArray).orEmpty()
        .mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
        .toSet()
    return FirewallStatus(
        enabled = payload["enabled"]?.jsonPrimitive?.booleanOrNull == true,
        backend = payload["backend"]?.jsonPrimitive?.contentOrNull ?: "iptables",
        ipv6 = payload["ipv6"]?.jsonPrimitive?.booleanOrNull == true,
        jumpInstalled = payload["jump_installed"]?.jsonPrimitive?.booleanOrNull == true,
        rulesV4 = rules?.get("v4")?.jsonPrimitive?.intOrNull ?: 0,
        rulesV6 = rules?.get("v6")?.jsonPrimitive?.intOrNull ?: 0,
        rulesExpected = rules?.get("expected")?.jsonPrimitive?.intOrNull ?: 0,
        blockedWifi = wifi,
        blockedMobile = mobile,
        synced = payload["synced"]?.jsonPrimitive?.booleanOrNull != false,
    )
}
