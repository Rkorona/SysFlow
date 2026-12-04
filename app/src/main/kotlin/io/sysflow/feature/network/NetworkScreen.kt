@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package io.sysflow.feature.network

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import io.sysflow.core.ui.components.ExpressiveCard
import io.sysflow.core.ui.components.InfoPill
import io.sysflow.core.ui.components.KeyValueRow
import io.sysflow.core.ui.components.LineChart
import io.sysflow.core.ui.components.SectionLabel
import io.sysflow.core.ui.theme.sysFlowColors
import io.sysflow.feature.home.linkName
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import org.koin.androidx.compose.koinViewModel

/**
 * 网络 page: which link is up, what the interfaces look like, and how much traffic moved.
 *
 * Phase 1 of the module is read-only, so there is nothing to switch here: the page only reports.
 * Two rules from the module contract shape it:
 *
 * - an item the device could not read is **absent**, and the page renders `—` instead of `0`/`—`
 *   with a made-up value: a device with `/proc/net/tcp` hidden must not look like "no sockets";
 * - the traffic series is **traffic per interval**, not a rate, so the chart is labelled as such.
 */
@Composable
fun NetworkScreen(
    modifier: Modifier = Modifier,
    onOpenConnections: () -> Unit = {},
    onOpenFirewall: () -> Unit = {},
) {
    val viewModel: NetworkViewModel = koinViewModel()
    val state by viewModel.state.collectAsStateWithLifecycle()
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    // Poll while the page is in front: `network get` is three small file reads on the device, and
    // the interface list is one `ip` fork, so a 5 s cadence costs nothing measurable.
    LaunchedEffect(Unit) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            while (isActive) {
                delay(5_000)
                viewModel.refresh()
            }
        }
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 120.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item { LinkCard(state, onOpenConnections) }
        item { FirewallEntrySection(state, onOpenFirewall) }
        item { DnsSection(state, viewModel) }
        item { DataSaverSection(state, viewModel) }
        item { TrafficCard(state) }
        item { InterfacesSection(state) }
        item { HistorySection(state, viewModel) }
        state.error?.let { error ->
            item {
                InfoPill(
                    text = error,
                    container = MaterialTheme.colorScheme.errorContainer,
                    content = MaterialTheme.colorScheme.onErrorContainer,
                )
            }
        }
    }
}

