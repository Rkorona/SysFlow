package io.sysflow.feature.tweaks

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

class SystemTweaksViewModel(
    private val engine: SystemTweaksEngine,
) : ViewModel() {

    data class UiState(
        val loading: Boolean = true,
        val busy: Boolean = false,
        val tweaks: SystemTweaksState = SystemTweaksState(),
        val message: String? = null,
        val error: String? = null,
    )

    private val _state = MutableStateFlow(UiState())
    val state = _state.asStateFlow()

    init {
        refresh()
    }

    fun refresh() {
        viewModelScope.launch {
            _state.update { it.copy(loading = true, error = null) }
            val current = engine.readState()
            _state.update { it.copy(loading = false, tweaks = current) }
        }
    }

    fun setPhantomBypass(enabled: Boolean) = runTweak("Phantom 进程限制") {
        engine.setPhantomBypass(enabled)
    }

    fun setAnimationScale(scale: Float) = runTweak("动画缩放") {
        engine.setAnimationScale(scale)
    }

    fun setBlursDisabled(disabled: Boolean) = runTweak("窗口模糊") {
        engine.setBlursDisabled(disabled)
    }

    fun setAppFreezer(enabled: Boolean) = runTweak("应用缓存冻结") {
        engine.setAppFreezer(enabled)
    }

    fun setAggressiveDoze(enabled: Boolean) = runTweak("激进 Doze") {
        engine.setAggressiveDoze(enabled)
    }

    fun runArtCompile(mode: String = "speed-profile") = runMaintenance("ART 预编译 ($mode)") {
        engine.runArtCompile(mode)
    }

    fun trimCaches() = runMaintenance("系统缓存清理") {
        engine.trimSystemCaches()
    }

    fun dismissMessage() {
        _state.update { it.copy(message = null, error = null) }
    }

    private fun runTweak(label: String, action: suspend () -> Boolean) {
        viewModelScope.launch {
            _state.update { it.copy(busy = true, message = null, error = null) }
            val ok = action()
            val refreshed = engine.readState()
            _state.update {
                it.copy(
                    busy = false,
                    tweaks = refreshed,
                    message = if (ok) "已更新$label" else null,
                    error = if (!ok) "更新$label 失败" else null,
                )
            }
        }
    }

    private fun runMaintenance(label: String, action: suspend () -> Boolean) {
        viewModelScope.launch {
            _state.update { it.copy(busy = true, message = null, error = null) }
            val ok = action()
            _state.update {
                it.copy(
                    busy = false,
                    message = if (ok) "已完成$label" else null,
                    error = if (!ok) "$label 执行失败" else null,
                )
            }
        }
    }
}
