package io.sysflow.feature.app

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

data class AppSummary(
    val packageName: String,
    val uid: Int,
    val user: Int = 0,
    val versionCode: Long? = null,
    val apkPath: String? = null,
    val apkKb: Long? = null,
    val system: Boolean = false,
    val disabled: Boolean = false,
    val installer: String? = null,
    val autostartCount: Long = 0L,
    val autostartTotal: Long = 0L,
    val autostartLastTsMs: Long? = null,
    val autostartTopType: String? = null,
)

data class AppListResult(
    val cached: Boolean = false,
    val elapsedMs: Long = 0,
    val truncated: Boolean = false,
    val packages: List<AppSummary> = emptyList(),
)

data class AppProtection(
    val protected: Boolean = false,
    val reason: String? = null,
    val needsForce: Boolean = false,
)

data class AppAutostart(
    val count: Long = 0L,
    val totalCount: Long = 0L,
    val lastTsMs: Long? = null,
    val topType: String? = null,
    val byType: Map<String, Long> = emptyMap(),
    val lastComponent: String? = null,
)

data class AppDetail(
    val packageName: String,
    val uid: Int? = null,
    val user: Int = 0,
    val version: String? = null,
    val versionCode: Long? = null,
    val targetSdk: Int? = null,
    val minSdk: Int? = null,
    val installer: String? = null,
    val firstInstall: String? = null,
    val lastUpdate: String? = null,
    val apkPath: String? = null,
    val splits: List<String> = emptyList(),
    val dataDir: String? = null,
    val apkKb: Long? = null,
    val dataKb: Long? = null,
    val system: Boolean = false,
    val disabled: Boolean = false,
    val hidden: Boolean = false,
    val suspended: Boolean = false,
    val stopped: Boolean = false,
    val protection: AppProtection = AppProtection(),
    val autostart: AppAutostart = AppAutostart(),
    val grantedPermissions: List<String> = emptyList(),
    val deniedPermissions: List<String> = emptyList(),
    val requestedPermissions: List<String> = emptyList(),
)

internal fun appListResult(payload: JsonObject): AppListResult {
    val rows = (payload["packages"] as? JsonArray).orEmpty().mapNotNull { entry ->
        val obj = entry as? JsonObject ?: return@mapNotNull null
        val pkg = obj["package"]?.jsonPrimitive?.contentOrNull ?: return@mapNotNull null
        AppSummary(
            packageName = pkg,
            uid = obj["uid"]?.jsonPrimitive?.intOrNull ?: 0,
            user = obj["user"]?.jsonPrimitive?.intOrNull ?: 0,
            versionCode = obj["version_code"]?.jsonPrimitive?.longOrNull,
            apkPath = obj["apk_path"]?.jsonPrimitive?.contentOrNull,
            apkKb = obj["apk_kb"]?.jsonPrimitive?.longOrNull,
            system = obj["system"]?.jsonPrimitive?.booleanOrNull == true,
            disabled = obj["disabled"]?.jsonPrimitive?.booleanOrNull == true,
            installer = obj["installer"]?.jsonPrimitive?.contentOrNull,
            autostartCount = obj["autostart_count"]?.jsonPrimitive?.longOrNull ?: 0L,
            autostartTotal = obj["autostart_total"]?.jsonPrimitive?.longOrNull ?: 0L,
            autostartLastTsMs = obj["autostart_last_ts_ms"]?.jsonPrimitive?.longOrNull,
            autostartTopType = obj["autostart_top_type"]?.jsonPrimitive?.contentOrNull,
        )
    }
    return AppListResult(
        cached = payload["cached"]?.jsonPrimitive?.booleanOrNull == true,
        elapsedMs = payload["elapsed_ms"]?.jsonPrimitive?.longOrNull ?: 0L,
        truncated = payload["truncated"]?.jsonPrimitive?.booleanOrNull == true,
        packages = rows,
    )
}