@Composable
private fun LinkCard(
    state: NetworkViewModel.UiState,
    onOpenConnections: () -> Unit,
) {
    val values = state.values
    // The verb's `ip route get` answer wins: on a multi-network device the legacy tables behind
    // `values.link` can name the cellular interface while Wi-Fi carries the traffic.
    val egress = state.egress
    val kind = egress?.kind ?: values.link
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("当前链路")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column {
                    Text(
                        linkName(kind),
                        style = MaterialTheme.typography.headlineMediumEmphasized,
                    )
                    Text(
                        egress?.let { "当前出口 · ${it.iface}" }
                            ?: values.defaultIface?.let { "默认路由 · $it" }
                            ?: "没有默认路由",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Column(horizontalAlignment = Alignment.End) {
                    Text(
                        values.tcpEstablished?.toString() ?: "—",
                        style = MaterialTheme.typography.headlineSmallEmphasized,
                    )
                    Text(
                        "已建立连接",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            if (egress != null && values.defaultIface != null && egress.iface != values.defaultIface) {
                Text(
                    "内核路由表与 legacy 主表不一致，以「当前出口」为准。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (kind == "vpn") {
                Text(
                    "VPN 会接管默认路由：此时下方接口的流量计数仍按物理接口统计。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (values.tcpEstablished != null) {
                FilledTonalButton(
                    onClick = onOpenConnections,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("查看活动连接")
                }
            }
        }
    }
}

/**
 * Private DNS. The card hides itself when the verb is unavailable (no `settings` binary), which is
 * how a ROM without the source degrades instead of showing a control that cannot work.
 *
 * The two keys are written as one transaction on the module side, so the page only decides the
 * mode; a `mismatch` means the ROM kept its own value and is shown as such.
 */
@Composable
private fun FirewallEntrySection(
    state: NetworkViewModel.UiState,
    onOpenFirewall: () -> Unit,
) {
    val fw = state.firewall ?: return
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("应用防火墙")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            if (fw.enabled) "已开启" else "未开启",
                            style = MaterialTheme.typography.titleMediumEmphasized,
                        )
                        Text(
                            if (fw.enabled) {
                                "阻断：Wi-Fi ${fw.blockedWifi.size} 个 · 移动数据 ${fw.blockedMobile.size} 个"
                            } else {
                                "按应用阻断 Wi-Fi / 移动数据（${fw.backend}）"
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    FilledTonalButton(onClick = onOpenFirewall) {
                        Text("管理规则")
                    }
                }
            }
        }
    }
}

@Composable
private fun DnsSection(state: NetworkViewModel.UiState, viewModel: NetworkViewModel) {
    val dns = state.dns ?: return
    // Draft state resets whenever the device value changes, so a poll cannot clobber typing.
    var mode by remember(dns.mode) { mutableStateOf(dns.mode ?: "off") }
    var hostname by remember(dns.hostname) { mutableStateOf(dns.hostname.orEmpty()) }
    val modes = dns.supportedModes.ifEmpty { DNS_MODES }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("私有 DNS")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                KeyValueRow("当前", dnsModeLabel(dns.mode))
                if (dns.hostname != null) KeyValueRow("主机名", dns.hostname)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    modes.forEach { candidate ->
                        FilterChip(
                            selected = mode == candidate,
                            onClick = { mode = candidate },
                            enabled = !state.dnsBusy,
                            label = { Text(dnsModeLabel(candidate)) },
                        )
                    }
                }
                if (mode == "hostname") {
                    OutlinedTextField(
                        value = hostname,
                        onValueChange = { hostname = it },
                        label = { Text("DNS 主机名，例如 dns.example.com") },
                        singleLine = true,
                        enabled = !state.dnsBusy,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                if (mode != (dns.mode ?: "off") || (mode == "hostname" && hostname.trim() != dns.hostname.orEmpty())) {
                    FilledTonalButton(
                        onClick = {
                            viewModel.saveDns(mode, hostname.trim().takeIf { it.isNotEmpty() })
                        },
                        enabled = !state.dnsBusy && (mode != "hostname" || hostname.isNotBlank()),
                    ) {
                        Text(if (state.dnsBusy) "保存中…" else "保存")
                    }
                }
                if (dns.mismatch) {
                    Text(
                        "系统未接受该设置，当前值仍是 ${dnsModeLabel(dns.mode)}。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                Text(
                    "由系统 settings 保存，SysFlow 不重放；模块侧 60 秒缓存。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

/**
 * Data Saver. Hidden when neither backend exists (no `cmd` and no `settings`), so a ROM without the
 * source degrades by hiding the switch instead of offering one that cannot work.
 */
@Composable
private fun DataSaverSection(state: NetworkViewModel.UiState, viewModel: NetworkViewModel) {
    val saver = state.dataSaver ?: return
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("Data Saver")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column {
                        Text("限制后台流量", style = MaterialTheme.typography.labelLarge)
                        Text(
                            dataSaverSourceLabel(saver.source),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Switch(
                        checked = saver.enabled == true,
                        onCheckedChange = viewModel::setDataSaver,
                        enabled = saver.enabled != null && !state.dataSaverBusy,
                    )
                }
                if (saver.mismatch) {
                    Text(
                        "系统未接受该设置，当前值仍是 ${if (saver.enabled == true) "开启" else "关闭"}。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                Text(
                    "开启后系统会限制后台应用的移动数据；白名单由系统管理，SysFlow 不改动它。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun TrafficCard(state: NetworkViewModel.UiState) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("累计流量")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                KeyValueRow("接收", formatKb(state.values.rxKb))
                KeyValueRow("发送", formatKb(state.values.txKb))
                Text(
                    "自开机起累计，不含本地回环。模块读的是 /proc/net/dev，和系统「数据使用」的口径不同。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun InterfacesSection(state: NetworkViewModel.UiState) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("网络接口")
        if (state.interfaces.isEmpty()) {
            ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
                Text(
                    if (state.loading) "读取中…" else "没有读到任何接口（缺 /sys/class/net）。",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            return@Column
        }
        // A modem exposes dozens of placeholder interfaces (epdg*, gre0, rmnet_data2..13) that are
        // down with no address and no traffic. Listing them all buried the two that matter, so only
        // the active ones get a row and the rest are counted.
        val relevant = state.interfaces.filter { it.isRelevant(state.values.defaultIface) }
        val hidden = state.interfaces.size - relevant.size
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            relevant.forEachIndexed { index, iface ->
                if (index > 0) HorizontalDivider(modifier = Modifier.padding(vertical = 10.dp))
                InterfaceRow(iface)
            }
            if (hidden > 0) {
                Text(
                    "另有 $hidden 个未启用接口（未启用、无地址、无流量）已折叠",
                    modifier = Modifier.padding(top = 10.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            state.interfacesMs?.let { ms ->
                Text(
                    "接口列表一次读取耗时 $ms ms（含一次 ip 地址查询）",
                    modifier = Modifier.padding(top = 10.dp),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun InterfaceRow(iface: NetworkInterface) {
    val accent = MaterialTheme.sysFlowColors.containerAccent
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column {
                Text(iface.name, style = MaterialTheme.typography.titleMediumEmphasized)
                Text(
                    "${kindLabel(iface.kind)} · ${iface.state}",
                    style = MaterialTheme.typography.labelMedium,
                    color = if (iface.up) accent else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Column(horizontalAlignment = Alignment.End) {
                if (iface.rxKb != null || iface.txKb != null) {
                    Text(
                        "↓ ${formatKb(iface.rxKb)}",
                        style = MaterialTheme.typography.bodyMedium,
                        textAlign = TextAlign.End,
                    )
                    Text(
                        "↑ ${formatKb(iface.txKb)}",
                        style = MaterialTheme.typography.bodyMedium,
                        textAlign = TextAlign.End,
                    )
                } else {
                    Text(
                        "无计数",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
        if (iface.addresses.isNotEmpty()) {
            Text(
                iface.addresses.joinToString("   "),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        // Only the facts the kernel actually published: a down link has no speed, and a randomised
        // Wi-Fi MAC is shown exactly as reported (the module never interprets it).
        val facts = buildList {
            iface.mtu?.let { add("MTU $it") }
            iface.speedMbps?.let { add("$it Mbps") }
            iface.mac?.let { add(it) }
        }
        if (facts.isNotEmpty()) {
            Text(
                facts.joinToString(" · "),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun HistorySection(state: NetworkViewModel.UiState, viewModel: NetworkViewModel) {
    LaunchedEffect(Unit) { viewModel.loadHistory() }
    val accent = MaterialTheme.sysFlowColors.tones.network.accent
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("最近 24 小时流量")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (state.rx.isEmpty() && state.tx.isEmpty()) {
                    Text(
                        if (state.historyLoading) {
                            "读取中…"
                        } else {
                            "还没有采样数据（守护进程每 5 分钟记录一次，重启后的第一个点没有差值）。"
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    return@Column
                }
                Text("接收", style = MaterialTheme.typography.labelLarge)
                LineChart(points = state.rx, color = accent, height = 84.dp)
                Text("发送", style = MaterialTheme.typography.labelLarge)
                LineChart(points = state.tx, color = MaterialTheme.colorScheme.tertiary, height = 84.dp)
                Text(
                    "每个点是该时段内传输的流量，不是实时速率；纵轴单位 kB。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}
