package io.sysflow.feature.app

import io.sysflow.core.model.Caps
import io.sysflow.core.model.CapsData
import io.sysflow.core.model.SnapshotData
import io.sysflow.feature.home.HealthTarget
import io.sysflow.feature.home.SystemHealthEngine
import io.sysflow.feature.tweaks.SystemTweaksEngine
import io.sysflow.feature.tweaks.SystemTweaksState
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RyTuneXIntegrationTest {

    @Test
    fun uadJsonParserMapsRemovalTiersAndMetadata() {
        val sample = """
            {
              "com.example.bloat": {
                "list": "Oem",
                "description": "Preinstalled vendor telemetry",
                "dependencies": ["com.example.core"],
                "neededBy": [],
                "removal": "Recommended"
              },
              "android.ext.shared": {
                "list": "Aosp",
                "description": "Shared library",
                "removal": "Unsafe"
              }
            }
        """.trimIndent()
        val parsed = UadDatabase.parseUadJson(sample)
        assertEquals(2, parsed.size)
        val bloat = parsed["com.example.bloat"]!!
        assertEquals(UadRemoval.Recommended, bloat.removal)
        assertEquals("Oem", bloat.list)
        assertEquals(listOf("com.example.core"), bloat.dependencies)
        assertEquals(UadRemoval.Unsafe, parsed["android.ext.shared"]!!.removal)
    }

    @Test
    fun appOpsBatchParserDistinguishesAllowIgnoreAndDefault() {
        val stdout = """
            RUN_IN_BACKGROUND:Uid mode: ignore
            READ_CLIPBOARD:No operations.
            WAKE_LOCK:allow; time=+5m
        """.trimIndent()
        val modes = AppOpsEngine.parseBatchOutput(stdout)
        assertEquals("ignore", modes["RUN_IN_BACKGROUND"])
        assertEquals("default", modes["READ_CLIPBOARD"])
        assertEquals("allow", modes["WAKE_LOCK"])
    }

    @Test
    fun systemTweaksParserReadsFrameworkProbeOutput() {
        val stdout = """
            PHANTOM:2147483647
            ANIM:0.25
            BLURS:1
            FREEZER:disabled
            DOZE:inactive_to=30000,sensing_to=0
        """.trimIndent()
        val state = SystemTweaksEngine.parseState(stdout)
        assertTrue(state.phantomBypassed)
        assertEquals(0.25f, state.animationScale, 0.001f)
        assertTrue(state.blursDisabled)
        assertFalse(state.appFreezerEnabled)
        assertTrue(state.aggressiveDoze)
    }

    @Test
    fun systemHealthEngineScoresAndProducesActionableRecommendations() {
        val snapshot = SnapshotData(
            ts = 1_700_000_000L,
            safe_mode = false,
            modules = buildJsonObject {
                put("network", buildJsonObject { put("network.dns.mode", "off") })
                put("storage", buildJsonObject { put("storage.data.used_pct", 50) })
                put("wakelock", buildJsonObject { put("wakelock.active_count", 1) })
            },
            errors = emptyMap(),
        )
        val caps = CapsData(
            sysflow_version = "0.3.3",
            protocol = 1,
            safe_mode = false,
            modules = mapOf(
                "network" to Caps(supported = true, features = emptyList()),
            ),
        )
        val tweaks = SystemTweaksState(
            phantomBypassed = false,
            animationScale = 1.0f,
            appFreezerEnabled = false,
        )

        val report = SystemHealthEngine.evaluate(snapshot, caps, tweaks)
        assertTrue(report.score < 85)
        assertTrue(report.recommendations.isNotEmpty())
        assertTrue(report.recommendations.any { it.target == HealthTarget.Tweaks })
        assertTrue(report.recommendations.any { it.target == HealthTarget.Network })
    }
}