internal fun appDetail(payload: JsonObject): AppDetail? {
    val pkg = payload["package"]?.jsonPrimitive?.contentOrNull ?: return null
    val protObj = payload["protection"] as? JsonObject
    val autoObj = payload["autostart"] as? JsonObject
    val permsObj = payload["permissions"] as? JsonObject
    fun stringList(arr: JsonArray?): List<String> =
        arr.orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
    val byTypeMap = (autoObj?.get("by_type") as? JsonObject)
        ?.mapNotNull { (k, v) -> v.jsonPrimitive.longOrNull?.let { k to it } }
        ?.toMap()
        .orEmpty()

    return AppDetail(
        packageName = pkg,
        uid = payload["uid"]?.jsonPrimitive?.intOrNull,
        user = payload["user"]?.jsonPrimitive?.intOrNull ?: 0,
        version = payload["version"]?.jsonPrimitive?.contentOrNull,
        versionCode = payload["version_code"]?.jsonPrimitive?.longOrNull,
        targetSdk = payload["target_sdk"]?.jsonPrimitive?.intOrNull,
        minSdk = payload["min_sdk"]?.jsonPrimitive?.intOrNull,
        installer = payload["installer"]?.jsonPrimitive?.contentOrNull,
        firstInstall = payload["first_install"]?.jsonPrimitive?.contentOrNull,
        lastUpdate = payload["last_update"]?.jsonPrimitive?.contentOrNull,
        apkPath = payload["apk_path"]?.jsonPrimitive?.contentOrNull,
        splits = stringList(payload["splits"] as? JsonArray),
        dataDir = payload["data_dir"]?.jsonPrimitive?.contentOrNull,
        apkKb = payload["apk_kb"]?.jsonPrimitive?.longOrNull,
        dataKb = payload["data_kb"]?.jsonPrimitive?.longOrNull,
        system = payload["system"]?.jsonPrimitive?.booleanOrNull == true,
        disabled = payload["disabled"]?.jsonPrimitive?.booleanOrNull == true,
        hidden = payload["hidden"]?.jsonPrimitive?.booleanOrNull == true,
        suspended = payload["suspended"]?.jsonPrimitive?.booleanOrNull == true,
        stopped = payload["stopped"]?.jsonPrimitive?.booleanOrNull == true,
        protection = AppProtection(
            protected = protObj?.get("protected")?.jsonPrimitive?.booleanOrNull == true,
            reason = protObj?.get("reason")?.jsonPrimitive?.contentOrNull,
            needsForce = protObj?.get("needs_force")?.jsonPrimitive?.booleanOrNull == true,
        ),
        autostart = AppAutostart(
            count = autoObj?.get("count")?.jsonPrimitive?.longOrNull ?: 0L,
            totalCount = autoObj?.get("total_count")?.jsonPrimitive?.longOrNull ?: 0L,
            lastTsMs = autoObj?.get("last_ts_ms")?.jsonPrimitive?.longOrNull,
            topType = autoObj?.get("top_type")?.jsonPrimitive?.contentOrNull,
            byType = byTypeMap,
            lastComponent = autoObj?.get("last_component")?.jsonPrimitive?.contentOrNull,
        ),
        grantedPermissions = stringList(permsObj?.get("granted") as? JsonArray),
        deniedPermissions = stringList(permsObj?.get("denied") as? JsonArray),
        requestedPermissions = stringList(permsObj?.get("requested") as? JsonArray),
    )
}

internal fun formatAppSize(kb: Long?): Pair<String, String?> {
    if (kb == null) return "—" to null
    return when {
        kb >= 1_048_576 -> String.format("%.1f", kb / 1_048_576.0) to "GB"
        kb >= 1024 -> String.format("%.1f", kb / 1024.0) to "MB"
        else -> kb.toString() to "KB"
    }
}

internal fun formatAppSizeInline(kb: Long?): String {
    val (v, u) = formatAppSize(kb)
    return if (u != null) "$v $u" else v
}

internal fun autostartTypeLabel(type: String?): String = when (type?.lowercase()) {
    "broadcast" -> "广播"
    "service", "bound-service" -> "服务"
    "content provider" -> "内容提供者"
    "job" -> "定时任务"
    "restart" -> "进程重启"
    null -> "后台拉起"
    else -> type
}

internal fun protectionReasonLabel(reason: String?): String = when (reason) {
    "platform uid" -> "系统核心 UID（不可操作）"
    "system critical package" -> "系统关键组件（不可操作）"
    "user protected" -> "已加入用户保护名单"
    "current launcher" -> "当前默认桌面（需强制确认）"
    "current ime" -> "当前默认输入法（需强制确认）"
    "settings app" -> "系统设置应用（需强制确认）"
    null -> "未受保护"
    else -> reason
}
