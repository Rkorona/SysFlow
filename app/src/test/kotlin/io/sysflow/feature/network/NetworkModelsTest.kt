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
    fun aDisabledModeKeepsNoHostname() {
        val state = dnsState(json("""{"mode":"off","source":"settings"}"""))
        assertNull(state.hostname)
    }

    @Test
    fun theAutomaticProviderIsKeptFromTheDevice() {
        // Reference device: mode=opportunistic with a NextDNS specifier. The provider must show.
        val state = dnsState(
            json(
                """{"mode":"opportunistic","hostname":"b6b267.dns.nextdns.io",
                   "supported_modes":["off","opportunistic","hostname"]}""",
            ),
        )
        assertEquals("opportunistic", state.mode)
        assertEquals("b6b267.dns.nextdns.io", state.hostname)
        assertEquals("自动（机会式）", dnsModeLabel(state.mode))
    }

    @Test
    fun theEgressLookupWinsOverTheLegacyTables() {
        // Mobile-only device: the legacy v6 main table named rmnet_data1 while the v4 kernel lookup
        // went out of rmnet_data0. `egress` is the answer the page shows.
        val payload = json(
            """{"link":"mobile","default_iface":"rmnet_data1",
               "egress":{"iface":"rmnet_data0","kind":"mobile"},"ifaces":[]}""",
        )
        val egress = egressOf(payload)
        assertEquals("rmnet_data0", egress?.iface)
        assertEquals("mobile", egress?.kind)
    }

    @Test
    fun aMissingEgressIsAbsentNotGuessed() {
        assertNull(egressOf(json("""{"link":"mobile"}""")))
        assertNull(egressOf(json("""{"egress":{"kind":"wifi"}}""")))
    }

    @Test
    fun placeholderInterfacesAreNotRelevant() {
        assertFalse(
            NetworkInterface(name = "epdg3", kind = "unknown", up = false).isRelevant(),
        )
        assertTrue(
            NetworkInterface(name = "rmnet_data1", kind = "mobile", up = true).isRelevant(),
        )
        // The default route is worth a row even while it is down (it explains "no link").
        assertTrue(
            NetworkInterface(name = "wlan0", kind = "wifi", up = false)
                .isRelevant("wlan0"),
        )
        assertTrue(
            NetworkInterface(name = "lo", kind = "loopback", up = true).isRelevant(),
        )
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

    @Test
    fun connectionsResultParsesRowsAndPartialFlag() {
        val result = connectionsResult(
            json(
                """
                {
                  "partial": true,
                  "elapsed_ms": 120,
                  "limit": 50,
                  "total_established": 2,
                  "other_sockets": 5,
                  "connections": [
                    {
                      "proto": "tcp",
                      "local": "192.168.1.23:51234",
                      "remote": "142.250.1.1:443",
                      "state": "ESTABLISHED",
                      "uid": 10123,
                      "package": "com.example.app",
                      "pid": 8123
                    },
                    {
                      "proto": "tcp6",
                      "local": "[::1]:51235",
                      "remote": "[::1]:443",
                      "state": "ESTABLISHED",
                      "uid": 1000,
                      "package": null,
                      "pid": null
                    }
                  ]
                }
                """.trimIndent(),
            ),
        )
        assertTrue(result.partial)
        assertEquals(120L, result.elapsedMs)
        assertEquals(2, result.totalEstablished)
        assertEquals(5, result.otherSockets)
        assertEquals(2, result.connections.size)
        assertEquals("com.example.app", result.connections[0].pkg)
        assertEquals(8123, result.connections[0].pid)
        assertNull(result.connections[1].pkg)
        assertEquals("Android 系统 (UID 1000)", uidLabel(result.connections[1].uid))
    }

    @Test
    fun firewallStatusParsesCountsAndBlockedSets() {
        val fw = firewallStatus(
            json(
                """
                {
                  "enabled": true,
                  "backend": "iptables",
                  "ipv6": true,
                  "jump_installed": true,
                  "rules": { "v4": 2, "v6": 2, "expected": 2 },
                  "blocked": { "wifi": ["com.a"], "mobile": ["com.a", "com.b"] },
                  "synced": true
                }
                """.trimIndent(),
            ),
        )
        assertTrue(fw.enabled)
        assertTrue(fw.ipv6)
        assertTrue(fw.jumpInstalled)
        assertEquals(2, fw.rulesV4)
        assertEquals(2, fw.rulesV6)
        assertEquals(setOf("com.a"), fw.blockedWifi)
        assertEquals(setOf("com.a", "com.b"), fw.blockedMobile)
        assertTrue(fw.synced)
    }
}
