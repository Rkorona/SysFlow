@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package io.sysflow.feature.network

import android.content.Context
import android.content.pm.PackageManager
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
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
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.sysflow.core.ui.components.AppIcon
import io.sysflow.core.ui.components.ExpressiveCard
import io.sysflow.core.ui.components.InfoPill
import io.sysflow.core.ui.components.SectionLabel
import io.sysflow.core.ui.components.resolveAppIdentity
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
 * Per-app firewall (`SYSFLOW_OUT` iptables owner match).
 *
 * Keeps a permanent warning banner at the top, a master switch, an unconditional "turn all off"
 * rescue button (runs via root shell without needing network access), and two-column Wi-Fi /
 * mobile switches per app with protected system apps locked.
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
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item {
            InfoPill(
                text = "内核级阻断，可能导致应用异常；随时可一键关闭（VPN 流量与双卡分卡不在 v1 范围）。",
                container = MaterialTheme.colorScheme.errorContainer,
                content = MaterialTheme.colorScheme.onErrorContainer,
            )
        }

        item {
            FirewallControlCard(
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
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true,
                label = { Text("搜索应用名或包名") },
            )
        }

        item {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                SectionLabel("应用规则（${filtered.size}）")
                Text(
                    "Wi-Fi / 移动数据",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        if (filtered.isEmpty()) {
            item {
                ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
                    Text(
                        if (apps.isEmpty()) "正在加载已安装应用…" else "没有匹配的应用。",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        } else {
            itemsIndexed(filtered, key = { _, app -> app.packageName }) { index, app ->
                ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
                    FirewallAppRow(
                        app = app,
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
}

@Composable
private fun FirewallControlCard(
    fw: FirewallStatus?,
    busy: Boolean,
    onToggleEnabled: (Boolean) -> Unit,
    onResync: () -> Unit,
    onRequestOff: () -> Unit,
) {
    ExpressiveCard(modifier = Modifier.fillMaxWidth()) {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text("应用防火墙总开关", style = MaterialTheme.typography.titleMediumEmphasized)
                    Text(
                        when {
                            fw == null -> "读取状态中…"
                            fw.enabled -> "已启用（v4 ${fw.rulesV4} 条 · v6 ${fw.rulesV6} 条）"
                            else -> "已关闭（仅配置，未拦截任何流量）"
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Switch(
                    checked = fw?.enabled == true,
                    enabled = fw != null && !busy,
                    onCheckedChange = onToggleEnabled,
                )
            }

            if (fw != null && !fw.synced) {
                Text(
                    "内核规则与配置不一致（预期 ${fw.rulesExpected} 条），可点击「重新同步」。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                FilledTonalButton(
                    onClick = onRequestOff,
                    enabled = !busy,
                    modifier = Modifier.weight(1f),
                    colors = ButtonDefaults.filledTonalButtonColors(
                        containerColor = MaterialTheme.colorScheme.errorContainer,
                        contentColor = MaterialTheme.colorScheme.onErrorContainer,
                    ),
                ) {
                    Text("立即全部关闭")
                }
                if (fw != null && fw.enabled && !fw.synced) {
                    OutlinedButton(
                        onClick = onResync,
                        enabled = !busy,
                    ) {
                        Text("重新同步")
                    }
                }
            }
        }
    }
}

@Composable
private fun FirewallAppRow(
    app: FirewallAppEntry,
    wifiBlocked: Boolean,
    mobileBlocked: Boolean,
    busy: Boolean,
    onToggleWifi: (Boolean) -> Unit,
    onToggleMobile: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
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
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (app.protected) {
                    Icon(
                        Icons.Rounded.Lock,
                        contentDescription = "受保护应用",
                        modifier = Modifier.size(14.dp),
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Text(
                "${app.packageName} · UID ${app.uid}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text("Wi-Fi", style = MaterialTheme.typography.labelSmall)
            Switch(
                checked = wifiBlocked,
                enabled = !app.protected && !busy,
                onCheckedChange = onToggleWifi,
            )
        }
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text("移动", style = MaterialTheme.typography.labelSmall)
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
