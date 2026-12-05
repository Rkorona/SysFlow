package io.sysflow.feature.process

import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class AutoKillStoreTest {

    @Test
    fun policyNormalizesLevelsModesAndCalculatesRemainingDelay() {
        assertEquals("soft", AutoKillPolicy.normalizeLevel("SOFT"))
        assertEquals("killer", AutoKillPolicy.normalizeLevel("killer"))
        assertEquals("deep", AutoKillPolicy.normalizeLevel("unknown"))

        assertEquals("include", AutoKillPolicy.normalizeMode("INCLUDE"))
        assertEquals("exclude", AutoKillPolicy.normalizeMode("anything"))

        assertEquals(0, AutoKillPolicy.clampDelayMinutes(-5))
        assertEquals(30, AutoKillPolicy.clampDelayMinutes(99))

        // 5 minutes delay, 2 minutes elapsed -> 3 minutes remaining.
        val remaining = AutoKillPolicy.remainingDelayMs(
            startedAtMs = 1_000_000L,
            delayMinutes = 5,
            nowMs = 1_000_000L + 120_000L,
        )
        assertEquals(180_000L, remaining)

        // Elapsed exceeds delay -> 0 ms remaining.
        assertEquals(
            0L,
            AutoKillPolicy.remainingDelayMs(
                startedAtMs = 1_000_000L,
                delayMinutes = 1,
                nowMs = 1_000_000L + 90_000L,
            ),
        )
    }

    @Test
    fun storeRoundTripsConfigAndStartTimestamp() {
        val context = ApplicationProvider.getApplicationContext<android.content.Context>()
        val store = AutoKillStore(context)
        val config = AutoKillConfig(
            screenOffEnabled = true,
            screenOffDelayMinutes = 3,
            killLevel = AutoKillPolicy.LEVEL_KILLER,
            selectionMode = AutoKillPolicy.MODE_INCLUDE,
            filterPackages = setOf("com.example.a", "com.example.b"),
            includeForeground = true,
        )
        store.save(config)

        val loaded = store.load()
        assertEquals(config, loaded)

        store.setScreenOffStartTimeMs(123_456L)
        assertEquals(123_456L, store.getScreenOffStartTimeMs())
        store.clearScreenOffStartTimeMs()
        assertTrue(store.getScreenOffStartTimeMs() < 0L)
    }
}
