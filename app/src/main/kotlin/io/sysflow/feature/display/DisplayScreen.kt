@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package io.sysflow.feature.display

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import org.koin.androidx.compose.koinViewModel
import kotlin.math.roundToInt

/**
 * Display page: how bright, how fast, and for how long.
 *
 * The module deliberately exposes no colour or night-mode control — `cmd display`, `cmd uimode` and
 * `cmd color_display` do not exist on the reference ROM, so the page does not pretend otherwise.
 *
 * Two rules from the module's contract shape the UI:
 *
 * - brightness is a **verb** (written on slider release, never while dragging) because it is a knob
 *   and not a persisted setting;
 * - the refresh-rate window may be **absent** on a stock device, so the section shows "系统默认"
 *   instead of inventing a number, and only offers chips when the device reported values.
 */
@Composable
fun DisplayScreen(modifier: Modifier = Modifier) {
    val viewModel: DisplayViewModel = koinViewModel()
    val state by viewModel.state.collectAsStateWithLifecycle()
    val lifecycle = LocalLifecycleOwner.current.lifecycle

    // Poll while the page is in front. The reads are cache-backed on the module side, so this is a
    // file read most of the time.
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
        contentPadding = androidx.compose.foundation.layout.PaddingValues(
            start = 20.dp,
            end = 20.dp,
            top = 8.dp,
            bottom = 120.dp,
        ),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item { BrightnessCard(state, viewModel) }
        item { RefreshSection(state, viewModel) }
        item { ScreenSection(state, viewModel) }
        item { PanelSection(state.panel) }
        item { HistorySection(state, viewModel) }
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
private fun BrightnessCard(state: DisplayViewModel.UiState, viewModel: DisplayViewModel) {
    val live = state.values.brightnessPct
    val draft = state.brightnessDraft ?: live ?: 50

    ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column {
                    SectionLabel("亮度")
                    Text(
                        if (live == null) "—" else "`$draft%`",
                        style = MaterialTheme.typography.displaySmallEmphasized,
                    )
                }
                Column(horizontalAlignment = Alignment.End) {
                    Text("自动亮度", style = MaterialTheme.typography.labelLarge)
                    Switch(
                        checked = state.values.autoBrightness == true,
                        onCheckedChange = viewModel::setAutoBrightness,
                        enabled = state.values.autoBrightness != null && !state.busy,
                    )
                }
            }
            Slider(
                value = draft.toFloat(),
                onValueChange = { viewModel.draftBrightness(it.roundToInt()) },
                onValueChangeFinished = { viewModel.applyBrightness(draft) },
                valueRange = 1f..100f,
                enabled = live != null && !state.busy,
            )
            Text(
                "松手后写一次；自动亮度开启时会像系统滑杆一样切到手动。",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun RefreshSection(state: DisplayViewModel.UiState, viewModel: DisplayViewModel) {
    val values = state.values
    val rates = state.panel?.rates.orEmpty()
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("刷新率")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                KeyValueRow("当前", values.currentHz?.let { "`$it Hz`" } ?: "—")
                KeyValueRow("上限", values.peakHz?.let { "`$it Hz`" } ?: "系统默认")
                KeyValueRow("下限", values.minHz?.let { "`$it Hz`" } ?: "系统默认")
                if (values.currentHz != null) {
                    Text(
                        "「当前」是合成器此刻选用的模式，不是上限；面板上限由「上限」决定。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (values.peakHz != null && rates.isNotEmpty()) {
                    Text("上限", style = MaterialTheme.typography.labelLarge)
                    RateChips(rates, values.peakHz, enabled = !state.busy, onSelect = viewModel::setPeakRefreshRate)
                    RateChips(rates, values.minHz, enabled = !state.busy, onSelect = viewModel::setMinRefreshRate)
                }
            }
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
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        rates.take(6).forEach { hz ->
            FilterChip(
                selected = hz == selected,
                onClick = { onSelect(hz) },
                enabled = enabled,
                label = { Text("$hz") },
            )
        }
    }
}

@Composable
private fun ScreenSection(state: DisplayViewModel.UiState, viewModel: DisplayViewModel) {
    val choices = listOf(
        15_000L to "15 秒",
        30_000L to "30 秒",
        60_000L to "1 分钟",
        120_000L to "2 分钟",
        300_000L to "5 分钟",
        600_000L to "10 分钟",
    )
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("屏幕")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("息屏时间", style = MaterialTheme.typography.labelLarge)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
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
    }
}

@Composable
private fun PanelSection(panel: PanelInfo?) {
    if (panel == null) return
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("面板信息")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                panel.resolution?.let { KeyValueRow("分辨率", it) }
                panel.density?.let { KeyValueRow("密度", "`$it dpi`") }
                if (panel.rates.isNotEmpty()) {
                    KeyValueRow("可选刷新率", panel.rates.joinToString(" / "))
                }
                val raw = panel.backlightRaw
                val max = panel.backlightMax
                if (raw != null && max != null && max > 0) {
                    KeyValueRow("背光节点", "`$raw / $max`")
                }
                panel.frameworkFraction?.let {
                    KeyValueRow("框架亮度", "`${(it * 100).roundToInt()} %`")
                }
            }
        }
    }
}

@Composable
private fun HistorySection(state: DisplayViewModel.UiState, viewModel: DisplayViewModel) {
    LaunchedEffect(Unit) { viewModel.loadHistory() }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("最近 24 小时亮度")
        ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (state.history.isEmpty()) {
                    Text(
                        if (state.historyLoading) "读取中…" else "还没有采样数据（守护进程每 5 分钟记录一次）",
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
}
