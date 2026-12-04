@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package io.sysflow.feature.network

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AirplanemodeActive
import androidx.compose.material.icons.rounded.CellTower
import androidx.compose.material.icons.rounded.Dns
import androidx.compose.material.icons.rounded.Hub
import androidx.compose.material.icons.rounded.Lan
import androidx.compose.material.icons.rounded.Public
import androidx.compose.material.icons.rounded.Savings
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material.icons.rounded.VpnKey
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LocalContentColor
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import io.sysflow.core.ui.components.ExpressiveCard
import io.sysflow.core.ui.components.ExpressiveShapes
import io.sysflow.core.ui.components.IconBadge
import io.sysflow.core.ui.components.IndexBadge
import io.sysflow.core.ui.components.InfoPill
import io.sysflow.core.ui.components.LineChart
import io.sysflow.core.ui.components.SectionTitle
import io.sysflow.core.ui.components.StatusPill
import io.sysflow.core.ui.components.StatusTone
import io.sysflow.core.ui.components.segmentedShape
import io.sysflow.core.ui.theme.sysFlowColors
import io.sysflow.feature.home.linkName
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import org.koin.androidx.compose.koinViewModel

/**
 * M3 Expressive 网络概览页：
 * 顶部 Hero 链路卡 + 三枚异形流量/连接徽章 + 快捷入口；
 * 01 连接策略（Data Saver + 私有 DNS 连续分段卡片）；
 * 02 24 小时流量曲线；
 * 03 活跃网络接口分段列表。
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
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        item { HeroLinkCard(state, onOpenConnections, onOpenFirewall) }
        item { PolicySection(state, viewModel) }
        item { HistorySection(state, viewModel) }
        item { InterfacesSection(state) }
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
private fun HeroLinkCard(
    state: NetworkViewModel.UiState,
    onOpenConnections: () -> Unit,
    onOpenFirewall: () -> Unit,
) {
    val values = state.values
    val egress = state.egress
    val kind = egress?.kind ?: values.link
    val scheme = MaterialTheme.colorScheme
    val fw = state.firewall

    ExpressiveCard(
        containerColor = scheme.primaryContainer,
        contentColor = scheme.onPrimaryContainer,
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconBadge(
                icon = linkIcon(kind),
                container = scheme.primary,
                content = scheme.onPrimary,
                size = 52.dp,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = linkName(kind),
                    style = MaterialTheme.typography.headlineMediumEmphasized,
                )
                Text(
                    text = egress?.let { "当前出口 · ${it.iface}" }
                        ?: values.defaultIface?.let { "默认路由 · $it" }
                        ?: "没有默认路由",
                    style = MaterialTheme.typography.bodyMedium,
                    color = scheme.onPrimaryContainer.copy(alpha = 0.8f),
                )
            }
            StatusPill(
                text = if (kind == "none" || kind == null) "离线" else "在线",
                tone = if (kind == "none" || kind == null) StatusTone.Warning else StatusTone.Positive,
            )
        }

        if (egress != null && values.defaultIface != null && egress.iface != values.defaultIface) {
            Text(
                text = "内核路由与主表（${values.defaultIface}）不同，以当前出口为准。",
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onPrimaryContainer.copy(alpha = 0.78f),
            )
        }
        if (kind == "vpn") {
            Text(
                text = "VPN 接管默认路由时，流量计数仍按物理接口统计。",
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onPrimaryContainer.copy(alpha = 0.78f),
            )
        }

        Spacer(Modifier.height(4.dp))

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            val (rxNum, rxUnit) = splitMetric(formatKb(values.rxKb))
            val (txNum, txUnit) = splitMetric(formatKb(values.txKb))
            HeroShapeStat(
                value = rxNum,
                unit = rxUnit,
                label = "累计接收",
                shape = ExpressiveShapes.Cookie9,
                container = scheme.secondaryContainer,
                content = scheme.onSecondaryContainer,
                modifier = Modifier.weight(1f),
            )
            HeroShapeStat(
                value = txNum,
                unit = txUnit,
                label = "累计发送",
                shape = ExpressiveShapes.Sunny,
                container = scheme.tertiaryContainer,
                content = scheme.onTertiaryContainer,
                modifier = Modifier.weight(1f),
            )
            HeroShapeStat(
                value = values.tcpEstablished?.toString() ?: "—",
                unit = if (values.tcpEstablished != null) "条" else null,
                label = "活动连接",
                shape = ExpressiveShapes.Clover4,
                container = scheme.surfaceContainerLowest,
                content = scheme.onSurface,
                modifier = Modifier.weight(1f),
            )
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (values.tcpEstablished != null) {
                FilledTonalButton(
                    onClick = onOpenConnections,
                    modifier = Modifier.weight(1f),
                    shape = CircleShape,
                ) {
                    Text("活动连接", maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (fw != null) {
                Button(
                    onClick = onOpenFirewall,
                    modifier = Modifier.weight(1f),
                    shape = CircleShape,
                ) {
                    val badge = if (fw.enabled) {
                        " · ${fw.blockedWifi.size + fw.blockedMobile.size}"
                    } else {
                        ""
                    }
                    Text("防火墙$badge", maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

@Composable
private fun SectionHeader(index: String, title: String) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        IndexBadge(index)
        SectionTitle(title, modifier = Modifier.padding(top = 0.dp, start = 0.dp))
    }
}

@Composable
private fun PolicySection(state: NetworkViewModel.UiState, viewModel: NetworkViewModel) {
    val saver = state.dataSaver
    val dns = state.dns
    if (saver == null && dns == null) return

    val cards = listOfNotNull(
        saver?.let { "saver" },
        dns?.let { "dns" },
    )

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionHeader("01", "连接策略")
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            cards.forEachIndexed { idx, key ->
                val shape = segmentedShape(idx, cards.size)
                when (key) {
                    "saver" -> DataSaverSegment(
                        saver = saver!!,
                        busy = state.dataSaverBusy,
                        shape = shape,
                        onToggle = { viewModel.setDataSaver(it) },
                    )
                    "dns" -> DnsSegment(
                        dns = dns!!,
                        busy = state.dnsBusy,
                        shape = shape,
                        onSave = { mode, host -> viewModel.saveDns(mode, host) },
                    )
                }
            }
        }
    }
}

@Composable
private fun DataSaverSegment(
    saver: DataSaverState,
    busy: Boolean,
    shape: androidx.compose.ui.graphics.Shape,
    onToggle: (Boolean) -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            IconBadge(
                icon = Icons.Rounded.Savings,
                container = MaterialTheme.colorScheme.secondaryContainer,
                content = MaterialTheme.colorScheme.onSecondaryContainer,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text("流量节省程序", style = MaterialTheme.typography.titleMediumEmphasized)
                Text(
                    when (saver.enabled) {
                        true -> "已限制后台移动数据"
                        false -> "未限制后台流量"
                        null -> "当前状态不可读"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            StatusPill(text = dataSaverSourceLabel(saver.source), tone = StatusTone.Info)
            Switch(
                checked = saver.enabled == true,
                enabled = !busy && saver.enabled != null,
                onCheckedChange = onToggle,
            )
        }
        if (saver.mismatch) {
            StatusPill(
                text = "系统未接受更改，仍为${if (saver.enabled == true) "开启" else "关闭"}",
                tone = StatusTone.Error,
            )
        }
    }
}

@Composable
private fun DnsSegment(
    dns: DnsState,
    busy: Boolean,
    shape: androidx.compose.ui.graphics.Shape,
    onSave: (String, String?) -> Unit,
) {
    var selectedMode by remember(dns.mode) { mutableStateOf(dns.mode ?: "opportunistic") }
    var hostname by remember(dns.hostname) { mutableStateOf(dns.hostname.orEmpty()) }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            IconBadge(
                icon = Icons.Rounded.Dns,
                container = MaterialTheme.colorScheme.tertiaryContainer,
                content = MaterialTheme.colorScheme.onTertiaryContainer,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text("私有 DNS", style = MaterialTheme.typography.titleMediumEmphasized)
                Text(
                    dns.hostname?.let { "${dnsModeLabel(dns.mode)} · $it" } ?: dnsModeLabel(dns.mode),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            StatusPill(text = dnsModeLabel(dns.mode), tone = StatusTone.Brand)
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            dns.supportedModes.forEach { mode ->
                FilterChip(
                    selected = selectedMode == mode,
                    enabled = !busy,
                    onClick = {
                        selectedMode = mode
                        if (mode == "off" || (mode == "opportunistic" && hostname.isBlank())) {
                            onSave(mode, null)
                        }
                    },
                    label = {
                        Text(
                            when (mode) {
                                "off" -> "关闭"
                                "opportunistic" -> "自动"
                                "hostname" -> "指定主机"
                                else -> mode
                            },
                        )
                    },
                )
            }
        }

        if (selectedMode == "hostname" || selectedMode == "opportunistic") {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedTextField(
                    value = hostname,
                    onValueChange = { hostname = it },
                    modifier = Modifier.weight(1f),
                    enabled = !busy,
                    singleLine = true,
                    label = {
                        Text(if (selectedMode == "hostname") "DNS 主机名" else "自动模式提供方（可选）")
                    },
                    placeholder = { Text("dns.example.com") },
                )
                FilledTonalButton(
                    enabled = !busy && (selectedMode != "hostname" || hostname.isNotBlank()),
                    onClick = {
                        onSave(selectedMode, hostname.trim().takeIf { it.isNotEmpty() })
                    },
                ) {
                    Text(if (busy) "保存中" else "应用")
                }
            }
        }

        if (dns.mismatch) {
            StatusPill(
                text = "系统拒绝了设置，当前仍为 ${dnsModeLabel(dns.mode)}",
                tone = StatusTone.Error,
            )
        }
    }
}

@Composable
private fun HistorySection(state: NetworkViewModel.UiState, viewModel: NetworkViewModel) {
    LaunchedEffect(Unit) { viewModel.loadHistory() }
    val accent = MaterialTheme.sysFlowColors.tones.network.accent
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionHeader("02", "24 小时流量")
        ExpressiveCard {
            if (state.rx.isEmpty() && state.tx.isEmpty()) {
                Text(
                    if (state.historyLoading) {
                        "读取采样中…"
                    } else {
                        "暂无采样数据（守护进程每 5 分钟记录一次）。"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                return@ExpressiveCard
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                StatusPill(text = "接收（kB / 时段）", tone = StatusTone.Info)
                StatusPill(text = "发送（kB / 时段）", tone = StatusTone.Brand)
            }
            LineChart(points = state.rx, color = accent, height = 84.dp)
            LineChart(points = state.tx, color = MaterialTheme.colorScheme.tertiary, height = 84.dp)
        }
    }
}

@Composable
private fun InterfacesSection(state: NetworkViewModel.UiState) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            SectionHeader("03", "网络接口")
            state.interfacesMs?.let { ms ->
                StatusPill(text = "$ms ms", tone = StatusTone.Info)
            }
        }

        if (state.interfaces.isEmpty()) {
            ExpressiveCard {
                Text(
                    if (state.loading) "读取接口中…" else "未检测到网络接口。",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            return@Column
        }

        val relevant = state.interfaces.filter { it.isRelevant(state.values.defaultIface) }
        val hidden = state.interfaces.size - relevant.size

        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            relevant.forEachIndexed { index, iface ->
                InterfaceSegmentRow(
                    iface = iface,
                    shape = segmentedShape(index, relevant.size),
                )
            }
        }

        if (hidden > 0) {
            Text(
                text = "另有 $hidden 个未启用接口（无地址、无流量）已折叠",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun InterfaceSegmentRow(
    iface: NetworkInterface,
    shape: androidx.compose.ui.graphics.Shape,
) {
    val scheme = MaterialTheme.colorScheme
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(scheme.surfaceContainerHigh)
            .padding(horizontal = 18.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            IconBadge(
                icon = linkIcon(iface.kind),
                size = 38.dp,
                container = if (iface.up) scheme.secondaryContainer else scheme.surfaceContainerHighest,
                content = if (iface.up) scheme.onSecondaryContainer else scheme.onSurfaceVariant,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(iface.name, style = MaterialTheme.typography.titleMediumEmphasized)
                Text(
                    kindLabel(iface.kind),
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onSurfaceVariant,
                )
            }
            Column(horizontalAlignment = Alignment.End) {
                if (iface.rxKb != null || iface.txKb != null) {
                    Text("↓ ${formatKb(iface.rxKb)}", style = MaterialTheme.typography.labelLarge)
                    Text("↑ ${formatKb(iface.txKb)}", style = MaterialTheme.typography.labelLarge)
                } else {
                    StatusPill(text = iface.state, tone = StatusTone.Info)
                }
            }
        }
        if (iface.addresses.isNotEmpty()) {
            Text(
                text = iface.addresses.joinToString("  ·  "),
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onSurfaceVariant,
            )
        }
        val facts = buildList {
            iface.mtu?.let { add("MTU $it") }
            iface.speedMbps?.let { add("$it Mbps") }
            iface.mac?.let { add(it) }
        }
        if (facts.isNotEmpty()) {
            Text(
                text = facts.joinToString(" · "),
                style = MaterialTheme.typography.labelSmall,
                color = scheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun HeroShapeStat(
    value: String,
    unit: String?,
    label: String,
    shape: Shape,
    container: Color,
    content: Color,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(
            modifier = Modifier
                .size(84.dp)
                .clip(shape)
                .background(container),
            contentAlignment = Alignment.Center,
        ) {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Text(
                    text = value,
                    style = MaterialTheme.typography.titleMediumEmphasized,
                    color = content,
                    maxLines = 1,
                )
                if (unit != null) {
                    Text(
                        text = unit,
                        style = MaterialTheme.typography.labelSmall,
                        color = content.copy(alpha = 0.8f),
                        maxLines = 1,
                    )
                }
            }
        }
        Spacer(Modifier.height(8.dp))
        Text(
            text = label,
            style = MaterialTheme.typography.labelMedium,
            color = LocalContentColor.current.copy(alpha = 0.88f),
            textAlign = TextAlign.Center,
            maxLines = 1,
        )
    }
}

private fun splitMetric(formatted: String): Pair<String, String?> {
    val idx = formatted.indexOf(' ')
    return if (idx > 0) {
        formatted.substring(0, idx) to formatted.substring(idx + 1)
    } else {
        formatted to null
    }
}

private fun linkIcon(kind: String?): ImageVector = when (kind) {
    "wifi" -> Icons.Rounded.Wifi
    "mobile" -> Icons.Rounded.CellTower
    "ethernet" -> Icons.Rounded.Lan
    "vpn" -> Icons.Rounded.VpnKey
    "none" -> Icons.Rounded.AirplanemodeActive
    else -> Icons.Rounded.Public
}
