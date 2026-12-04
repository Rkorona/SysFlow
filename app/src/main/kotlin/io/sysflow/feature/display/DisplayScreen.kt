@file:OptIn(ExperimentalMaterial3ExpressiveApi::class, ExperimentalLayoutApi::class)

package io.sysflow.feature.display

import androidx.compose.foundation.background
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
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Brightness6
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.Timer
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.text.style.TextAlign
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
import io.sysflow.core.ui.components.SegmentedValueList
import io.sysflow.core.ui.components.StatusPill
import io.sysflow.core.ui.components.StatusTone
import io.sysflow.core.ui.components.onPrimaryContainerSwitchColors
import io.sysflow.core.ui.components.segmentedShape
import io.sysflow.core.ui.theme.sysFlowColors
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import org.koin.androidx.compose.koinViewModel
import kotlin.math.roundToInt

/**
 * M3 Expressive 显示管理页：
 * 顶部 Hero 亮度卡（含亮度滑杆 + 自动亮度 + 三枚异形指标徽章）；
 * 01 刷新率与息屏（连续分段卡片 + FlowRow 自适应芯片）；
 * 02 24 小时亮度曲线；
 * 03 面板参数（SegmentedValueList）。
 */
@Composable
fun DisplayScreen(modifier: Modifier = Modifier) {
    val viewModel: DisplayViewModel = koinViewModel()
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
        item { HeroBrightnessCard(state, viewModel) }
        item { PolicySection(state, viewModel) }
        item { HistorySection(state, viewModel) }
        item { PanelSection(state.panel) }
        state.message?.let { message ->
            item {
                InfoPill(
                    text = message,
                    container = MaterialTheme.colorScheme.secondaryContainer,
                    content = MaterialTheme.colorScheme.onSecondaryContainer,
                )
            }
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
    }
}

@Composable
private fun HeroBrightnessCard(state: DisplayViewModel.UiState, viewModel: DisplayViewModel) {
    val values = state.values
    val live = values.brightnessPct
    val draft = state.brightnessDraft ?: live ?: 50
    val scheme = MaterialTheme.colorScheme
    val accent = MaterialTheme.sysFlowColors.containerAccent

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
                icon = Icons.Rounded.Brightness6,
                container = scheme.primary,
                content = scheme.onPrimary,
                size = 50.dp,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = if (live == null) "—" else "$draft%",
                    style = MaterialTheme.typography.displaySmallEmphasized,
                )
                Text(
                    text = if (values.autoBrightness == true) "自动亮度已开启" else "手动亮度调节",
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onPrimaryContainer.copy(alpha = 0.8f),
                )
            }
            Column(horizontalAlignment = Alignment.End) {
                Text(
                    text = "自动",
                    style = MaterialTheme.typography.labelSmall,
                    color = scheme.onPrimaryContainer.copy(alpha = 0.8f),
                )
                Switch(
                    checked = values.autoBrightness == true,
                    onCheckedChange = viewModel::setAutoBrightness,
                    enabled = values.autoBrightness != null && !state.busy,
                    colors = onPrimaryContainerSwitchColors(),
                )
            }
        }

        Slider(
            value = draft.toFloat(),
            onValueChange = { viewModel.draftBrightness(it.roundToInt()) },
            onValueChangeFinished = { viewModel.applyBrightness(draft) },
            valueRange = 1f..100f,
            enabled = live != null && !state.busy,
            colors = SliderDefaults.colors(
                thumbColor = accent,
                activeTrackColor = accent,
                inactiveTrackColor = scheme.onPrimaryContainer.copy(alpha = 0.24f),
            ),
        )

        Text(
            text = "松手后写入一次；自动亮度开启时拖动会切回手动模式。",
            style = MaterialTheme.typography.bodySmall,
            color = scheme.onPrimaryContainer.copy(alpha = 0.78f),
        )

        Spacer(Modifier.height(4.dp))

        val (timeoutVal, timeoutUnit) = formatTimeout(values.timeoutMs)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            DisplayHeroStat(
                value = values.currentHz?.toString() ?: "—",
                unit = if (values.currentHz != null) "Hz" else null,
                label = "当前刷新率",
                shape = ExpressiveShapes.Cookie9,
                container = scheme.secondaryContainer,
                content = scheme.onSecondaryContainer,
                modifier = Modifier.weight(1f),
            )
            DisplayHeroStat(
                value = values.peakHz?.toString() ?: "默认",
                unit = if (values.peakHz != null) "Hz" else null,
                label = "刷新率上限",
                shape = ExpressiveShapes.Sunny,
                container = scheme.tertiaryContainer,
                content = scheme.onTertiaryContainer,
                modifier = Modifier.weight(1f),
            )
            DisplayHeroStat(
                value = timeoutVal,
                unit = timeoutUnit,
                label = "息屏时间",
                shape = ExpressiveShapes.Clover4,
                container = scheme.surfaceContainerLowest,
                content = scheme.onSurface,
                modifier = Modifier.weight(1f),
            )
        }
    }
}

