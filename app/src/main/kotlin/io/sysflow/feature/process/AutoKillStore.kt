package io.sysflow.feature.process

import android.content.Context

/**
 * Pure policy & math for screen-off delayed background cleanup and quick-kill actions.
 */
object AutoKillPolicy {
    const val LEVEL_SOFT = "soft"
    const val LEVEL_DEEP = "deep"
    const val LEVEL_KILLER = "killer"

    const val MODE_EXCLUDE = "exclude"
    const val MODE_INCLUDE = "include"

    const val MIN_DELAY_MINUTES = 0
    const val MAX_DELAY_MINUTES = 30

    fun normalizeLevel(value: String?): String = when (value?.lowercase()) {
        LEVEL_SOFT -> LEVEL_SOFT
        LEVEL_KILLER -> LEVEL_KILLER
        else -> LEVEL_DEEP
    }

    fun normalizeMode(value: String?): String = when (value?.lowercase()) {
        MODE_INCLUDE -> MODE_INCLUDE
        else -> MODE_EXCLUDE
    }

    fun clampDelayMinutes(minutes: Int): Int =
        minutes.coerceIn(MIN_DELAY_MINUTES, MAX_DELAY_MINUTES)

    fun remainingDelayMs(startedAtMs: Long, delayMinutes: Int, nowMs: Long): Long {
        val delayMs = clampDelayMinutes(delayMinutes) * 60_000L
        if (startedAtMs <= 0L) return delayMs
        val elapsedMs = (nowMs - startedAtMs).coerceAtLeast(0L)
        return (delayMs - elapsedMs).coerceAtLeast(0L)
    }
}

data class AutoKillConfig(
    val screenOffEnabled: Boolean = false,
    val screenOffDelayMinutes: Int = 0,
    val killLevel: String = AutoKillPolicy.LEVEL_DEEP,
    val selectionMode: String = AutoKillPolicy.MODE_EXCLUDE,
    val filterPackages: Set<String> = emptySet(),
    val includeForeground: Boolean = false,
)

/**
 * Local persistence for screen-off auto-kill and quick-kill defaults (`process_autokill` prefs).
 */
class AutoKillStore(context: Context) {

    private val prefs = context.getSharedPreferences("process_autokill", Context.MODE_PRIVATE)

    fun load(): AutoKillConfig = AutoKillConfig(
        screenOffEnabled = prefs.getBoolean(KEY_SCREEN_OFF_ENABLED, false),
        screenOffDelayMinutes = AutoKillPolicy.clampDelayMinutes(
            prefs.getInt(KEY_SCREEN_OFF_DELAY_MIN, 0),
        ),
        killLevel = AutoKillPolicy.normalizeLevel(prefs.getString(KEY_KILL_LEVEL, null)),
        selectionMode = AutoKillPolicy.normalizeMode(prefs.getString(KEY_SELECTION_MODE, null)),
        filterPackages = prefs.getStringSet(KEY_FILTER_PACKAGES, emptySet())?.toSet()
            ?: emptySet(),
        includeForeground = prefs.getBoolean(KEY_INCLUDE_FOREGROUND, false),
    )

    fun save(config: AutoKillConfig) {
        prefs.edit()
            .putBoolean(KEY_SCREEN_OFF_ENABLED, config.screenOffEnabled)
            .putInt(
                KEY_SCREEN_OFF_DELAY_MIN,
                AutoKillPolicy.clampDelayMinutes(config.screenOffDelayMinutes),
            )
            .putString(KEY_KILL_LEVEL, AutoKillPolicy.normalizeLevel(config.killLevel))
            .putString(KEY_SELECTION_MODE, AutoKillPolicy.normalizeMode(config.selectionMode))
            .putStringSet(KEY_FILTER_PACKAGES, config.filterPackages)
            .putBoolean(KEY_INCLUDE_FOREGROUND, config.includeForeground)
            .apply()
    }

    fun getScreenOffStartTimeMs(): Long = prefs.getLong(KEY_SCREEN_OFF_START_MS, -1L)

    fun setScreenOffStartTimeMs(timestampMs: Long) {
        prefs.edit().putLong(KEY_SCREEN_OFF_START_MS, timestampMs).apply()
    }

    fun clearScreenOffStartTimeMs() {
        prefs.edit().remove(KEY_SCREEN_OFF_START_MS).apply()
    }

    private companion object {
        const val KEY_SCREEN_OFF_ENABLED = "screen_off_enabled"
        const val KEY_SCREEN_OFF_DELAY_MIN = "screen_off_delay_min"
        const val KEY_KILL_LEVEL = "kill_level"
        const val KEY_SELECTION_MODE = "selection_mode"
        const val KEY_FILTER_PACKAGES = "filter_packages"
        const val KEY_INCLUDE_FOREGROUND = "include_foreground"
        const val KEY_SCREEN_OFF_START_MS = "screen_off_start_ms"
    }
}
