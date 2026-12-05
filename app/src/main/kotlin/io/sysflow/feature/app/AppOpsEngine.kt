package io.sysflow.feature.app

import io.sysflow.core.root.RootExecutor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

enum class AppOpCategory(val title: String) {
    Background("后台与自启"),
    Privacy("隐私与传感器"),
    System("系统交互"),
}

data class AppOpSpec(
    val opCode: String,
    val label: String,
    val description: String,
    val category: AppOpCategory,
)

data class AppOpStatus(
    val spec: AppOpSpec,
    val mode: String,
) {
    val isAllowed: Boolean get() = mode == "allow" || mode == "default"
}

/**
 * Fine-grained AppOps reader/writer over [RootExecutor] (`cmd appops`).
 */
class AppOpsEngine(private val root: RootExecutor) {

    suspend fun queryOps(packageName: String, user: Int = 0): List<AppOpStatus> =
        withContext(Dispatchers.IO) {
            if (!isSafePackage(packageName)) return@withContext emptyList()
            val cmd = buildString {
                for (spec in SPECS) {
                    append("echo \"")
                    append(spec.opCode)
                    append(":$(cmd appops get --user ")
                    append(user)
                    append(' ')
                    append(packageName)
                    append(' ')
                    append(spec.opCode)
                    append(" 2>/dev/null)\"; ")
                }
            }
            val result = runCatching { root.exec(cmd) }.getOrNull() ?: return@withContext emptyList()
            val parsedModes = parseBatchOutput(result.stdout)
            SPECS.mapNotNull { spec ->
                val mode = parsedModes[spec.opCode] ?: return@mapNotNull null
                AppOpStatus(spec = spec, mode = mode)
            }
        }

    suspend fun setOp(
        packageName: String,
        opCode: String,
        allow: Boolean,
        user: Int = 0,
    ): Boolean = withContext(Dispatchers.IO) {
        if (!isSafePackage(packageName)) return@withContext false
        if (SPECS.none { it.opCode == opCode }) return@withContext false
        val targetMode = if (allow) "allow" else "ignore"
        val res = runCatching {
            root.exec("cmd appops set --user $user $packageName $opCode $targetMode")
        }.getOrNull()
        res?.isSuccess == true
    }

    companion object {
        val SPECS: List<AppOpSpec> = listOf(
            AppOpSpec(
                opCode = "RUN_IN_BACKGROUND",
                label = "后台运行",
                description = "限制应用在后台拉起服务、任务与闹钟",
                category = AppOpCategory.Background,
            ),
            AppOpSpec(
                opCode = "RUN_ANY_IN_BACKGROUND",
                label = "任意后台活动",
                description = "Android 8+ 深度后台运行限制",
                category = AppOpCategory.Background,
            ),
            AppOpSpec(
                opCode = "WAKE_LOCK",
                label = "唤醒锁 (WakeLock)",
                description = "禁止应用持有 CPU 唤醒锁导致待机掉电",
                category = AppOpCategory.Background,
            ),
            AppOpSpec(
                opCode = "BOOT_COMPLETED",
                label = "开机自启动",
                description = "禁止接收开机广播自动启动",
                category = AppOpCategory.Background,
            ),
            AppOpSpec(
                opCode = "READ_CLIPBOARD",
                label = "读取剪贴板",
                description = "防止应用后台静默读取剪贴板内容",
                category = AppOpCategory.Privacy,
            ),
            AppOpSpec(
                opCode = "FINE_LOCATION",
                label = "精确位置 (GPS)",
                description = "控制高精度定位权限",
                category = AppOpCategory.Privacy,
            ),
            AppOpSpec(
                opCode = "RECORD_AUDIO",
                label = "麦克风录音",
                description = "控制录音与语音采集权限",
                category = AppOpCategory.Privacy,
            ),
            AppOpSpec(
                opCode = "CAMERA",
                label = "相机访问",
                description = "控制摄像头拍照与录像权限",
                category = AppOpCategory.Privacy,
            ),
            AppOpSpec(
                opCode = "SYSTEM_ALERT_WINDOW",
                label = "悬浮窗",
                description = "禁止在其他应用上层显示悬浮窗口",
                category = AppOpCategory.System,
            ),
            AppOpSpec(
                opCode = "POST_NOTIFICATION",
                label = "发送通知",
                description = "控制通知推送权限 (Android 13+)",
                category = AppOpCategory.System,
            ),
        )

        internal fun isSafePackage(pkg: String): Boolean =
            pkg.isNotEmpty() && pkg.length <= 200 && pkg.contains('.') &&
                pkg.all { it.isLetterOrDigit() || it == '.' || it == '_' }

        internal fun parseBatchOutput(stdout: String): Map<String, String> {
            val out = LinkedHashMap<String, String>()
            for (line in stdout.lines()) {
                val idx = line.indexOf(':')
                if (idx <= 0) continue
                val op = line.substring(0, idx).trim()
                val raw = line.substring(idx + 1).trim()
                if (raw.isEmpty() || raw.contains("No operations", ignoreCase = true)) {
                    out[op] = "default"
                    continue
                }
                val mode = when {
                    raw.contains("ignore", ignoreCase = true) -> "ignore"
                    raw.contains("deny", ignoreCase = true) -> "deny"
                    raw.contains("errored", ignoreCase = true) -> "deny"
                    raw.contains("foreground", ignoreCase = true) -> "foreground"
                    raw.contains("allow", ignoreCase = true) -> "allow"
                    else -> "default"
                }
                out[op] = mode
            }
            return out
        }
    }
}
