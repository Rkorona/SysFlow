package io.sysflow.feature.tweaks

import io.sysflow.core.root.RootExecutor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.util.Locale

data class SystemTweaksState(
    val phantomBypassed: Boolean = false,
    val animationScale: Float = 1.0f,
    val blursDisabled: Boolean = false,
    val appFreezerEnabled: Boolean = true,
    val aggressiveDoze: Boolean = false,
)

/**
 * Root-backed reader/writer for Android framework-level tuning knobs & maintenance verbs.
 */
class SystemTweaksEngine(private val root: RootExecutor) {

    suspend fun readState(): SystemTweaksState = withContext(Dispatchers.IO) {
        val probe = buildString {
            append("echo \"PHANTOM:$(device_config get activity_manager max_phantom_processes 2>/dev/null)\"; ")
            append("echo \"ANIM:$(settings get global window_animation_scale 2>/dev/null)\"; ")
            append("echo \"BLURS:$(settings get global disable_window_blurs 2>/dev/null)\"; ")
            append("echo \"FREEZER:$(settings get global cached_apps_freezer_enabled 2>/dev/null)\"; ")
            append("echo \"DOZE:$(settings get global device_idle_constants 2>/dev/null)\"")
        }
        val res = runCatching { root.exec(probe) }.getOrNull() ?: return@withContext SystemTweaksState()
        parseState(res.stdout)
    }

    suspend fun setPhantomBypass(enabled: Boolean): Boolean = withContext(Dispatchers.IO) {
        val cmd = if (enabled) {
            "device_config put activity_manager max_phantom_processes 2147483647; " +
                "device_config set_sync_disabled_for_tests persistent; " +
                "settings put global settings_enable_monitor_phantom_procs false"
        } else {
            "device_config delete activity_manager max_phantom_processes; " +
                "device_config set_sync_disabled_for_tests none; " +
                "settings delete global settings_enable_monitor_phantom_procs"
        }
        runCatching { root.exec(cmd).isSuccess }.getOrDefault(false)
    }

    suspend fun setAnimationScale(scale: Float): Boolean = withContext(Dispatchers.IO) {
        val clamped = scale.coerceIn(0f, 2f)
        val formatted = String.format(Locale.US, "%.2f", clamped)
        val cmd = "settings put global window_animation_scale $formatted; " +
            "settings put global transition_animation_scale $formatted; " +
            "settings put global animator_duration_scale $formatted"
        runCatching { root.exec(cmd).isSuccess }.getOrDefault(false)
    }

    suspend fun setBlursDisabled(disabled: Boolean): Boolean = withContext(Dispatchers.IO) {
        val value = if (disabled) "1" else "0"
        val cmd = "settings put global disable_window_blurs $value; " +
            "settings put global accessibility_reduce_transparency $value"
        runCatching { root.exec(cmd).isSuccess }.getOrDefault(false)
    }

    suspend fun setAppFreezer(enabled: Boolean): Boolean = withContext(Dispatchers.IO) {
        val value = if (enabled) "enabled" else "disabled"
        runCatching {
            root.exec("settings put global cached_apps_freezer_enabled $value").isSuccess
        }.getOrDefault(false)
    }

    suspend fun setAggressiveDoze(enabled: Boolean): Boolean = withContext(Dispatchers.IO) {
        val cmd = if (enabled) {
            "settings put global device_idle_constants " +
                "\"inactive_to=30000,sensing_to=0,locating_to=0,motion_inactive_to=0,idle_after_inactive_to=30000\""
        } else {
            "settings delete global device_idle_constants"
        }
        runCatching { root.exec(cmd).isSuccess }.getOrDefault(false)
    }

    suspend fun runArtCompile(mode: String = "speed-profile"): Boolean = withContext(Dispatchers.IO) {
        val safeMode = when (mode) {
            "speed" -> "speed"
            else -> "speed-profile"
        }
        runCatching {
            root.exec("cmd package compile -m $safeMode -a", timeoutMs = 120_000L).isSuccess
        }.getOrDefault(false)
    }

    suspend fun trimSystemCaches(): Boolean = withContext(Dispatchers.IO) {
        runCatching {
            root.exec("pm trim-caches 999999999999", timeoutMs = 30_000L).isSuccess
        }.getOrDefault(false)
    }

    companion object {
        internal fun parseState(stdout: String): SystemTweaksState {
            val map = HashMap<String, String>()
            for (line in stdout.lines()) {
                val idx = line.indexOf(':')
                if (idx <= 0) continue
                map[line.substring(0, idx).trim()] = line.substring(idx + 1).trim()
            }
            val phantom = map["PHANTOM"]?.toLongOrNull()?.let { it >= 100_000L } == true
            val anim = map["ANIM"]?.toFloatOrNull()?.coerceIn(0f, 2f) ?: 1.0f
            val blurs = map["BLURS"] == "1"
            val freezerRaw = map["FREEZER"].orEmpty()
            val freezer = freezerRaw != "disabled" && freezerRaw != "0" && freezerRaw != "false"
            val dozeRaw = map["DOZE"].orEmpty()
            val doze = dozeRaw.contains("inactive_to=")
            return SystemTweaksState(
                phantomBypassed = phantom,
                animationScale = anim,
                blursDisabled = blurs,
                appFreezerEnabled = freezer,
                aggressiveDoze = doze,
            )
        }
    }
}
