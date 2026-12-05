@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package io.sysflow.feature.home

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Apps
import androidx.compose.material.icons.rounded.BatteryFull
import androidx.compose.material.icons.rounded.BrightnessMedium
import androidx.compose.material.icons.rounded.Dns
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Memory
import androidx.compose.material.icons.rounded.Timeline
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.sysflow.core.model.CapsData
import io.sysflow.core.ui.theme.sysFlowColors

@Composable
fun ModuleHubScreen(
    caps: CapsData,
    onOpenCpu: () -> Unit,
    modifier: Modifier = Modifier,
    batteryReady: Boolean = false,
    onOpenBattery: () -> Unit = {},
    wakelockReady: Boolean = false,
    onOpenWakelock: () -> Unit = {},
    memReady: Boolean = false,
    onOpenMem: () -> Unit = {},
    processReady: Boolean = false,
    onOpenProcess: () -> Unit = {},
    storageReady: Boolean = false,
    onOpenStorage: () -> Unit = {},
    displayReady: Boolean = false,
    onOpenDisplay: () -> Unit = {},
    networkReady: Boolean = false,
    onOpenNetwork: () -> Unit = {},
    appReady: Boolean = false,
    onOpenApp: () -> Unit = {},
) {
    val cpuReady = caps.modules["cpu"]?.supported == true
    val batterySupported = batteryReady || caps.modules["battery"]?.supported == true
    val wakelockSupported = wakelockReady || caps.modules["wakelock"]?.supported == true
    val memSupported = memReady || caps.modules["mem"]?.supported == true
    val processSupported = processReady || caps.modules["process"]?.supported == true
    val storageSupported = storageReady || caps.modules["storage"]?.supported == true
    val displaySupported = displayReady || caps.modules["display"]?.supported == true
    val networkSupported = networkReady || caps.modules["network"]?.supported == true
    val appSupported = appReady || caps.modules["app"]?.supported == true
    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 16.dp, bottom = 120.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    "SYSFLOW / MODULES",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.primary,
                )
                Text("管理模块", style = MaterialTheme.typography.headlineLargeEmphasized)
                Text(
                    "统一管理设备资源与系统行为",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    ModuleFeatureCard(
                        modifier = Modifier.weight(1f),
                        title = "CPU 管理",
                        subtitle = "核心 · 频率 · 调度",
                        icon = Icons.Rounded.Memory,
                        ready = cpuReady,
                        tone = MaterialTheme.sysFlowColors.tones.cpu,
                        onClick = if (cpuReady) onOpenCpu else null,
                    )
                    ModuleFeatureCard(
                        modifier = Modifier.weight(1f),
                        title = "电池管理",
                        subtitle = "电量 · 温度 · 健康度",
                        icon = Icons.Rounded.BatteryFull,
                        ready = batterySupported,
                        tone = MaterialTheme.sysFlowColors.tones.battery,
                        onClick = if (batterySupported) onOpenBattery else null,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    ModuleFeatureCard(
                        modifier = Modifier.weight(1f),
                        title = "内存管理",
                        subtitle = "占用 · 回收 · 压力",
                        icon = Icons.Rounded.Dns,
                        ready = memSupported,
                        tone = MaterialTheme.sysFlowColors.tones.mem,
                        onClick = if (memSupported) onOpenMem else null,
                    )
                    ModuleFeatureCard(
                        modifier = Modifier.weight(1f),
                        title = "储存管理",
                        subtitle = "空间 · 文件 · I/O",
                        icon = Icons.Rounded.FolderOpen,
                        ready = storageSupported,
                        tone = MaterialTheme.sysFlowColors.tones.storage,
                        onClick = if (storageSupported) onOpenStorage else null,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    ModuleFeatureCard(
                        modifier = Modifier.weight(1f),
                        title = "显示管理",
                        subtitle = "亮度 · 刷新率 · 面板",
                        icon = Icons.Rounded.BrightnessMedium,
                        ready = displaySupported,
                        tone = MaterialTheme.sysFlowColors.tones.display,
                        onClick = if (displaySupported) onOpenDisplay else null,
                    )
                    ModuleFeatureCard(
                        modifier = Modifier.weight(1f),
                        title = "网络管理",
                        subtitle = "链路 · 接口 · 流量",
                        icon = Icons.Rounded.Wifi,
                        ready = networkSupported,
                        tone = MaterialTheme.sysFlowColors.tones.network,
                        onClick = if (networkSupported) onOpenNetwork else null,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    ModuleFeatureCard(
                        modifier = Modifier.weight(1f),
                        title = "进程管理",
                        subtitle = "进程 · 资源 · 优先级",
                        icon = Icons.Rounded.Timeline,
                        ready = processSupported,
                        tone = MaterialTheme.sysFlowColors.tones.process,
                        onClick = if (processSupported) onOpenProcess else null,
                    )
                    ModuleFeatureCard(
                        modifier = Modifier.weight(1f),
                        title = "唤醒锁",
                        subtitle = "唤醒源 · 持锁 · 拦截",
                        icon = Icons.Rounded.Lock,
                        ready = wakelockReady,
                        tone = MaterialTheme.sysFlowColors.tones.wakelock,
                        onClick = if (wakelockReady) onOpenWakelock else null,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    ModuleFeatureCard(
                        modifier = Modifier.weight(1f),
                        title = "应用管理",
                        subtitle = "冻结 · 隐藏 · 导出",
                        icon = Icons.Rounded.Apps,
                        ready = appSupported,
                        tone = MaterialTheme.sysFlowColors.tones.process,
                        onClick = if (appSupported) onOpenApp else null,
                    )
                    Spacer(Modifier.weight(1f))
                }
            }
        }
        item {
            Text(
                "模块仅在实现并通过设备能力探测后开放。当前未接入的模块不会展示模拟数据。",
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 2.dp),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
