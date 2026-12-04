@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package io.sysflow.feature.network

import android.content.Context
import android.content.pm.PackageManager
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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.platform.LocalContext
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
import io.sysflow.core.ui.components.onPrimaryContainerSwitchColors
import io.sysflow.core.ui.components.resolveAppIdentity
import io.sysflow.core.ui.components.segmentedShape
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.koin.androidx.compose.koinViewModel

private data class FirewallAppEntry(
    val packageName: String,
    val label: String,
    val icon: ImageBitmap?,
    val uid: Int,
    val protected: Boolean,
)

/**
 * M3 Expressive 防火墙控制页：
 * 顶部状态感知 Hero 卡（启用时使用 primaryContainer + 异形阻断统计 + 应急关闭）+
 * 01 搜索与连续分段应用开关列表。
 */
@Composable
fun FirewallScreen(
    modifier: Modifier = Modifier,
    viewModel: NetworkViewModel = koinViewModel(),
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    var apps by remember { mutableStateOf<List<FirewallAppEntry>>(emptyList()) }
    var query by remember { mutableStateOf("") }
    var confirmOff by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        viewModel.loadFirewall()
        apps = withContext(Dispatchers.IO) { loadFirewallApps(context) }
    }

    val fw = state.firewall
    val blockedWifi = fw?.blockedWifi.orEmpty()
    val blockedMobile = fw?.blockedMobile.orEmpty()

    val filtered = remember(apps, query, blockedWifi, blockedMobile) {
        val needle = query.trim().lowercase()
        apps.filter { entry ->
            needle.isEmpty() ||
                entry.label.lowercase().contains(needle) ||
                entry.packageName.lowercase().contains(needle)
        }.sortedWith(
            compareByDescending<FirewallAppEntry> {
                it.packageName in blockedWifi || it.packageName in blockedMobile
            }.thenBy { it.protected }.thenBy { it.label.lowercase() },
        )
    }

    if (confirmOff) {
        AlertDialog(
            onDismissRequest = { confirmOff = false },
            title = { Text("立即关闭全部防火墙规则？") },
            text = {
                Text("将通过本地 root shell 清空 SYSFLOW_OUT 规则链并恢复所有应用联网，该操作无需网络即可执行。")
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmOff = false
                        viewModel.turnFirewallOff()
                    },
                ) {
                    Text("立即关闭", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmOff = false }) {
                    Text("取消")
                }
            },
        )
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 120.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        item {
            FirewallHeroCard(
                fw = fw,
                busy = state.firewallBusy,
                onToggleEnabled = { viewModel.setFirewallEnabled(it) },
                onResync = { viewModel.resyncFirewall() },
                onRequestOff = { confirmOff = true },
            )
        }

        state.firewallError?.let { err ->
            item {
                InfoPill(
                    text = err,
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
                            "应用规则（${filtered.size}）",
                            modifier = Modifier.padding(top = 0.dp, start = 0.dp),
                        )
                    }
                    StatusPill(text = "Wi-Fi / 移动", tone = StatusTone.Info)
                }
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    modifier = Modifier.fillMaxWidth(),
                    shape = RoundedCornerShape(24.dp),
                    singleLine = true,
                    label = { Text("搜索应用名或包名") },
                )
            }
        }

        if (filtered.isEmpty()) {
            item {
                ExpressiveCard {
                    Text(
                        if (apps.isEmpty()) "正在加载已安装应用…" else "没有匹配的应用。",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        } else {
            itemsIndexed(filtered, key = { _, app -> app.packageName }) { index, app ->
                FirewallAppSegmentRow(
                    app = app,
                    shape = segmentedShape(index, filtered.size),
                    wifiBlocked = app.packageName in blockedWifi,
                    mobileBlocked = app.packageName in blockedMobile,
                    busy = state.firewallBusy,
                    onToggleWifi = { want -> viewModel.toggleFirewallRule(app.packageName, wifi = want) },
                    onToggleMobile = { want -> viewModel.toggleFirewallRule(app.packageName, mobile = want) },
                )
            }
        }
    }
}

@Composable
private fun FirewallHeroCard(
    fw: FirewallStatus?,
    busy: Boolean,
    onToggleEnabled: (Boolean) -> Unit,
    onResync: () -> Unit,
    onRequestOff: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val active = fw?.enabled == true

    ExpressiveCard(
        containerColor = if (active) scheme.primaryContainer else scheme.surfaceContainerHigh,
        contentColor = if (active) scheme.onPrimaryContainer else scheme.onSurface,
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconBadge(
                icon = Icons.Rounded.Security,
                container = if (active) scheme.primary else scheme.secondaryContainer,
                content = if (active) scheme.onPrimary else scheme.onSecondaryContainer,
                size = 48.dp,
            )
            Column(modifier = Modifier.weight(1f)) {
                Text("应用防火墙", style = MaterialTheme.typography.headlineSmallEmphasized)
                Text(
                    when {
                        fw == null -> "读取内核状态中…"
                        active -> "v4 ${fw.rulesV4} 条 · v6 ${fw.rulesV6} 条"
                        else -> "未拦截任何流量（默认关闭）"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = if (active) {
                        scheme.onPrimaryContainer.copy(alpha = 0.8f)
                    } else {
                        scheme.onSurfaceVariant
                    },
                )
            }
            Switch(
                checked = active,
                enabled = fw != null && !busy,
                onCheckedChange = onToggleEnabled,
                colors = if (active) onPrimaryContainerSwitchColors() else androidx.compose.material3.SwitchDefaults.colors(),
            )
        }

        if (fw != null) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                FirewallHeroStat(
                    value = fw.blockedWifi.size.toString(),
                    label = "Wi-Fi 阻断",
                    shape = ExpressiveShapes.Cookie9,
                    container = scheme.secondaryContainer,
                    content = scheme.onSecondaryContainer,
                    modifier = Modifier.weight(1f),
                )
                FirewallHeroStat(
                    value = fw.blockedMobile.size.toString(),
                    label = "移动数据阻断",
                    shape = ExpressiveShapes.Clover4,
                    container = scheme.tertiaryContainer,
                    content = scheme.onTertiaryContainer,
                    modifier = Modifier.weight(1f),
                )
                FirewallHeroStat(
                    value = if (fw.synced) "一致" else "漂移",
                    label = "内核状态",
                    shape = ExpressiveShapes.Sunny,
                    container = if (fw.synced) scheme.surfaceContainerLowest else scheme.errorContainer,
                    content = if (fw.synced) scheme.onSurface else scheme.onErrorContainer,
                    modifier = Modifier.weight(1f),
                )
            }
        }

        StatusPill(
            text = "内核级阻断，可能导致应用异常；随时可一键关闭",
            tone = StatusTone.Warning,
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Button(
                onClick = onRequestOff,
                enabled = !busy,
                modifier = Modifier.weight(1f),
                shape = CircleShape,
                colors = ButtonDefaults.buttonColors(
                    containerColor = scheme.error,
                    contentColor = scheme.onError,
                ),
            ) {
                Text("立即全部关闭")
            }
            if (fw != null && fw.enabled && !fw.synced) {
                OutlinedButton(
                    onClick = onResync,
                    enabled = !busy,
                    shape = CircleShape,
                ) {
                    Text("重新同步")
                }
            }
        }
    }
}

