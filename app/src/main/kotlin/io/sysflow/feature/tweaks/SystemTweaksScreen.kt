@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package io.sysflow.feature.tweaks

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AutoFixHigh
import androidx.compose.material.icons.rounded.CleaningServices
import androidx.compose.material.icons.rounded.Memory
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.LoadingIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.sysflow.core.ui.components.ExpressiveCard
import io.sysflow.core.ui.components.IconBadge
import io.sysflow.core.ui.components.InfoPill
import io.sysflow.core.ui.components.SectionTitle
import io.sysflow.core.ui.components.segmentedShape
import io.sysflow.feature.process.ConnectedChoiceRow
import org.koin.androidx.compose.koinViewModel
import kotlin.math.abs

@Composable
fun SystemTweaksScreen(
    modifier: Modifier = Modifier,
    viewModel: SystemTweaksViewModel = koinViewModel(),
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val scheme = MaterialTheme.colorScheme
    val bottomInset = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    val tweaks = state.tweaks

    Column(modifier = modifier.fillMaxSize()) {
        val feedback = state.error ?: state.message
        AnimatedVisibility(visible = feedback != null) {
            InfoPill(
                text = feedback.orEmpty(),
                container = if (state.error != null) scheme.errorContainer else scheme.secondaryContainer,
                content = if (state.error != null) scheme.onErrorContainer else scheme.onSecondaryContainer,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
        }

        if (state.loading) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                LoadingIndicator()
            }
            return
        }

        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = 16.dp,
                end = 16.dp,
                top = 8.dp,
                bottom = 24.dp + bottomInset,
            ),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item {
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
                            icon = Icons.Rounded.AutoFixHigh,
                            container = scheme.primary,
                            content = scheme.onPrimary,
                            size = 48.dp,
                        )
                        Column(Modifier.weight(1f)) {
                            Text("系统框架调优", style = MaterialTheme.typography.headlineSmallEmphasized)
                            Text(
                                "直接通过 device_config 与 settings 调控框架行为",
                                style = MaterialTheme.typography.bodySmall,
                                color = scheme.onPrimaryContainer.copy(alpha = 0.8f),
                            )
                        }
                    }
                }
            }

            item {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    SectionTitle("01 · 流畅度与后台机制")

                    TweakSwitchRow(
                        title = "解除 Phantom 进程限制",
                        subtitle = "允许 Termux 与后台容器派生超过 32 个子进程",
                        checked = tweaks.phantomBypassed,
                        enabled = !state.busy,
                        shape = segmentedShape(0, 4),
                        onCheckedChange = viewModel::setPhantomBypass,
                    )
                    TweakSwitchRow(
                        title = "关闭窗口模糊特效",
                        subtitle = "减少 GPU 合成器开销，提升老设备帧率稳定性",
                        checked = tweaks.blursDisabled,
                        enabled = !state.busy,
                        shape = segmentedShape(1, 4),
                        onCheckedChange = viewModel::setBlursDisabled,
                    )
                    TweakSwitchRow(
                        title = "启用系统应用缓存冻结",
                        subtitle = "利用 cgroup v2 冻结后台缓存进程以降低待机功耗",
                        checked = tweaks.appFreezerEnabled,
                        enabled = !state.busy,
                        shape = segmentedShape(2, 4),
                        onCheckedChange = viewModel::setAppFreezer,
                    )
                    TweakSwitchRow(
                        title = "激进 Doze 深度休眠",
                        subtitle = "息屏 30 秒后快速进入深度空闲状态",
                        checked = tweaks.aggressiveDoze,
                        enabled = !state.busy,
                        shape = segmentedShape(3, 4),
                        onCheckedChange = viewModel::setAggressiveDoze,
                    )
                }
            }

            item {
                val scaleOptions = listOf(0f, 0.25f, 0.5f, 1.0f)
                val selectedScale = scaleOptions.minByOrNull { abs(it - tweaks.animationScale) } ?: 1.0f
                ExpressiveCard(
                    containerColor = scheme.surfaceContainerHigh,
                    contentColor = scheme.onSurface,
                ) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(Icons.Rounded.Speed, contentDescription = null, modifier = Modifier.size(20.dp))
                        Text("系统动画缩放", style = MaterialTheme.typography.titleMediumEmphasized)
                    }
                    ConnectedChoiceRow(
                        options = scaleOptions,
                        selected = selectedScale,
                        label = {
                            when (it) {
                                0f -> "关闭"
                                0.25f -> "0.25x"
                                0.5f -> "0.5x"
                                else -> "1.0x"
                            }
                        },
                        onSelect = { if (!state.busy) viewModel.setAnimationScale(it) },
                        compact = true,
                    )
                }
            }

            item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    SectionTitle("02 · 一次性系统维护")
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        FilledTonalButton(
                            onClick = { viewModel.runArtCompile("speed-profile") },
                            enabled = !state.busy,
                            shapes = ButtonDefaults.shapes(),
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(Icons.Rounded.Memory, contentDescription = null, modifier = Modifier.size(18.dp))
                            Text(" ART 预编译", maxLines = 1)
                        }
                        FilledTonalButton(
                            onClick = viewModel::trimCaches,
                            enabled = !state.busy,
                            shapes = ButtonDefaults.shapes(),
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(Icons.Rounded.CleaningServices, contentDescription = null, modifier = Modifier.size(18.dp))
                            Text(" 清理缓存", maxLines = 1)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun TweakSwitchRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    enabled: Boolean,
    shape: androidx.compose.ui.graphics.Shape,
    onCheckedChange: (Boolean) -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(scheme.surfaceContainerHigh)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmallEmphasized)
            Text(subtitle, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
        }
        Switch(checked = checked, enabled = enabled, onCheckedChange = onCheckedChange)
    }
}
