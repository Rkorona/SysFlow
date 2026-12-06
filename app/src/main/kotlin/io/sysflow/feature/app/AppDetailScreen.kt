@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package io.sysflow.feature.app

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
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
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
import io.sysflow.core.ui.components.SegmentedValueList
import io.sysflow.core.ui.components.StatusPill
import io.sysflow.core.ui.components.StatusTone
import io.sysflow.core.ui.components.resolveAppIdentity
import io.sysflow.core.ui.components.segmentedShape
import org.koin.androidx.compose.koinViewModel

private enum class DangerAction { ClearData, Uninstall }

/**
 * M3 Expressive 应用详情页：
 * 顶部 Hero 包头 + APK/数据体积异形卡；
 * 01 常用控制（冻结、隐藏、保护、导出 APK）；
 * 02 包信息与权限；
 * 03 危险操作区（清除数据 / 卸载，必须输入完整包名确认）。
 */
@Composable
fun AppDetailScreen(
    packageName: String,
    onUninstalled: () -> Unit,
    modifier: Modifier = Modifier,
    viewModel: AppViewModel = koinViewModel(),
) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val identity = remember(packageName) { resolveAppIdentity(context, packageName) }
    var dangerDialog by remember { mutableStateOf<DangerAction?>(null) }
    var confirmInput by remember { mutableStateOf("") }

    LaunchedEffect(packageName) {
        viewModel.loadDetail(packageName)
    }

    val detail = state.detail

    dangerDialog?.let { action ->
        val title = if (action == DangerAction.ClearData) "确认清除应用数据？" else "确认卸载应用？"
        val desc = if (action == DangerAction.ClearData) {
            "将删除 $packageName 的全部本地数据且不可恢复。请输入完整包名以确认："
        } else {
            "将对当前用户卸载 $packageName。请输入完整包名以确认："
        }
        AlertDialog(
            onDismissRequest = {
                dangerDialog = null
                confirmInput = ""
            },
            title = { Text(title) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(desc, style = MaterialTheme.typography.bodySmall)
                    OutlinedTextField(
                        value = confirmInput,
                        onValueChange = { confirmInput = it },
                        singleLine = true,
                        label = { Text("输入包名：$packageName") },
                    )
                }
            },
            confirmButton = {
                TextButton(
                    enabled = confirmInput.trim() == packageName && !state.busy,
                    onClick = {
                        val force = detail?.protection?.needsForce == true
                        dangerDialog = null
                        confirmInput = ""
                        when (action) {
                            DangerAction.ClearData -> viewModel.clearData(packageName, force)
                            DangerAction.Uninstall -> viewModel.uninstall(
                                packageName,
                                force = force,
                                onDone = onUninstalled,
                            )
                        }
                    },
                ) {
                    Text("确认执行", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(
                    onClick = {
                        dangerDialog = null
                        confirmInput = ""
                    },
                ) {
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
            DetailHeroCard(
                label = identity.label,
                icon = identity.icon,
                packageName = packageName,
                detail = detail,
                loading = state.detailLoading,
            )
        }

        state.message?.let { msg ->
            item {
                InfoPill(
                    text = msg,
                    container = MaterialTheme.colorScheme.secondaryContainer,
                    content = MaterialTheme.colorScheme.onSecondaryContainer,
                )
            }
        }
        state.error?.let { err ->
            item {
                InfoPill(
                    text = err,
                    container = MaterialTheme.colorScheme.errorContainer,
                    content = MaterialTheme.colorScheme.onErrorContainer,
                )
            }
        }

        if (detail != null) {
            state.detailUad?.let { uad ->
                item {
                    UadSection(uad)
                }
            }

            item {
                ActionsSection(
                    detail = detail,
                    busy = state.busy,
                    onToggleDisable = { disable ->
                        viewModel.setDisabled(
                            packageName,
                            disable,
                            force = detail.protection.needsForce,
                        )
                    },
                    onToggleHide = { hide ->
                        viewModel.setHidden(
                            packageName,
                            hide,
                            force = detail.protection.needsForce,
                        )
                    },
                    onToggleProtect = { protect -> viewModel.toggleProtect(packageName, protect) },
                    onExportApk = { viewModel.exportApk(packageName) },
                )
            }

            item {
                AutostartSection(detail.autostart)
            }

            item {
                AppOpsSection(
                    ops = state.appOps,
                    loading = state.appOpsLoading,
                    busy = state.busy,
                    onToggleOp = { opCode, allow ->
                        viewModel.setAppOp(packageName, opCode, allow, detail.user)
                    },
                )
            }

            item { MetadataSection(detail) }

            item {
                DangerSection(
                    detail = detail,
                    busy = state.busy,
                    onClearData = { dangerDialog = DangerAction.ClearData },
                    onUninstall = { dangerDialog = DangerAction.Uninstall },
                )
            }
        }
    }
}

@Composable
private fun UadSection(uad: UadEntry) {
    val scheme = MaterialTheme.colorScheme
    ExpressiveCard(
        containerColor = scheme.surfaceContainerHigh,
        contentColor = scheme.onSurface,
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("UAD 安全评估", style = MaterialTheme.typography.titleMediumEmphasized)
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                StatusPill(text = uad.list, tone = StatusTone.Info)
                StatusPill(text = uad.removal.label, tone = uad.removal.tone)
            }
        }
        if (uad.description.isNotBlank()) {
            Text(
                text = uad.description,
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun AutostartSection(autostart: AppAutostart) {
    val scheme = MaterialTheme.colorScheme
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionTitle("后台自启统计")
        if (autostart.count == 0L && autostart.totalCount == 0L) {
            ExpressiveCard {
                Text(
                    "今日暂未检测到后台自启记录。",
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onSurfaceVariant,
                )
            }
        } else {
            val rows = buildList {
                add("今日后台拉起" to "${autostart.count} 次")
                add("累计后台拉起" to "${autostart.totalCount} 次")
                if (autostart.topType != null) {
                    add("主要拉起方式" to autostartTypeLabel(autostart.topType))
                }
                if (autostart.byType.isNotEmpty()) {
                    val breakdown = autostart.byType.entries
                        .sortedByDescending { it.value }
                        .joinToString(" · ") { (k, v) -> "${autostartTypeLabel(k)} $v" }
                    add("拉起类型分布" to breakdown)
                }
                autostart.lastComponent?.takeIf { it.isNotBlank() }?.let { comp ->
                    add("最近触发组件" to comp)
                }
            }
            SegmentedValueList(rows = rows)
        }
    }
}

@Composable
private fun AppOpsSection(
    ops: List<AppOpStatus>,
    loading: Boolean,
    busy: Boolean,
    onToggleOp: (String, Boolean) -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionTitle("02 · 后台与隐私限制 (AppOps)")
        if (loading && ops.isEmpty()) {
            ExpressiveCard {
                Text(
                    "正在读取 AppOps 权限状态…",
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onSurfaceVariant,
                )
            }
        } else if (ops.isEmpty()) {
            ExpressiveCard {
                Text(
                    "当前设备或包暂未暴露可调控的 AppOps 项。",
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onSurfaceVariant,
                )
            }
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                ops.forEachIndexed { index, status ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(segmentedShape(index, ops.size))
                            .background(scheme.surfaceContainerHigh)
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    status.spec.label,
                                    style = MaterialTheme.typography.titleSmallEmphasized,
                                )
                                StatusPill(
                                    text = status.spec.category.title,
                                    tone = StatusTone.Info,
                                )
                            }
                            Text(
                                status.spec.description,
                                style = MaterialTheme.typography.bodySmall,
                                color = scheme.onSurfaceVariant,
                            )
                        }
                        Switch(
                            checked = status.isAllowed,
                            enabled = !busy,
                            onCheckedChange = { allow -> onToggleOp(status.spec.opCode, allow) },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun DetailHeroCard(
    label: String,
    icon: androidx.compose.ui.graphics.ImageBitmap?,
    packageName: String,
    detail: AppDetail?,
    loading: Boolean,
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
            AppIcon(icon = icon, size = 52.dp)
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = label,
                    style = MaterialTheme.typography.headlineSmallEmphasized,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = packageName,
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onPrimaryContainer.copy(alpha = 0.8f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }

        if (detail == null) {
            Text(
                text = if (loading) "读取包详情中…" else "未获取到详情",
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onPrimaryContainer.copy(alpha = 0.8f),
            )
            return@ExpressiveCard
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            StatusPill(
                text = if (detail.system) "系统应用" else "用户应用",
                tone = StatusTone.Info,
            )
            if (detail.disabled) {
                StatusPill(text = "已冻结", tone = StatusTone.Warning)
            }
            if (detail.hidden) {
                StatusPill(text = "已隐藏", tone = StatusTone.Warning)
            }
            if (detail.protection.protected) {
                StatusPill(text = "受保护", tone = StatusTone.Brand)
            }
        }

        Spacer(Modifier.height(4.dp))

        val (apkVal, apkUnit) = formatAppSize(detail.apkKb)
        val (dataVal, dataUnit) = formatAppSize(detail.dataKb)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            DetailHeroStat(
                value = apkVal,
                unit = apkUnit,
                label = "APK 体积",
                shape = ExpressiveShapes.Cookie9,
                container = scheme.secondaryContainer,
                content = scheme.onSecondaryContainer,
                modifier = Modifier.weight(1f),
            )
            DetailHeroStat(
                value = dataVal,
                unit = dataUnit,
                label = "数据占用",
                shape = ExpressiveShapes.Sunny,
                container = scheme.tertiaryContainer,
                content = scheme.onTertiaryContainer,
                modifier = Modifier.weight(1f),
            )
            DetailHeroStat(
                value = detail.grantedPermissions.size.toString(),
                unit = "项",
                label = "已授权限",
                shape = ExpressiveShapes.Clover4,
                container = scheme.surfaceContainerLowest,
                content = scheme.onSurface,
                modifier = Modifier.weight(1f),
            )
        }
    }
}

@Composable
private fun DetailHeroStat(
    value: String,
    unit: String?,
    label: String,
    shape: Shape,
    container: Color,
    content: Color,
    modifier: Modifier = Modifier,
) {
    Column(modifier = modifier, horizontalAlignment = Alignment.CenterHorizontally) {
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
private fun ActionsSection(
    detail: AppDetail,
    busy: Boolean,
    onToggleDisable: (Boolean) -> Unit,
    onToggleHide: (Boolean) -> Unit,
    onToggleProtect: (Boolean) -> Unit,
    onExportApk: () -> Unit,
) {
    val hardLocked = detail.protection.protected && !detail.protection.needsForce
    val userProtected = detail.protection.reason == "user protected"
    val scheme = MaterialTheme.colorScheme

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionHeader("01", "常用操作")
        if (detail.protection.protected) {
            StatusPill(
                text = protectionReasonLabel(detail.protection.reason),
                tone = if (hardLocked) StatusTone.Error else StatusTone.Warning,
            )
        }
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(segmentedShape(0, 4))
                    .background(scheme.surfaceContainerHigh)
                    .padding(horizontal = 18.dp, vertical = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                IconBadge(icon = Icons.Rounded.PowerSettingsNew)
                Column(modifier = Modifier.weight(1f)) {
                    Text("冻结应用", style = MaterialTheme.typography.titleMediumEmphasized)
                    Text(
                        if (detail.disabled) "已停用（不可自启）" else "当前处于启用状态",
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onSurfaceVariant,
                    )
                }
                Switch(
                    checked = detail.disabled,
                    enabled = !busy && (!hardLocked || detail.disabled),
                    onCheckedChange = onToggleDisable,
                )
            }

            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(segmentedShape(1, 4))
                    .background(scheme.surfaceContainerHigh)
                    .padding(horizontal = 18.dp, vertical = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                IconBadge(icon = Icons.Rounded.VisibilityOff)
                Column(modifier = Modifier.weight(1f)) {
                    Text("从桌面隐藏", style = MaterialTheme.typography.titleMediumEmphasized)
                    Text("隐藏入口但保留应用数据", style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
                }
                Switch(
                    checked = detail.hidden,
                    enabled = !busy && (!hardLocked || detail.hidden),
                    onCheckedChange = onToggleHide,
                )
            }

            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(segmentedShape(2, 4))
                    .background(scheme.surfaceContainerHigh)
                    .padding(horizontal = 18.dp, vertical = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                IconBadge(icon = Icons.Rounded.Lock)
                Column(modifier = Modifier.weight(1f)) {
                    Text("保护名单", style = MaterialTheme.typography.titleMediumEmphasized)
                    Text("防止误操作冻结、清除或卸载", style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
                }
                Switch(
                    checked = userProtected,
                    enabled = !busy,
                    onCheckedChange = onToggleProtect,
                )
            }

            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(segmentedShape(3, 4))
                    .background(scheme.surfaceContainerHigh)
                    .padding(horizontal = 18.dp, vertical = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                IconBadge(icon = Icons.Rounded.Download)
                Column(modifier = Modifier.weight(1f)) {
                    Text("导出 APK", style = MaterialTheme.typography.titleMediumEmphasized)
                    Text(
                        if (detail.splits.isNotEmpty()) "含 ${detail.splits.size} 个 split 包" else "复制到 Download/SysFlow/apps",
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onSurfaceVariant,
                    )
                }
                FilledTonalButton(
                    onClick = onExportApk,
                    enabled = !busy && detail.apkPath != null,
                    shape = CircleShape,
                ) {
                    Text("导出")
                }
            }
        }
    }
}

@Composable
private fun MetadataSection(detail: AppDetail) {
    val rows = buildList {
        detail.version?.let { add("版本" to "$it (${detail.versionCode ?: "—"})") }
        detail.uid?.let { add("UID" to it.toString()) }
        if (detail.targetSdk != null || detail.minSdk != null) {
            add("SDK" to "min ${detail.minSdk ?: "—"} / target ${detail.targetSdk ?: "—"}")
        }
        detail.installer?.let { add("安装来源" to it) }
        detail.apkPath?.let { add("APK 路径" to it) }
        detail.dataDir?.let { add("数据目录" to it) }
        add("请求权限" to "${detail.requestedPermissions.size} 项（已授 ${detail.grantedPermissions.size} 项）")
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionHeader("02", "包信息")
        SegmentedValueList(rows = rows)
    }
}

@Composable
private fun DangerSection(
    detail: AppDetail,
    busy: Boolean,
    onClearData: () -> Unit,
    onUninstall: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val hardLocked = detail.protection.protected && !detail.protection.needsForce
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionHeader("03", "危险操作")
        ExpressiveCard(
            containerColor = scheme.errorContainer,
            contentColor = scheme.onErrorContainer,
        ) {
            Text(
                text = "以下操作不可逆或会影响当前用户数据，点击后需输入完整包名确认。",
                style = MaterialTheme.typography.bodySmall,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Button(
                    onClick = onClearData,
                    enabled = !busy && !hardLocked,
                    modifier = Modifier.weight(1f),
                    shape = CircleShape,
                    colors = ButtonDefaults.buttonColors(
                        containerColor = scheme.error,
                        contentColor = scheme.onError,
                    ),
                ) {
                    Text("清除数据")
                }
                Button(
                    onClick = onUninstall,
                    enabled = !busy && !hardLocked,
                    modifier = Modifier.weight(1f),
                    shape = CircleShape,
                    colors = ButtonDefaults.buttonColors(
                        containerColor = scheme.error,
                        contentColor = scheme.onError,
                    ),
                ) {
                    Text("卸载应用")
                }
            }
        }
    }
}
