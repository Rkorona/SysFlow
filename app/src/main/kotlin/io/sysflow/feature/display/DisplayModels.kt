package io.sysflow.feature.display

import io.sysflow.core.ui.components.ChartPoint
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

/**
 * The current value of every display item the device answered.
 *
 * Items the device cannot read are simply absent: on a stock configuration `peak_refresh_rate` and
 * `min_refresh_rate` do not exist at all, and inventing 60/120 for them would show a setting the
 * user never chose.
 */
data class DisplayValues(
    val brightnessPct: Int? = null,
    val currentHz: Int? = null,
    val timeoutMs: Long? = null,
    val autoBrightness: Boolean? = null,
    val peakHz: Int? = null,
    val minHz: Int? = null,
)

internal fun displayValues(payload: JsonObject): DisplayValues = DisplayValues(
    brightnessPct = payload["display.brightness_pct"]?.jsonPrimitive?.intOrNull,
    currentHz = payload["display.current_refresh_rate"]?.jsonPrimitive?.intOrNull,
    timeoutMs = payload["display.screen_timeout_ms"]?.jsonPrimitive?.longOrNull,
    autoBrightness = payload["display.auto_brightness"]?.jsonPrimitive?.booleanOrNull,
    peakHz = payload["display.peak_refresh_rate"]?.jsonPrimitive?.intOrNull,
    minHz = payload["display.min_refresh_rate"]?.jsonPrimitive?.intOrNull,
)

/** Panel geometry and the modes the panel offers, from `display info`. */
data class PanelInfo(
    val width: Int? = null,
    val height: Int? = null,
    val density: Int? = null,
    val rates: List<Int> = emptyList(),
    val frameworkFraction: Float? = null,
    val backlightRaw: Int? = null,
    val backlightMax: Int? = null,
) {
    val resolution: String? get() = if (width != null && height != null) "`$width × $height`" else null
}

internal fun panelInfo(info: JsonObject): PanelInfo {
    val panel = info["panel"] as? JsonObject
    val brightness = info["brightness"] as? JsonObject
    val backlight = info["backlight"] as? JsonObject
    val chosen = backlight?.get("chosen")?.jsonPrimitive?.contentOrNull
    val nodes = (backlight?.get("nodes") as? JsonArray)?.mapNotNull { it as? JsonObject } ?: emptyList()
    val node = nodes.firstOrNull { it["name"]?.jsonPrimitive?.contentOrNull == chosen } ?: nodes.firstOrNull()

    return PanelInfo(
        width = panel?.get("width")?.jsonPrimitive?.intOrNull,
        height = panel?.get("height")?.jsonPrimitive?.intOrNull,
        density = panel?.get("density")?.jsonPrimitive?.intOrNull,
        rates = (panel?.get("rates") as? JsonArray)
            ?.mapNotNull { it.jsonPrimitive.intOrNull }
            ?: emptyList(),
        frameworkFraction = brightness?.get("framework_fraction")?.jsonPrimitive?.floatOrNull,
        backlightRaw = node?.get("raw")?.jsonPrimitive?.intOrNull,
        backlightMax = node?.get("max")?.jsonPrimitive?.intOrNull,
    )
}

/** One `[[ts, value], …]` series out of a `history` envelope. Null points are skipped. */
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
