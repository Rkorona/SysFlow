package io.sysflow.feature.network

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.sysflow.core.root.SysFlowClient
import io.sysflow.core.ui.components.ChartPoint
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * State holder for the network page.
 *
 * Two calls cover it: `network get` (five snapshot items, three small file reads on the device) and
 * `network interfaces` (one `ip` fork). The 24 h curve is pulled once when the section opens, like
 * the battery, memory and display pages do.
 *
 * Nothing here writes: phase 1 of the module is read-only, so there is no busy flag and no apply
 * path to guard.
 */
class NetworkViewModel(private val client: SysFlowClient) : ViewModel() {

    data class UiState(
        val loading: Boolean = true,
        val values: NetworkValues = NetworkValues(),
        val interfaces: List<NetworkInterface> = emptyList(),
        val interfacesMs: Long? = null,
        /** Where traffic really leaves; null when the verb could not run `ip route get`. */
        val egress: Egress? = null,
        val rx: List<ChartPoint> = emptyList(),
        val tx: List<ChartPoint> = emptyList(),
        val historyLoading: Boolean = false,
        /** Null when the verb is unavailable (no `settings` binary), which hides the DNS card. */
        val dns: DnsState? = null,
        val dnsBusy: Boolean = false,
        /** Null when neither Data Saver backend exists, which hides the switch. */
        val dataSaver: DataSaverState? = null,
        val dataSaverBusy: Boolean = false,
        val connectionsLoading: Boolean = false,
        val connections: ConnectionsResult? = null,
        val connectionsError: String? = null,
        val firewall: FirewallStatus? = null,
        val firewallBusy: Boolean = false,
        val firewallError: String? = null,
        val error: String? = null,
    )

    private val _state = MutableStateFlow(UiState())
    val state = _state.asStateFlow()

    init {
        refresh()
    }

    fun refresh() {
        viewModelScope.launch {
            runCatching {
                val values = networkValues(client.get("network"))
                // The interface list is its own verb (one fork for the addresses). A failure there
                // must not blank the page: the items above still describe the device.
                val interfaces = runCatching { client.networkInterfaces() }.getOrNull()
                // Private DNS is a verb with its own cache; no `settings` on the ROM means no card.
                val dns = runCatching { dnsState(client.networkDns()) }.getOrNull()
                val dataSaver = runCatching { dataSaverState(client.networkDataSaver()) }.getOrNull()
                val firewall = runCatching { firewallStatus(client.networkFirewallStatus()) }.getOrNull()
                NetworkRefresh(
                    values = values,
                    interfaces = interfaces,
                    interfacesMs = interfaces?.get("elapsed_ms")?.toString(),
                    egress = interfaces?.let(::egressOf),
                    dns = dns,
                    dataSaver = dataSaver,
                    firewall = firewall,
                )
            }.onSuccess { refreshed ->
                _state.update {
                    it.copy(
                        loading = false,
                        values = refreshed.values,
                        interfaces = refreshed.interfaces?.let(::networkInterfaceList) ?: it.interfaces,
                        interfacesMs = refreshed.interfacesMs?.toLongOrNull() ?: it.interfacesMs,
                        egress = refreshed.egress ?: it.egress,
                        dns = refreshed.dns ?: it.dns,
                        dataSaver = refreshed.dataSaver ?: it.dataSaver,
                        firewall = refreshed.firewall ?: it.firewall,
                        error = null,
                    )
                }
            }.onFailure { cause ->
                _state.update {
                    it.copy(loading = false, error = cause.message ?: "无法读取网络状态")
                }
            }
        }
    }

    fun loadHistory() {
        if (_state.value.historyLoading) return
        _state.update { it.copy(historyLoading = true) }
        viewModelScope.launch {
            runCatching {
                // The series are the traffic moved *during* each 5 min interval, so an hourly step
                // sums two of them; the label on the chart says so.
                val history = client.history("network", "24h", "1h")
                seriesPoints(history, "rx_kb") to seriesPoints(history, "tx_kb")
            }.onSuccess { (rx, tx) ->
                _state.update { it.copy(rx = rx, tx = tx, historyLoading = false) }
            }.onFailure { cause ->
                _state.update {
                    it.copy(historyLoading = false, error = cause.message ?: "无法读取历史")
                }
            }
        }
    }

    /**
     * Write Private DNS. `hostname` is only sent with mode `hostname`; the module validates it and
     * rolls the specifier back if the mode write fails, so the page does not need a pre-check.
     */
    fun saveDns(mode: String, hostname: String? = null) {
        if (_state.value.dnsBusy) return
        _state.update { it.copy(dnsBusy = true, error = null) }
        viewModelScope.launch {
            runCatching { dnsState(client.networkDnsSet(mode, hostname)) }
                .onSuccess { applied ->
                    _state.update {
                        it.copy(
                            dnsBusy = false,
                            dns = (it.dns ?: applied).copy(
                                mode = applied.mode,
                                hostname = applied.hostname,
                                mismatch = applied.mismatch,
                            ),
                        )
                    }
                }
                .onFailure { cause ->
                    _state.update {
                        it.copy(dnsBusy = false, error = cause.message ?: "私有 DNS 设置失败")
                    }
                }
        }
    }

