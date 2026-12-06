package io.sysflow.core.ui.components

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Android
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.graphics.drawable.toBitmap
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** An installed app's user-visible label and launcher icon, resolved from its package name. */
data class AppIdentity(val label: String, val icon: ImageBitmap?)

private object AppIdentityCache {
    private val entries = ConcurrentHashMap<String, AppIdentity>()

    fun get(packageName: String): AppIdentity? = entries[packageName]

    fun getOrResolve(context: Context, packageName: String): AppIdentity {
        entries[packageName]?.let { return it }
        val resolved = resolveUncached(context, packageName)
        entries.putIfAbsent(packageName, resolved)
        return entries[packageName] ?: resolved
    }

    private fun resolveUncached(context: Context, packageName: String): AppIdentity {
        val pm = context.packageManager
        return runCatching {
            val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.getApplicationInfo(packageName, PackageManager.ApplicationInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                pm.getApplicationInfo(packageName, 0)
            }
            val label = pm.getApplicationLabel(info).toString().takeIf(String::isNotBlank)
                ?: packageName
            val icon = runCatching {
                pm.getApplicationIcon(info).toBitmap(width = 96, height = 96).asImageBitmap()
            }.getOrNull()
            AppIdentity(label, icon)
        }.getOrDefault(AppIdentity(packageName, null))
    }
}

/**
 * Resolve [packageName] to its app label and launcher icon (backed by [AppIdentityCache]).
 *
 * The telemetry layers (BatteryStats side, AppOps rules) only know package names and UIDs, so the UI
 * resolves them here. It degrades to the raw package name with no icon when the package is not
 * installed or not visible, so a row always renders something.
 */
fun resolveAppIdentity(context: Context, packageName: String): AppIdentity =
    AppIdentityCache.getOrResolve(context, packageName)

/**
 * Resolve every package in [packageNames] asynchronously on [Dispatchers.IO] with process-wide
 * caching, so neither initial entry nor back navigation blocks the main thread.
 */
@Composable
fun rememberAppIdentities(packageNames: Collection<String>): Map<String, AppIdentity> {
    val context = LocalContext.current.applicationContext
    val orderedPackages = remember(packageNames) { packageNames.distinct() }
    var resolved by remember(orderedPackages) {
        mutableStateOf(
            buildMap(orderedPackages.size) {
                for (pkg in orderedPackages) {
                    AppIdentityCache.get(pkg)?.let { put(pkg, it) }
                }
            },
        )
    }

    LaunchedEffect(orderedPackages) {
        val missing = orderedPackages.filter { !resolved.containsKey(it) }
        if (missing.isEmpty()) return@LaunchedEffect

        val current = resolved.toMutableMap()
        for (chunk in missing.chunked(24)) {
            val batch = withContext(Dispatchers.IO) {
                chunk.associateWith { AppIdentityCache.getOrResolve(context, it) }
            }
            current.putAll(batch)
            resolved = current.toMap()
        }
    }

    return resolved
}

/** Launcher icon for [identity], falling back to the generic Android glyph when it is unknown. */
@Composable
fun AppIcon(
    icon: ImageBitmap?,
    modifier: Modifier = Modifier,
    size: Dp = 32.dp,
    highlight: Boolean = false,
) {
    val shape = MaterialTheme.shapes.small
    if (icon != null) {
        Image(
            bitmap = icon,
            contentDescription = null,
            modifier = modifier
                .size(size)
                .clip(shape),
        )
        return
    }
    Box(
        modifier = modifier
            .size(size)
            .clip(shape)
            .background(
                if (highlight) {
                    MaterialTheme.colorScheme.primaryContainer
                } else {
                    MaterialTheme.colorScheme.surfaceContainerHighest
                },
            ),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            Icons.Rounded.Android,
            contentDescription = null,
            tint = if (highlight) {
                MaterialTheme.colorScheme.onPrimaryContainer
            } else {
                MaterialTheme.colorScheme.onSurfaceVariant
            },
            modifier = Modifier.size(size * 0.6f),
        )
    }
}
