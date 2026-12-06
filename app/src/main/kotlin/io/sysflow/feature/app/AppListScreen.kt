@file:OptIn(ExperimentalMaterial3ExpressiveApi::class, ExperimentalLayoutApi::class)

package io.sysflow.feature.app

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Apps
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.sysflow.core.ui.components.AppIcon
import io.sysflow.core.ui.components.ExpressiveCard
import io.sysflow.core.ui.components.ExpressiveShapes
import io.sysflow.core.ui.components.IconBadge
import io.sysflow.core.ui.components.IndexBadge
import io.sysflow.core.ui.components.InfoPill
import io.sysflow.core.ui.components.SectionTitle
import io.sysflow.core.ui.components.StatusPill
import io.sysflow.core.ui.components.StatusTone
import io.sysflow.core.ui.components.rememberAppIdentities
import io.sysflow.core.ui.components.segmentedShape
import org.koin.androidx.compose.koinViewModel

/**
 * M3 Expressive 应用管理清单页：
 * 顶部 Hero 概览卡（全部 / 用户 / 已冻结三枚异形统计徽章 + 刷新）+
 * 01 搜索、筛选、排序与连续分段应用列表。
 */
@Composable
fun AppListScreen(
    onOpenDetail: (String) -> Unit,
    modifier: Modifier = Modifier,
    viewModel: AppViewModel = koinViewModel(),
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    var query by remember { mutableStateOf("") }

    val packageNames = remember(state.packages) { state.packages.map { it.packageName } }
    val identities = rememberAppIdentities(packageNames)

    val filtered = remember(state.packages, query, identities) {
        val needle = query.trim().lowercase()
        if (needle.isEmpty()) {
            state.packages
        } else {
            state.packages.filter { pkg ->
                val label = identities[pkg.packageName]?.label?.lowercase().orEmpty()
                pkg.packageName.lowercase().contains(needle) || label.contains(needle)
            }
        }
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 120.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        item {
            AppHeroCard(
                state = state,
                onRefresh = { viewModel.loadList(refresh = true) },
            )
        }

        state.error?.let { error ->
            item {
                InfoPill(
                    text = error,
                    container = MaterialTheme.colorScheme.errorContainer,
                    content = MaterialTheme.colorScheme.onErrorContainer,
                )
            }
        }

        item {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        IndexBadge("01")
                        SectionTitle(
                            "应用清单（${filtered.size}）",
                            modifier = Modifier.padding(top = 0.dp, start = 0.dp),
                        )
                    }
                    if (state.elapsedMs > 0) {
                        StatusPill(
                            text = if (state.cached) "缓存" else "${state.elapsedMs} ms",
                            tone = StatusTone.Info,
                        )
                    }
                }

                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    modifier = Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(24.dp),
                    singleLine = true,
                    label = { Text("搜索应用名或包名") },
                )

                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    listOf(
                        "all" to "全部",
                        "user" to "用户",
                        "system" to "系统",
                        "disabled" to "已冻结",
                    ).forEach { (key, label) ->
                        FilterChip(
                            selected = state.filter == key,
                            enabled = !state.loading,
                            onClick = { viewModel.loadList(filter = key) },
                            label = { Text(label) },
                        )
                    }
                }

                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    listOf(
                        "name" to "按包名",
                        "autostart" to "按自启",
                        "size" to "按体积",
                        "updated" to "按版本",
                    ).forEach { (key, label) ->
                        FilterChip(
                            selected = state.sort == key,
                            enabled = !state.loading,
                            onClick = { viewModel.loadList(sort = key) },
                            label = { Text(label) },
                        )
                    }
                }
            }
        }

        if (filtered.isEmpty()) {
            item {
                ExpressiveCard {
                    Text(
                        if (state.loading) "正在扫描安装包…" else "没有匹配的应用。",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        } else {
            itemsIndexed(filtered, key = { _, pkg -> pkg.packageName }) { index, pkg ->
                val identity = identities[pkg.packageName]
                AppSegmentRow(
                    pkg = pkg,
                    label = identity?.label ?: pkg.packageName,
                    icon = identity?.icon,
                    uad = state.uadEntries[pkg.packageName],
                    shape = segmentedShape(index, filtered.size),
                    onClick = { onOpenDetail(pkg.packageName) },
                )
            }
        }
    }
}

@Composable
private fun AppHeroCard(
    state: AppViewModel.UiState,
    onRefresh: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val total = state.packages.size
    val userCount = state.packages.count { !it.system }
    val disabledCount = state.packages.count { it.disabled }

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
                icon = Icons.Rounded.Apps,
                container = scheme.primary,
                content = scheme.onPrimary,
                size = 50.dp,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = if (state.loading && total == 0) "读取包清单中…" else "已安装 $total 个包",
                    style = MaterialTheme.typography.headlineSmallEmphasized,
                )
                Text(
                    text = "点击任意应用查看详情、冻结或导出 APK",
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onPrimaryContainer.copy(alpha = 0.8f),
                )
            }
            FilledTonalButton(
                onClick = onRefresh,
                enabled = !state.loading,
                shape = CircleShape,
            ) {
                Text(if (state.loading) "刷新中" else "刷新")
            }
        }

        Spacer(Modifier.height(4.dp))

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            AppHeroStat(
                value = total.toString(),
                unit = "个",
                label = "当前视图",
                shape = ExpressiveShapes.Cookie9,
                container = scheme.secondaryContainer,
                content = scheme.onSecondaryContainer,
                modifier = Modifier.weight(1f),
            )
            AppHeroStat(
                value = userCount.toString(),
                unit = "个",
                label = "用户应用",
                shape = ExpressiveShapes.Sunny,
                container = scheme.tertiaryContainer,
                content = scheme.onTertiaryContainer,
                modifier = Modifier.weight(1f),
            )
            AppHeroStat(
                value = disabledCount.toString(),
                unit = "个",
                label = "已冻结",
                shape = ExpressiveShapes.Clover4,
                container = scheme.surfaceContainerLowest,
                content = scheme.onSurface,
                modifier = Modifier.weight(1f),
            )
        }
    }
}

@Composable
private fun AppHeroStat(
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
                .size(80.dp)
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

@Composable
private fun AppSegmentRow(
    pkg: AppSummary,
    label: String,
    icon: androidx.compose.ui.graphics.ImageBitmap?,
    uad: UadEntry?,
    shape: Shape,
    onClick: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(scheme.surfaceContainerHigh)
            .clickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        AppIcon(icon = icon, size = 36.dp)
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = label,
                style = MaterialTheme.typography.titleSmallEmphasized,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = "${pkg.packageName} · ${formatAppSizeInline(pkg.apkKb)}",
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (pkg.autostartCount > 0) {
            StatusPill(
                text = "自启 ${pkg.autostartCount}次",
                tone = if (pkg.autostartCount >= 10) StatusTone.Warning else StatusTone.Info,
            )
        }
        if (uad != null) {
            StatusPill(text = uad.removal.label, tone = uad.removal.tone)
        }
        if (pkg.disabled) {
            StatusPill(text = "已冻结", tone = StatusTone.Warning)
        } else if (pkg.system) {
            StatusPill(text = "系统", tone = StatusTone.Info)
        }
    }
}