@Composable
private fun DisplayHeroStat(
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
private fun PolicySection(state: DisplayViewModel.UiState, viewModel: DisplayViewModel) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionHeader("01", "刷新率与息屏")
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            RefreshSegment(
                state = state,
                viewModel = viewModel,
                shape = segmentedShape(0, 2),
            )
            TimeoutSegment(
                state = state,
                viewModel = viewModel,
                shape = segmentedShape(1, 2),
            )
        }
    }
}

@Composable
private fun RefreshSegment(
    state: DisplayViewModel.UiState,
    viewModel: DisplayViewModel,
    shape: Shape,
) {
    val values = state.values
    val rates = state.panel?.rates.orEmpty()
    val scheme = MaterialTheme.colorScheme

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(scheme.surfaceContainerHigh)
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            IconBadge(
                icon = Icons.Rounded.Speed,
                container = scheme.secondaryContainer,
                content = scheme.onSecondaryContainer,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text("刷新率策略", style = MaterialTheme.typography.titleMediumEmphasized)
                Text(
                    "下限 ${values.minHz?.let { "$it Hz" } ?: "系统默认"} · 上限 ${values.peakHz?.let { "$it Hz" } ?: "系统默认"}",
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onSurfaceVariant,
                )
            }
            values.currentHz?.let { hz ->
                StatusPill(text = "$hz Hz", tone = StatusTone.Brand)
            }
        }

        if (values.peakHz != null && rates.isNotEmpty()) {
            Text("刷新率上限", style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant)
            RateChips(
                rates = rates,
                selected = values.peakHz,
                enabled = !state.busy,
                onSelect = viewModel::setPeakRefreshRate,
            )
            Text("刷新率下限", style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant)
            RateChips(
                rates = rates,
                selected = values.minHz,
                enabled = !state.busy,
                onSelect = viewModel::setMinRefreshRate,
            )
        }
    }
}

@Composable
private fun RateChips(
    rates: List<Int>,
    selected: Int?,
    enabled: Boolean,
    onSelect: (Int) -> Unit,
) {
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        rates.take(6).forEach { hz ->
            FilterChip(
                selected = hz == selected,
                onClick = { onSelect(hz) },
                enabled = enabled,
                label = { Text("$hz Hz") },
            )
        }
    }
}

@Composable
private fun TimeoutSegment(
    state: DisplayViewModel.UiState,
    viewModel: DisplayViewModel,
    shape: Shape,
) {
    val choices = listOf(
        15_000L to "15 秒",
        30_000L to "30 秒",
        60_000L to "1 分钟",
        120_000L to "2 分钟",
        300_000L to "5 分钟",
        600_000L to "10 分钟",
    )
    val scheme = MaterialTheme.colorScheme

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(scheme.surfaceContainerHigh)
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            IconBadge(
                icon = Icons.Rounded.Timer,
                container = scheme.tertiaryContainer,
                content = scheme.onTertiaryContainer,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text("息屏时间", style = MaterialTheme.typography.titleMediumEmphasized)
                Text("无操作后自动熄灭屏幕", style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
            }
        }
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            choices.forEach { (ms, label) ->
                FilterChip(
                    selected = state.values.timeoutMs == ms,
                    onClick = { viewModel.setScreenTimeout(ms) },
                    enabled = state.values.timeoutMs != null && !state.busy,
                    label = { Text(label) },
                )
            }
        }
    }
}

@Composable
private fun HistorySection(state: DisplayViewModel.UiState, viewModel: DisplayViewModel) {
    LaunchedEffect(Unit) { viewModel.loadHistory() }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            SectionHeader("02", "24 小时亮度")
            StatusPill(text = "0–100%", tone = StatusTone.Info)
        }
        ExpressiveCard {
            if (state.history.isEmpty()) {
                Text(
                    if (state.historyLoading) "读取采样中…" else "还没有采样数据（守护进程每 5 分钟记录一次）",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                LineChart(
                    points = state.history,
                    color = MaterialTheme.sysFlowColors.tones.display.accent,
                    height = 140.dp,
                    minY = 0f,
                    maxY = 100f,
                )
            }
        }
    }
}

@Composable
private fun PanelSection(panel: PanelInfo?) {
    if (panel == null) return
    val rows = buildList {
        panel.resolution?.let { add("分辨率" to it) }
        panel.density?.let { add("像素密度" to "$it dpi") }
        if (panel.rates.isNotEmpty()) {
            add("可选刷新率" to panel.rates.joinToString(" / ") { "$it Hz" })
        }
        val raw = panel.backlightRaw
        val max = panel.backlightMax
        if (raw != null && max != null && max > 0) {
            add("背光节点" to "$raw / $max")
        }
        panel.frameworkFraction?.let {
            add("框架亮度" to "${(it * 100).roundToInt()}%")
        }
    }
    if (rows.isEmpty()) return

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionHeader("03", "面板参数")
        SegmentedValueList(rows = rows)
    }
}

private fun formatTimeout(ms: Long?): Pair<String, String?> {
    if (ms == null) return "—" to null
    val secs = ms / 1000L
    return if (secs >= 60L) {
        "${secs / 60L}" to "分钟"
    } else {
        "$secs" to "秒"
    }
}
