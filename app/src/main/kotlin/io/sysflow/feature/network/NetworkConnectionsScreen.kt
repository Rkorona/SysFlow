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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.sysflow.core.ui.components.ExpressiveCard
import io.sysflow.core.ui.components.InfoPill
import io.sysflow.core.ui.components.SectionLabel
import org.koin.androidx.compose.koinViewModel

/**
 * Active TCP/TCPv6 connections (`network connections`), loaded on demand when entering the page.
 */
@Composable
fun NetworkConnectionsScreen(
    modifier: Modifier = Modifier,
    viewModel: NetworkViewModel = koinViewModel(),
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val result = state.connections

    LaunchedEffect(Unit) {
        viewModel.loadConnections()
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 120.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item {
            ConnectionsSummaryCard(
                loading = state.connectionsLoading,
                result = result,
                onRefresh = { viewModel.loadConnections() },
            )
        }
        state.connectionsError?.let { error ->
            item {
                InfoPill(
                    text = error,
                    container = MaterialTheme.colorScheme.errorContainer,
                    content = MaterialTheme.colorScheme.onErrorContainer,
                )
            }
        }
        if (result != null) {
            item { SectionLabel("已建立连接（${result.connections.size}）") }
            if (result.connections.isEmpty()) {
                item {
                    ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
                        Text(
                            "当前没有 ESTABLISHED 状态的 TCP 连接。",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            } else {
                item {
                    ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
                        result.connections.forEachIndexed { index, conn ->
                            if (index > 0) {
                                HorizontalDivider(modifier = Modifier.padding(vertical = 10.dp))
                            }
                            ConnectionRow(conn)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ConnectionsSummaryCard(
    loading: Boolean,
    result: ConnectionsResult?,
    onRefresh: () -> Unit,
) {
    ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        if (result == null) {
                            if (loading) "扫描连接中…" else "活动连接"
                        } else {
                            "共 ${result.totalEstablished} 条已建立连接"
                        },
                        style = MaterialTheme.typography.titleMediumEmphasized,
                    )
                    if (result != null) {
                        val truncated = if (result.totalEstablished > result.connections.size) {
                            " · 显示前 ${result.connections.size} 条"
                        } else {
                            ""
                        }
                        Text(
                            "其它状态 ${result.otherSockets} 条$truncated · 耗时 ${result.elapsedMs} ms",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                FilledTonalButton(
                    onClick = onRefresh,
                    enabled = !loading,
                ) {
                    Text(if (loading) "刷新中" else "刷新")
                }
            }
            if (result?.partial == true) {
                InfoPill(
                    text = "进程反查超出时间预算，部分连接未匹配到 PID",
                    container = MaterialTheme.colorScheme.tertiaryContainer,
                    content = MaterialTheme.colorScheme.onTertiaryContainer,
                )
            }
        }
    }
}

@Composable
private fun ConnectionRow(conn: NetworkConnection) {
    val owner = conn.pkg ?: uidLabel(conn.uid)
    val meta = buildList {
        add(conn.proto.uppercase())
        conn.pid?.let { add("PID $it") }
        if (conn.pkg != null && conn.uid != null) add("UID ${conn.uid}")
    }.joinToString(" · ")

    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                owner,
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.titleSmall,
            )
            Text(
                meta,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Text(
            "${conn.local}  →  ${conn.remote}",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
