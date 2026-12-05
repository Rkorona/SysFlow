package io.sysflow.feature.app

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.sysflow.core.root.SysFlowClient
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonPrimitive

class AppViewModel(
    private val client: SysFlowClient,
    private val uadDatabase: UadDatabase,
    private val appOpsEngine: AppOpsEngine,
) : ViewModel() {

    data class UiState(
        val loading: Boolean = true,
        val packages: List<AppSummary> = emptyList(),
        val uadEntries: Map<String, UadEntry> = emptyMap(),
        val cached: Boolean = false,
        val elapsedMs: Long = 0L,
        val truncated: Boolean = false,
        val filter: String = "all",
        val sort: String = "name",
        val detailLoading: Boolean = false,
        val detail: AppDetail? = null,
        val detailUad: UadEntry? = null,
        val appOpsLoading: Boolean = false,
        val appOps: List<AppOpStatus> = emptyList(),
        val busy: Boolean = false,
        val message: String? = null,
        val error: String? = null,
    )

    private val _state = MutableStateFlow(UiState())
    val state = _state.asStateFlow()

    init {
        loadList(refresh = false)
    }

    fun loadList(
        filter: String = _state.value.filter,
        sort: String = _state.value.sort,
        refresh: Boolean = false,
    ) {
        _state.update { it.copy(loading = true, filter = filter, sort = sort, error = null) }
        viewModelScope.launch {
            runCatching {
                appListResult(
                    client.appList(
                        filter = filter,
                        sort = sort,
                        limit = 500,
                        refresh = refresh,
                    ),
                )
            }.onSuccess { result ->
                _state.update {
                    it.copy(
                        loading = false,
                        packages = result.packages,
                        cached = result.cached,
                        elapsedMs = result.elapsedMs,
                        truncated = result.truncated,
                        error = null,
                    )
                }
                val uadMap = uadDatabase.lookupAll(result.packages.map { it.packageName })
                _state.update { it.copy(uadEntries = uadMap) }
            }.onFailure { cause ->
                _state.update {
                    it.copy(loading = false, error = cause.message ?: "无法读取应用清单")
                }
            }
        }
    }

    fun loadDetail(packageName: String) {
        _state.update {
            it.copy(
                detailLoading = true,
                detail = null,
                detailUad = null,
                appOpsLoading = true,
                appOps = emptyList(),
                message = null,
                error = null,
            )
        }
        viewModelScope.launch {
            runCatching { appDetail(client.appGet(packageName)) }
                .onSuccess { detail ->
                    val uad = uadDatabase.lookup(packageName)
                    _state.update {
                        it.copy(detailLoading = false, detail = detail, detailUad = uad)
                    }
                    val user = detail?.user ?: 0
                    val ops = appOpsEngine.queryOps(packageName, user)
                    _state.update { it.copy(appOpsLoading = false, appOps = ops) }
                }
                .onFailure { cause ->
                    _state.update {
                        it.copy(
                            detailLoading = false,
                            appOpsLoading = false,
                            error = cause.message ?: "无法读取应用详情",
                        )
                    }
                }
        }
    }

    fun setAppOp(packageName: String, opCode: String, allow: Boolean, user: Int = 0) {
        viewModelScope.launch {
            _state.update { it.copy(busy = true, message = null, error = null) }
            val ok = appOpsEngine.setOp(packageName, opCode, allow, user)
            val refreshed = appOpsEngine.queryOps(packageName, user)
            _state.update {
                it.copy(
                    busy = false,
                    appOps = refreshed,
                    message = if (ok) "已更新 $opCode 权限" else null,
                    error = if (!ok) "更新 $opCode 失败" else null,
                )
            }
        }
    }

    fun setDisabled(packageName: String, disable: Boolean, force: Boolean = false) {
        runAction(if (disable) "已冻结应用" else "已启用应用") {
            if (disable) client.appDisable(packageName, force) else client.appEnable(packageName)
            updateListRow(packageName) { it.copy(disabled = disable) }
            loadDetail(packageName)
        }
    }

    fun setHidden(packageName: String, hide: Boolean, force: Boolean = false) {
        runAction(if (hide) "已从桌面隐藏" else "已恢复桌面显示") {
            if (hide) client.appHide(packageName, force) else client.appUnhide(packageName)
            loadDetail(packageName)
        }
    }

    fun toggleProtect(packageName: String, protect: Boolean) {
        runAction(if (protect) "已加入保护名单" else "已移出保护名单") {
            if (protect) client.appProtect(packageName) else client.appUnprotect(packageName)
            loadDetail(packageName)
        }
    }

    fun exportApk(packageName: String) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true, message = null, error = null) }
        viewModelScope.launch {
            runCatching { client.appExportApk(packageName) }
                .onSuccess { res ->
                    val dest = res["dest"]?.jsonPrimitive?.contentOrNull ?: "/sdcard/Download/SysFlow/apps"
                    _state.update { it.copy(busy = false, message = "已导出 APK 至 $dest") }
                }
                .onFailure { cause ->
                    _state.update { it.copy(busy = false, error = cause.message ?: "导出失败") }
                }
        }
    }

    fun clearData(packageName: String, force: Boolean = false) {
        runAction("已清除应用数据") {
            client.appClearData(packageName, force)
            loadDetail(packageName)
        }
    }

    fun uninstall(packageName: String, keepData: Boolean = false, force: Boolean = false, onDone: () -> Unit) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true, message = null, error = null) }
        viewModelScope.launch {
            runCatching { client.appUninstall(packageName, keepData, force) }
                .onSuccess {
                    _state.update { state ->
                        state.copy(
                            busy = false,
                            packages = state.packages.filterNot { it.packageName == packageName },
                            message = "已卸载 $packageName",
                        )
                    }
                    onDone()
                }
                .onFailure { cause ->
                    _state.update { it.copy(busy = false, error = cause.message ?: "卸载失败") }
                }
        }
    }

    private fun updateListRow(packageName: String, transform: (AppSummary) -> AppSummary) {
        _state.update { state ->
            state.copy(
                packages = state.packages.map {
                    if (it.packageName == packageName) transform(it) else it
                },
            )
        }
    }

    private fun runAction(successMessage: String, block: suspend () -> Unit) {
        if (_state.value.busy) return
        _state.update { it.copy(busy = true, message = null, error = null) }
        viewModelScope.launch {
            runCatching { block() }
                .onSuccess { _state.update { it.copy(busy = false, message = successMessage) } }
                .onFailure { cause ->
                    _state.update { it.copy(busy = false, error = cause.message ?: "操作失败") }
                }
        }
    }

    fun dismissMessage() {
        _state.update { it.copy(message = null, error = null) }
    }
}
