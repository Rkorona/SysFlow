package io.sysflow.feature.process

import android.app.Activity
import android.os.Bundle
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.widget.Toast
import io.sysflow.R
import io.sysflow.core.root.SysFlowClient
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.koin.android.ext.android.inject

/**
 * Quick Settings tile: one-tap background cleanup using the saved [AutoKillStore] policy.
 */
class KillAppsTileService : TileService() {

    private val client: SysFlowClient by inject()
    private val store: AutoKillStore by inject()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    override fun onStartListening() {
        super.onStartListening()
        qsTile?.let { tile ->
            tile.state = Tile.STATE_INACTIVE
            tile.label = getString(R.string.tile_kill_label)
            tile.updateTile()
        }
    }

    override fun onClick() {
        super.onClick()
        val config = store.load()
        scope.launch {
            val result = runCatching {
                client.processStopAll(
                    includeForeground = config.includeForeground,
                    level = config.killLevel,
                    mode = config.selectionMode,
                    packages = config.filterPackages,
                )
            }
            withContext(Dispatchers.Main) {
                val msg = if (result.isSuccess) {
                    val parsed = parseProcessStopAll(result.getOrThrow())
                    getString(R.string.quick_kill_done, parsed.stopped.size)
                } else {
                    getString(R.string.quick_kill_failed)
                }
                Toast.makeText(applicationContext, msg, Toast.LENGTH_SHORT).show()
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }
}

/**
 * Quick Settings tile: combo action — clean background apps and immediately sleep the screen.
 */
class KillAndSleepTileService : TileService() {

    private val client: SysFlowClient by inject()
    private val store: AutoKillStore by inject()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    override fun onStartListening() {
        super.onStartListening()
        qsTile?.let { tile ->
            tile.state = Tile.STATE_INACTIVE
            tile.label = getString(R.string.tile_kill_sleep_label)
            tile.updateTile()
        }
    }

    override fun onClick() {
        super.onClick()
        val config = store.load()
        scope.launch {
            runCatching {
                client.processStopAll(
                    includeForeground = config.includeForeground,
                    level = config.killLevel,
                    mode = config.selectionMode,
                    packages = config.filterPackages,
                )
            }
            client.sleepDevice()
        }
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }
}

/**
 * Translucent shortcut trampoline for Launcher Shortcuts (`QUICK_KILL` and `KILL_AND_SLEEP`).
 */
class ProcessShortcutActivity : Activity() {

    private val client: SysFlowClient by inject()
    private val store: AutoKillStore by inject()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val action = intent?.action
        val config = store.load()
        val sleepAfter = action == ACTION_KILL_AND_SLEEP
        scope.launch {
            val result = runCatching {
                client.processStopAll(
                    includeForeground = config.includeForeground,
                    level = config.killLevel,
                    mode = config.selectionMode,
                    packages = config.filterPackages,
                )
            }
            if (sleepAfter) {
                client.sleepDevice()
            } else {
                withContext(Dispatchers.Main) {
                    val msg = if (result.isSuccess) {
                        val parsed = parseProcessStopAll(result.getOrThrow())
                        getString(R.string.quick_kill_done, parsed.stopped.size)
                    } else {
                        getString(R.string.quick_kill_failed)
                    }
                    Toast.makeText(applicationContext, msg, Toast.LENGTH_SHORT).show()
                }
            }
            withContext(Dispatchers.Main) {
                finish()
            }
        }
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        const val ACTION_QUICK_KILL = "io.sysflow.action.QUICK_KILL"
        const val ACTION_KILL_AND_SLEEP = "io.sysflow.action.KILL_AND_SLEEP"
    }
}
