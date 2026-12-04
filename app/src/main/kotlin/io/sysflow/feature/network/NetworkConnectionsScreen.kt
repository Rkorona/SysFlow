@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package io.sysflow.feature.network

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Hub
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.sysflow.core.ui.components.ExpressiveCard
import io.sysflow.core.ui.components.IconBadge
import io.sysflow.core.ui.components.IndexBadge
import io.sysflow.core.ui.components.InfoPill
import io.sysflow.core.ui.components.SectionTitle
import io.sysflow.core.ui.components.StatusPill
import io.sysflow.core.ui.components.StatusTone
import io.sysflow.core.ui.components.segmentedShape
import org.koin.androidx.compose.koinViewModel

/**
 * M3 Expressive 活动连接页：
 * 顶部 primaryContainer Hero 卡 + 01 连续分段连接列表。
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
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        item {
            ConnectionsHeroCard(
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
            item {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    IndexBadge("01")
                    SectionTitle(
                        "TCP / TCPv6 明细（${result.connections.size}）",
                        modifier = Modifier.padding(top = 0.dp, start = 0.dp),
                    )
                }
            }
            if (result.connections.isEmpty()) {
                item {
                    ExpressiveCard {
                        Text(
                            "当前没有 ESTABLISHED 状态的 TCP 连接。",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            } else {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        result.connections.forEachIndexed { index, conn ->
                            ConnectionSegmentRow(
                                conn = conn,
                                shape = segmentedShape(index, result.connections.size),
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ConnectionsHeroCard(
    loading: Boolean,
    result: ConnectionsResult?,
    onRefresh: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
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
                icon = Icons.Rounded.Hub,
                container = scheme.primary,
                content = scheme.onPrimary,
                size = 50.dp,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = when {
                        result == null && loading -> "扫描连接中…"
                        result == null -> "活动连接"
                        else -> "${result.totalEstablished} 条已建立"
                    },
                    style = MaterialTheme.typography.headlineSmallEmphasized,
                )
                if (result != null) {
                    Text(
                        text = "其它状态 ${result.otherSockets} 条 · 上限 ${result.limit}",
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onPrimaryContainer.copy(alpha = 0.8f),
                    )
                }
            }
            FilledTonalButton(
                onClick = onRefresh,
                enabled = !loading,
                shape = CircleShape,
            ) {
                Text(if (loading) "刷新中" else "刷新")
            }
        }

        if (result != null) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                StatusPill(text = "${result.elapsedMs} ms", tone = StatusTone.Info)
                if (result.partial) {
                    StatusPill(text = "超出时间预算（部分未匹配 PID）", tone = StatusTone.Warning)
                }
            }
        }
    }
}

@Composable
private fun ConnectionSegmentRow(
    conn: NetworkConnection,
    shape: Shape,
) {
    val scheme = MaterialTheme.colorScheme
    val owner = conn.pkg ?: uidLabel(conn.uid)
    val meta = buildList {
        conn.pid?.let { add("PID $it") }
        if (conn.pkg != null && conn.uid != null) add("UID ${conn.uid}")
    }.joinToString(" · ")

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
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            StatusPill(text = conn.proto.uppercase(), tone = StatusTone.Brand)
            Text(
                text = owner,
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.titleSmallEmphasized,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (meta.isNotEmpty()) {
                Text(
                    text = meta,
                    style = MaterialTheme.typography.labelSmall,
                    color = scheme.onSurfaceVariant,
                )
            }
        }
        Text(
            text = "${conn.local}  →  ${conn.remote}",
            style = MaterialTheme.typography.bodySmall,
            color = scheme.onSurfaceVariant,
        )
    }
}
