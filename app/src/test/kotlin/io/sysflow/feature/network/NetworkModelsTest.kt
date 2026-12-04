package io.sysflow.feature.network

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Parsing rules for `network dns` (protocol §3.29), on the shapes the module returns. */
class NetworkModelsTest {

    private fun json(text: String): JsonObject = Json.parseToJsonElement(text).jsonObject

    @Test
    fun dnsParsesTheHostnameMode() {
        val state = dnsState(
            json(
                """
                {"mode":"hostname","hostname":"dns.example.com",
                 "supported_modes":["off","opportunistic","hostname"],
                 "source":"settings","cached":false,"ms":54}
                """,
            ),
        )
        assertEquals("hostname", state.mode)
        assertEquals("dns.example.com", state.hostname)
        assertEquals(DNS_MODES, state.supportedModes)
        assertFalse(state.mismatch)
    }

    @Test
    fun anUnsetModeStaysNullInsteadOfBecomingOff() {
        // `settings get` prints the literal null when the ROM leaves the key unset: that is "system
        // default", and rendering it as 关闭 would claim a policy the user never chose.
        val state = dnsState(json("""{"mode":null,"supported_modes":["off","opportunistic","hostname"]}"""))
        assertNull(state.mode)
        assertNull(state.hostname)
        assertEquals("系统默认", dnsModeLabel(state.mode))
    }

    @Test
    fun aHostnameIsOnlyReportedInHostnameMode() {
        // A specifier left behind by a disabled mode must not look like the current resolver.
        val state = dnsState(json("""{"mode":"off","source":"settings"}"""))
        assertNull(state.hostname)
    }

    @Test
    fun aRomThatIgnoredTheWriteIsAMismatch() {
        val state = dnsState(json("""{"mode":"off","mismatch":true}"""))
        assertTrue(state.mismatch)
    }

    @Test
    fun aPayloadWithoutSupportedModesFallsBackToTheProtocolList() {
        val state = dnsState(json("""{"mode":"opportunistic"}"""))
        assertEquals(DNS_MODES, state.supportedModes)
    }

    @Test
    fun dataSaverParsesTheSwitchAndItsBackend() {
        val state = dataSaverState(
            json("""{"enabled":true,"source":"cmd netpolicy","before":false,"ms":90}"""),
        )
        assertEquals(true, state.enabled)
        assertEquals("cmd netpolicy", state.source)
        assertFalse(state.mismatch)
        assertEquals("系统策略", dataSaverSourceLabel(state.source))
    }

    @Test
    fun anUnreadableDataSaverIsUnknownNotOff() {
        val state = dataSaverState(json("""{"cached":false}"""))
        assertNull(state.enabled)
        assertEquals("未知来源", dataSaverSourceLabel(state.source))
    }

    @Test
    fun theSettingsFallbackIsLabelledAsSuch() {
        val state = dataSaverState(json("""{"enabled":false,"source":"settings","mismatch":true}"""))
        assertEquals(false, state.enabled)
        assertEquals("系统设置（回退）", dataSaverSourceLabel(state.source))
        assertTrue(state.mismatch)
    }

    @Test
    fun modeLabelsCoverTheThreeModes() {
        assertEquals("关闭", dnsModeLabel("off"))
        assertEquals("自动（机会式）", dnsModeLabel("opportunistic"))
        assertEquals("指定主机名", dnsModeLabel("hostname"))
    }
}
