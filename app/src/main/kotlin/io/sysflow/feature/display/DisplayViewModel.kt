package io.sysflow.feature.display

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.sysflow.core.root.SysFlowClient
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive

/**
 * State holder for the display page.
 *
 * Two calls cover the page: `display get` (six items, cache-backed) and `display info` (panel geometry
 * and the mode list, which needs a `dumpsys`). The 24 h curve is only pulled when the section is
 * opened, exactly like the battery and memory pages do.
 */
class DisplayViewModel(private val client: SysFlowClient) : ViewModel() {

    data class UiState(
        val loading: Boolean = true,
        val values: DisplayValues = DisplayValues(),
        val panel: PanelInfo? = null,
        val history: List<io.sysflow.core.ui.components.ChartPoint> = emptyList(),
        val historyLoading: Boolean = false,
        val busy: Boolean = false,
        val message: String? = null,
        val error: String? = null,
        /** Slider position while the user drags; null when it follows the device value. */
        val brightnessDraft: Int? = null,
    )

    private val _state = MutableStateFlow(UiState())
    val state = _state.asStateFlow()

    init {
        refresh()
    }

    fun refresh() {
        viewModelScope.launch {
            runCatching {
                val values = displayValues(client.get("display"))
                val panel = runCatching { panelInfo(client.displayInfo()) }.getOrNull()
                values to panel
            }.onSuccess { (values, panel) ->
                _state.update {
                    it.copy(loading = false, values = values, panel = panel, error = null)
                }
            }.onFailure { cause ->
                _state.update {
                    it.copy(loading = false, error = cause.message ?: "无法读取显示状态")
                }
            }
        }
    }

    fun loadHistory() {
        if (_state.value.historyLoading) return
        _state.update { it.copy(historyLoading = true) }
        viewModelScope.launch {
            runCatching { seriesPoints(client.history("display", "24h", "1h"), "brightness_pct") }
                .onSuccess { points -> _state.update { it.copy(history = points, historyLoading = false) } }
                .onFailure { cause ->
                    _state.update {
                        it.copy(historyLoading = false, error = cause.message ?: "无法读取历史")
                    }
                }
        }
    }

    fun draftBrightness(pct: Int) {
        _state.update { it.copy(brightnessDraft = pct) }
    }

    /**
     * Apply the slider position. Called on release, never while dragging: every write is two forks
     * on the device and the slider produces dozens of positions per second.
     */
    fun applyBrightness(pct: Int, keepAuto: Boolean = false) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true, message = null) }
        viewModelScope.launch {
            runCatching { client.displayBrightness(pct, keepAuto) }
                .onSuccess { result ->
                    val applied = result["applied_pct"]?.jsonPrimitive?.contentOrNull
                    val mismatch = result["mismatch"]?.jsonPrimitive?.booleanOrNull == true
                    _state.update {
                        it.copy(
                            busy = false,
                            brightnessDraft = null,
                            message = when {
                                mismatch -> "`系统未接受 $pct%`"
                                applied != null -> "`亮度已设为 $applied%`"
                                else -> "亮度已更新"
                            },
                        )
                    }
                    refresh()
                }
                .onFailure { cause ->
                    _state.update {
                        it.copy(busy = false, error = cause.message ?: "亮度设置失败")
                    }
                }
        }
    }

    fun setAutoBrightness(on: Boolean) = setItem("display.auto_brightness", JsonPrimitive(on))

    fun setScreenTimeout(ms: Long) = setItem("display.screen_timeout_ms", JsonPrimitive(ms))

    fun setPeakRefreshRate(hz: Int) = setItem("display.peak_refresh_rate", JsonPrimitive(hz))

    fun setMinRefreshRate(hz: Int) = setItem("display.min_refresh_rate", JsonPrimitive(hz))

    fun dismissMessage() {
        _state.update { it.copy(message = null, error = null) }
    }

    private fun setItem(id: String, value: JsonPrimitive) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true, message = null) }
        viewModelScope.launch {
            val payload = buildJsonObject { put(id, value) }
            // Never persisted: Android owns these values (the module rejects --persist).
            runCatching { client.set("display", payload, persist = false) }
                .onSuccess { result ->
                    val mismatch = result.mismatch.isNotEmpty()
                    _state.update {
                        it.copy(
                            busy = false,
                            message = if (mismatch) "系统未接受该设置" else null,
                        )
                    }
                    refresh()
                }
                .onFailure { cause ->
                    _state.update {
                        it.copy(busy = false, error = cause.message ?: "写入失败")
                    }
                }
        }
    }
}