    /**
     * Flip Data Saver. The switch only reflects the module's answer: a ROM that ignored the write
     * comes back with `mismatch: true` and the old value.
     */
    fun setDataSaver(on: Boolean) {
        if (_state.value.dataSaverBusy) return
        _state.update { it.copy(dataSaverBusy = true, error = null) }
        viewModelScope.launch {
            runCatching { dataSaverState(client.networkDataSaverSet(on)) }
                .onSuccess { applied ->
                    _state.update {
                        it.copy(
                            dataSaverBusy = false,
                            dataSaver = (it.dataSaver ?: applied).copy(
                                enabled = applied.enabled,
                                source = applied.source,
                                mismatch = applied.mismatch,
                            ),
                        )
                    }
                }
                .onFailure { cause ->
                    _state.update {
                        it.copy(dataSaverBusy = false, error = cause.message ?: "Data Saver 设置失败")
                    }
                }
        }
    }

    fun loadConnections(limit: Int = 50) {
        if (_state.value.connectionsLoading) return
        _state.update { it.copy(connectionsLoading = true, connectionsError = null) }
        viewModelScope.launch {
            runCatching { connectionsResult(client.networkConnections(limit = limit)) }
                .onSuccess { result ->
                    _state.update {
                        it.copy(
                            connectionsLoading = false,
                            connections = result,
                            connectionsError = null,
                        )
                    }
                }
                .onFailure { cause ->
                    _state.update {
                        it.copy(
                            connectionsLoading = false,
                            connectionsError = cause.message ?: "无法读取活动连接",
                        )
                    }
                }
        }
    }

    fun loadFirewall() {
        viewModelScope.launch {
            runCatching { firewallStatus(client.networkFirewallStatus()) }
                .onSuccess { status ->
                    _state.update { it.copy(firewall = status, firewallError = null) }
                }
                .onFailure { cause ->
                    _state.update {
                        it.copy(firewallError = cause.message ?: "无法读取防火墙状态")
                    }
                }
        }
    }

    fun setFirewallEnabled(enabled: Boolean) {
        if (_state.value.firewallBusy) return
        _state.update { it.copy(firewallBusy = true, firewallError = null) }
        viewModelScope.launch {
            runCatching {
                val payload = buildJsonObject { put("network.firewall.enabled", enabled) }
                client.set("network", payload, persist = true)
                firewallStatus(client.networkFirewallStatus())
            }.onSuccess { status ->
                _state.update { it.copy(firewallBusy = false, firewall = status) }
            }.onFailure { cause ->
                _state.update {
                    it.copy(firewallBusy = false, firewallError = cause.message ?: "防火墙开关失败")
                }
            }
        }
    }

    fun toggleFirewallRule(pkg: String, wifi: Boolean? = null, mobile: Boolean? = null) {
        if (_state.value.firewallBusy) return
        val currentEnabled = _state.value.firewall?.enabled == true
        _state.update { it.copy(firewallBusy = true, firewallError = null) }
        viewModelScope.launch {
            runCatching {
                val payload = buildJsonObject {
                    if (!currentEnabled && (wifi == true || mobile == true)) {
                        put("network.firewall.enabled", true)
                    }
                    if (wifi != null) {
                        put("network.firewall.block_wifi", buildJsonObject { put(pkg, wifi) })
                    }
                    if (mobile != null) {
                        put("network.firewall.block_mobile", buildJsonObject { put(pkg, mobile) })
                    }
                }
                client.set("network", payload, persist = true)
                firewallStatus(client.networkFirewallStatus())
            }.onSuccess { status ->
                _state.update { it.copy(firewallBusy = false, firewall = status) }
            }.onFailure { cause ->
                _state.update {
                    it.copy(firewallBusy = false, firewallError = cause.message ?: "防火墙规则更新失败")
                }
            }
        }
    }

    fun turnFirewallOff() {
        if (_state.value.firewallBusy) return
        _state.update { it.copy(firewallBusy = true, firewallError = null) }
        viewModelScope.launch {
            runCatching {
                client.networkFirewallOff()
                firewallStatus(client.networkFirewallStatus())
            }.onSuccess { status ->
                _state.update { it.copy(firewallBusy = false, firewall = status) }
            }.onFailure { cause ->
                _state.update {
                    it.copy(firewallBusy = false, firewallError = cause.message ?: "关闭防火墙失败")
                }
            }
        }
    }

    fun resyncFirewall() {
        if (_state.value.firewallBusy) return
        _state.update { it.copy(firewallBusy = true, firewallError = null) }
        viewModelScope.launch {
            runCatching { firewallStatus(client.networkFirewallResync()) }
                .onSuccess { status ->
                    _state.update { it.copy(firewallBusy = false, firewall = status) }
                }
                .onFailure { cause ->
                    _state.update {
                        it.copy(firewallBusy = false, firewallError = cause.message ?: "重建规则失败")
                    }
                }
        }
    }

    fun dismissError() {
        _state.update { it.copy(error = null) }
    }
}

/** One `refresh()` result; a named type beats a four-tuple. */
private data class NetworkRefresh(
    val values: NetworkValues,
    val interfaces: JsonObject?,
    val interfacesMs: String?,
    val egress: Egress?,
    val dns: DnsState?,
    val dataSaver: DataSaverState?,
    val firewall: FirewallStatus?,
)
