package io.sysflow.feature.process

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import io.sysflow.MainActivity
import io.sysflow.R
import io.sysflow.core.root.SysFlowClient
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.koin.android.ext.android.inject
import java.util.concurrent.atomic.AtomicLong

/**
 * Foreground service that listens for `ACTION_SCREEN_OFF` / `ACTION_SCREEN_ON` and triggers
 * `sysflow process stop-all` after the configured delay.
 *
 * Race-free guarantees:
 * 1. Every schedule/cancel increments [SCREEN_OFF_GENERATION]; a running timer checks that its
 *    captured generation still matches before calling [SysFlowClient.processStopAll].
 * 2. `screen_off_start_ms` is persisted in [AutoKillStore] so a service restart while the screen is
 *    already off resumes with only the remaining delay instead of restarting from zero.
 */
class AutoKillService : Service() {

    private val client: SysFlowClient by inject()
    private val store: AutoKillStore by inject()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var countdownJob: Job? = null
    private var activeWakeLock: PowerManager.WakeLock? = null

    private val screenReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            when (intent.action) {
                Intent.ACTION_SCREEN_OFF -> {
                    if (store.load().screenOffEnabled) {
                        startScreenOffCountdown()
                    }
                }
                Intent.ACTION_SCREEN_ON -> {
                    cancelScreenOffCountdown()
                    store.clearScreenOffStartTimeMs()
                }
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_SCREEN_ON)
        }
        ContextCompat.registerReceiver(
            this,
            screenReceiver,
            filter,
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        ensureNotificationChannel()
        val notification = buildNotification()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE,
            )
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }

        val config = store.load()
        if (!config.screenOffEnabled) {
            cancelScreenOffCountdown()
            store.clearScreenOffStartTimeMs()
            stopSelf()
            return START_NOT_STICKY
        }

        if (intent?.action == ACTION_CANCEL_COUNTDOWN) {
            cancelScreenOffCountdown()
            store.clearScreenOffStartTimeMs()
        } else {
            restoreCountdownIfScreenOff(config)
        }
        return START_STICKY
    }

    private fun startScreenOffCountdown() {
        val startedAt = System.currentTimeMillis()
        store.setScreenOffStartTimeMs(startedAt)
        scheduleCountdown(startedAt, store.load())
    }

    private fun restoreCountdownIfScreenOff(config: AutoKillConfig) {
        val pm = getSystemService(POWER_SERVICE) as? PowerManager ?: return
        if (pm.isInteractive) {
            cancelScreenOffCountdown()
            store.clearScreenOffStartTimeMs()
            return
        }
        var startedAt = store.getScreenOffStartTimeMs()
        if (startedAt <= 0L) {
            startedAt = System.currentTimeMillis()
            store.setScreenOffStartTimeMs(startedAt)
        }
        scheduleCountdown(startedAt, config)
    }

    private fun scheduleCountdown(startedAtMs: Long, config: AutoKillConfig) {
        cancelScreenOffCountdown()
        val generation = SCREEN_OFF_GENERATION.incrementAndGet()
        val remainingMs = AutoKillPolicy.remainingDelayMs(
            startedAtMs = startedAtMs,
            delayMinutes = config.screenOffDelayMinutes,
            nowMs = System.currentTimeMillis(),
        )

        val pm = getSystemService(POWER_SERVICE) as? PowerManager
        val wakeLock = pm?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, WAKE_LOCK_TAG)?.apply {
            acquire(remainingMs + 15_000L)
        }
        activeWakeLock = wakeLock

        countdownJob = scope.launch {
            try {
                if (remainingMs > 0L) {
                    delay(remainingMs)
                }
                if (SCREEN_OFF_GENERATION.get() != generation) return@launch
                val latest = store.load()
                if (!latest.screenOffEnabled) return@launch
                store.clearScreenOffStartTimeMs()
                runCatching {
                    client.processStopAll(
                        includeForeground = latest.includeForeground,
                        level = latest.killLevel,
                        mode = latest.selectionMode,
                        packages = latest.filterPackages,
                    )
                }
            } finally {
                releaseWakeLock(wakeLock)
                if (activeWakeLock === wakeLock) {
                    activeWakeLock = null
                }
            }
        }
    }

    private fun cancelScreenOffCountdown() {
        SCREEN_OFF_GENERATION.incrementAndGet()
        countdownJob?.cancel()
        countdownJob = null
        releaseWakeLock(activeWakeLock)
        activeWakeLock = null
    }

    private fun releaseWakeLock(wakeLock: PowerManager.WakeLock?) {
        if (wakeLock != null && wakeLock.isHeld) {
            runCatching { wakeLock.release() }
        }
    }

    private fun ensureNotificationChannel() {
        val manager = getSystemService(NotificationManager::class.java) ?: return
        val channel = NotificationChannel(
            CHANNEL_ID,
            getString(R.string.autokill_channel_name),
            NotificationManager.IMPORTANCE_MIN,
        ).apply {
            description = getString(R.string.autokill_channel_desc)
        }
        manager.createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        val intent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pendingIntent = PendingIntent.getActivity(
            this,
            0,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle(getString(R.string.autokill_notification_title))
            .setContentText(getString(R.string.autokill_notification_text))
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .setContentIntent(pendingIntent)
            .setOngoing(true)
            .build()
    }

    override fun onDestroy() {
        cancelScreenOffCountdown()
        scope.cancel()
        runCatching { unregisterReceiver(screenReceiver) }
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        const val ACTION_CANCEL_COUNTDOWN = "io.sysflow.action.CANCEL_AUTOKILL_COUNTDOWN"
        private const val CHANNEL_ID = "sysflow_autokill_channel"
        private const val NOTIFICATION_ID = 2001
        private const val WAKE_LOCK_TAG = "SysFlow:AutoKillWakeLock"

        internal val SCREEN_OFF_GENERATION = AtomicLong(0L)

        fun sync(context: Context) {
            val store = AutoKillStore(context)
            val enabled = store.load().screenOffEnabled
            val hasNotificationPermission = Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
                ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) ==
                PackageManager.PERMISSION_GRANTED
            val serviceIntent = Intent(context, AutoKillService::class.java)
            if (!enabled || !hasNotificationPermission) {
                SCREEN_OFF_GENERATION.incrementAndGet()
                store.clearScreenOffStartTimeMs()
                context.stopService(serviceIntent)
                return
            }
            ContextCompat.startForegroundService(context, serviceIntent)
        }
    }
}