@Composable
private fun FirewallHeroStat(
    value: String,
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
            Text(
                text = value,
                style = MaterialTheme.typography.titleLargeEmphasized,
                color = content,
                maxLines = 1,
            )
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
private fun FirewallAppSegmentRow(
    app: FirewallAppEntry,
    shape: Shape,
    wifiBlocked: Boolean,
    mobileBlocked: Boolean,
    busy: Boolean,
    onToggleWifi: (Boolean) -> Unit,
    onToggleMobile: (Boolean) -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(scheme.surfaceContainerHigh)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        AppIcon(icon = app.icon)
        Column(modifier = Modifier.weight(1f)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text(
                    app.label,
                    style = MaterialTheme.typography.titleSmallEmphasized,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (app.protected) {
                    Icon(
                        Icons.Rounded.Lock,
                        contentDescription = "受保护应用",
                        modifier = Modifier.size(14.dp),
                        tint = scheme.onSurfaceVariant,
                    )
                }
            }
            Text(
                "${app.packageName} · UID ${app.uid}",
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text("Wi-Fi", style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant)
            Switch(
                checked = wifiBlocked,
                enabled = !app.protected && !busy,
                onCheckedChange = onToggleWifi,
            )
        }
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text("移动", style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant)
            Switch(
                checked = mobileBlocked,
                enabled = !app.protected && !busy,
                onCheckedChange = onToggleMobile,
            )
        }
    }
}

private fun loadFirewallApps(context: Context): List<FirewallAppEntry> {
    val pm = context.packageManager
    return pm.getInstalledApplications(PackageManager.GET_META_DATA)
        .filter { it.uid in 10_000..99_999 }
        .map { info ->
            val identity = resolveAppIdentity(context, info.packageName)
            FirewallAppEntry(
                packageName = info.packageName,
                label = identity.label,
                icon = identity.icon,
                uid = info.uid,
                protected = info.packageName in FIREWALL_PROTECTED_PACKAGES,
            )
        }
}
